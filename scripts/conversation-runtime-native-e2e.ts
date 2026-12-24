import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/conversation-runtime-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `conversationFlow.${op}`, ...payload }))),
  );
}

interface Snapshot extends DynamicRecord {
  readonly messages: readonly DynamicRecord[];
}
interface Eviction {
  readonly r: readonly (readonly number[])[];
  readonly d: boolean;
  readonly h: boolean;
  readonly s: boolean;
}

const answer = { id: "m1", turnId: "t1", status: "completed", text: "Hola 🦀" };
const snapshotOf = (threadId: string, messages: DynamicRecord[], activeTurnId: string | null = null) => ({
  agentId: "agent",
  threadId,
  activeTurnId,
  revision: 0,
  messages,
});
const bound = (snapshot: Snapshot, messageLimit: number, cacheBytesLimit = 100_000, outsideWindowIds: string[] = []) =>
  call<Snapshot>("boundSnapshot", { snapshot, messageLimit, cacheBytesLimit, mailboxLimit: 10, outsideWindowIds });

class Cache {
  readonly #instance = call<{ readonly instance: number }>("create").instance;

  op<T>(op: string, payload: DynamicRecord = {}): T {
    return call<T>(op, { instance: this.#instance, ...payload });
  }

  store(key: string, usedAt: number, messages: DynamicRecord[], activeTurnId: string | null = null): Snapshot {
    const snapshot = snapshotOf(key, messages, activeTurnId);
    return this.op("cacheStore", {
      key,
      usedAt,
      snapshot,
      messageLimit: 100,
      cacheBytesLimit: 100_000,
      mailboxLimit: 10,
    });
  }

  order(totalBytesLimit = 0): string[] {
    return this.op("evictionOrder", { totalBytesLimit });
  }

  bytes(): number {
    let low = 0;
    let high = 1_000_000;
    while (low < high) {
      const middle = Math.floor((low + high) / 2);
      if (this.order(middle).length === 0) high = middle;
      else low = middle + 1;
    }
    return low;
  }

  evict(key: string, snapshot: DynamicRecord, totalBytesLimit = 0): Eviction {
    return this.op("evictEntry", { key, snapshot, totalBytesLimit, mailboxLimit: 10 });
  }
}

const passed: string[] = [];
function check(name: string, run: () => void): void {
  run();
  passed.push(name);
}

check("cache-order-after-read-and-replacement", () => {
  const cache = new Cache();
  const side = cache.store("e:side", 10, [answer]);
  cache.store("a:first", 10, [answer]);
  cache.store("a:second", 10, [answer]);
  cache.store("a:first", 10, [answer]);
  assert.deepEqual(cache.order(cache.bytes()), []);
  assert.deepEqual(cache.order(), ["a:first", "a:second", "e:side"]);
  cache.op("touchSnapshot", { agentId: "first", now: 20, read: true });
  assert.deepEqual(cache.order(), ["a:second", "e:side", "a:first"]);
  assert.deepEqual(cache.evict("e:side", side, cache.bytes() - 1), { r: [], d: true, h: false, s: true });
  assert.deepEqual(cache.order(), ["a:second", "a:first"]);
});
check("cache-protects-unsaved-and-pending-messages", () => {
  const cache = new Cache();
  const original = cache.store("a:agent", 1, [answer]);
  const bytes = cache.bytes();
  const edited = { ...original, messages: [{ ...answer, text: "Chao 🦀" }] };
  assert.equal(cache.evict("a:agent", edited).d, false);
  assert.equal(cache.bytes(), bytes);
  assert.equal(cache.evict("a:agent", original).d, true);
  assert.equal(cache.bytes(), 0);
  for (const pending of [
    { delivery: { status: "queued" } },
    { exchange: { direction: "outgoing", deliveries: [{ status: "running" }] } },
  ]) {
    const waiting = cache.store("a:agent", 2, [{ ...answer, ...pending }]);
    assert.equal(cache.evict("a:agent", waiting).d, false);
    const emptyTurn = cache.store("a:agent", 3, [answer, { ...answer, id: "pending", ...pending }], "");
    assert.equal(cache.evict("a:agent", emptyTurn).d, false);
  }
});
check("cache-trims-history-and-keeps-the-active-turn", () => {
  const cache = new Cache();
  const active = { ...answer, id: "m2", turnId: "t2", status: "streaming" };
  const snapshot = cache.store("e:active", 1, [answer, active], "t2");
  const bytes = cache.bytes();
  assert.deepEqual(cache.evict("e:active", snapshot, bytes - 1), { r: [[0]], d: false, h: false, s: true });
  assert.ok(cache.bytes() < bytes);
  const activeSnapshot = { ...snapshot, messages: [active] };
  assert.deepEqual(cache.evict("e:active", activeSnapshot), { r: [], d: false, h: false, s: false });
});
check("idle-agents-leave-the-cache", () => {
  const cache = new Cache();
  const entry = (agentId: string, activeTurnId: string | null = null) => {
    const cachedKey = `a:${agentId}`;
    cache.op("touchSnapshot", { agentId, now: agentId === "recent" ? 900 : 100, read: true });
    return { agentId, cachedKey, snapshot: cache.store(cachedKey, 100, [answer], activeTurnId) };
  };
  const entries = [entry("idle"), entry("recent"), entry("working", "t1")];
  assert.deepEqual(cache.op("evictIdle", { now: 1_000, idleMs: 500, entries }), [{ a: "idle", o: false }]);
  assert.deepEqual(cache.order().toSorted(), ["a:recent", "a:working"]);
});
check("bounded-snapshot", () => {
  const messages = ["a", "b", "c"].map((id) => ({ ...answer, id }));
  const ids = (snapshot: Snapshot) => snapshot.messages.map((message) => message.id);
  const snapshot = snapshotOf("thread", messages);
  assert.deepEqual(bound(snapshot, 50), snapshot);
  assert.deepEqual(ids(bound(snapshot, 2)), ["b", "c"]);
  const oneMessage = Buffer.byteLength(JSON.stringify({ ...snapshot, messages: [messages[2]] }));
  assert.deepEqual(ids(bound(snapshot, 50, oneMessage)), ["c"]);
  assert.deepEqual(ids(bound(snapshot, 50, oneMessage - 1)), []);
  const inTurns = messages.map((entry, index) => ({ ...entry, turnId: `t${index}` }));
  assert.deepEqual(ids(bound(snapshotOf("thread", inTurns, "t0"), 1)), [
    "a",
    "c",
  ]);
});
check("page-snapshot", () => {
  const page = { ...snapshotOf("thread", [answer]), revision: 7 };
  assert.deepEqual(call("pageSnapshot", { page: { ...page, hasMore: true } }), page);
});
check("content-signature", () => {
  const signature = (snapshot: Snapshot) => call<string>("contentSignature", { snapshot });
  const first = signature(snapshotOf("thread", [answer]));
  assert.equal(signature({ ...snapshotOf("thread", [answer]), revision: 9 }), first);
  assert.notEqual(signature(snapshotOf("thread", [{ ...answer, text: "Chao 🦀" }])), first);
  assert.notEqual(signature(snapshotOf("thread", [answer], "t1")), first);
});
check("public-thread-before-and-after-provider-binding", () => {
  const cache = new Cache();
  const externalThreadId = "provider-session";
  const publicThread = (storeThreadId: string | null, hasExecution = false) =>
    cache.op<string>("publicThread", { fallback: externalThreadId, hasExecution, storeThreadId });
  assert.equal(publicThread(null), externalThreadId);
  assert.equal(publicThread("stored-thread"), "stored-thread");
  assert.equal(publicThread("stored-thread", true), externalThreadId);
  cache.op("threadBind", { externalThreadId, agentId: "agent", publicThreadId: "bound-thread" });
  assert.equal(publicThread("stored-thread"), "bound-thread");
  cache.op("threadUnbind", { externalThreadId });
  assert.equal(publicThread("stored-thread"), "stored-thread");
});

const report = { ok: true, total: passed.length, passed };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length })}\n`);
