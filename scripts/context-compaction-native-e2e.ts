import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/context-compaction-native-e2e");
mkdirSync(out, { recursive: true });

const AGENT = "agent-1";
const WINDOW = 100_000;
type Action = readonly unknown[];
interface Timeout {
  readonly s: { readonly t: string; readonly b: number } | null;
  readonly a: readonly Action[];
}

const passed: string[] = [];
function check(name: string, run: (session: Session) => void): void {
  const session = new Session();
  run(session);
  session.drop();
  passed.push(name);
}

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `contextCompaction.${op}`, ...payload }))),
  );
}

function errors(actions: readonly Action[] | null): unknown[] {
  return (actions ?? []).filter(([kind]) => kind === "e").map(([, code]) => code);
}

class Session {
  readonly #instance = call<{ readonly instance: number }>("create").instance;
  readonly #thread = "sesión-東京-🚀";

  op<T>(op: string, payload: DynamicRecord = {}): T {
    const base = { instance: this.#instance, a: AGENT, t: this.#thread, n: 1_000, d: "compaction-1" };
    return call<T>(op, { ...base, ...payload });
  }

  usage(totalTokens: number, afterCompaction = false, size: number | null = null): unknown[] {
    const threadId = this.#thread;
    if (afterCompaction) call("awaitingPostAdd", { instance: this.#instance, threadId });
    const actions = this.op<Action[]>("ub", {
      J: { tokenUsage: { last: { totalTokens }, modelContextWindow: WINDOW } },
      z: size,
    });
    call("awaitingPostClear", { instance: this.#instance });
    return errors(actions);
  }

  reserve(manual = false): boolean {
    return this.op<Action[] | null>("rs", { m: manual, u: null, r: null }) !== null;
  }

  claim(turnId: string): boolean {
    return this.op<DynamicRecord | null>("k", { u: turnId }) !== null;
  }

  finish(status: "completed" | "failed"): unknown[] {
    return errors(this.op<Action[]>("fn", { s: status }));
  }

  repeats(): boolean {
    return this.op<{ readonly a: boolean } | null>("rp")?.a === true;
  }

  drop(): void {
    call("drop", { instance: this.#instance });
  }
}

check("only a session above the limit compacts", (session) => {
  assert.equal(session.reserve(), false);
  session.usage(79_999);
  assert.equal(session.reserve(), false);
  session.usage(80_000);
  assert.equal(session.reserve(), true);
});
check("a compaction size makes the limit lower", (session) => {
  session.usage(39_999, false, 40_000);
  assert.equal(session.reserve(), false);
  session.usage(40_000, false, 40_000);
  assert.equal(session.reserve(), true);
  assert.equal(session.op("up"), 40);
});
check("one turn claims a reservation and a release permits a new turn", (session) => {
  session.usage(90_000);
  assert.equal(session.claim("turn-1"), false);
  assert.equal(session.reserve(), true);
  assert.equal(session.reserve(true), false);
  assert.deepEqual(session.op("ht"), ["sesión-東京-🚀"]);
  assert.equal(session.claim("turn-1"), true);
  assert.equal(session.claim("turn-2"), false);
  assert.equal(session.op("it", { u: "turn-1" }), true);
  assert.deepEqual(session.finish("failed"), ["context_compaction_failed"]);
  assert.equal(session.op("it", { u: "turn-1" }), false);
  assert.deepEqual(session.op("ht"), []);
  assert.equal(session.reserve(true), true);
  assert.equal(session.claim("turn-2"), true);
  session.op("m");
  assert.deepEqual(session.finish("completed"), []);
  assert.equal(session.op("ry"), false);
});
check("a second failure stops automatic compaction", (session) => {
  session.usage(90_000);
  assert.equal(session.reserve(), true);
  assert.deepEqual(session.finish("failed"), ["context_compaction_failed"]);
  session.usage(94_999);
  assert.equal(session.reserve(), false);
  session.usage(95_000);
  assert.equal(session.reserve(), true);
  assert.deepEqual(session.finish("failed"), ["context_compaction_failed", "context_compaction_stopped"]);
  session.usage(100_000);
  assert.equal(session.reserve(), false);
  assert.equal(session.reserve(true), true);
  session.finish("completed");
  session.usage(10_000);
  session.usage(90_000);
  assert.equal(session.reserve(), true);
});
check("a timeout stops a running turn once", (session) => {
  session.usage(90_000);
  assert.equal(session.reserve(), true);
  const requested = session.op<Timeout>("dt");
  assert.equal(requested.s, null);
  assert.deepEqual(errors(requested.a), ["context_compaction_timeout"]);
  assert.equal(session.op("rq"), false);
  assert.equal(session.reserve(true), true);
  assert.equal(session.claim("active"), true);
  const running = session.op<Timeout>("dt");
  assert.equal(running.s?.t, "active");
  assert.deepEqual(errors(running.a), ["context_compaction_timeout", "context_compaction_stopped"]);
  assert.equal(session.op("rq"), true);
  assert.deepEqual(session.finish("failed"), []);
  assert.equal(session.op("rq"), false);
});
check("two compactions that free no space stop automatic compaction", (session) => {
  assert.deepEqual(session.usage(90_000, true), []);
  assert.deepEqual(session.usage(96_000, true), ["context_compaction_ineffective"]);
  assert.equal(session.op("ry"), false);
  assert.equal(session.reserve(), false);
  assert.equal(session.reserve(true), true);
  session.finish("completed");
  session.usage(10_000);
  session.usage(90_000);
  assert.equal(session.reserve(), true);
});
check("a handoff keeps the ineffective count for the new session", (session) => {
  session.usage(91_000, true);
  assert.equal(session.reserve(true), true);
  const begin = session.op<{ readonly c: DynamicRecord | null; readonly t: number }>("rb");
  assert.equal(begin.t, 91_000);
  session.op("rc", { N: "next", P: begin.c, Y: begin.t });
  assert.equal(session.op("rq"), false);
  assert.equal(session.op("up", { t: "next" }), null);
  const tokenUsage = { last: { totalTokens: 85_000 }, modelContextWindow: WINDOW };
  assert.deepEqual(errors(session.op<Action[]>("ub", { t: "next", J: { tokenUsage }, z: null })), [
    "context_compaction_ineffective",
  ]);
  assert.equal(session.op("rs", { t: "next", m: false, u: null, r: null }), null);
});
check("only consecutive compactions with no growth are a loop", (session) => {
  session.usage(50_000);
  assert.equal(session.repeats(), false);
  session.usage(50_000, true);
  assert.equal(session.repeats(), false);
  session.usage(50_000, true);
  session.usage(55_000);
  assert.equal(session.repeats(), false);
  session.usage(55_000, true);
  assert.equal(session.repeats(), false);
  session.usage(55_000, true);
  assert.equal(session.repeats(), true);
  assert.equal(session.repeats(), false);
});
check("a long input compacts before the turn", (session) => {
  session.usage(70_000);
  assert.deepEqual(session.op("ei", { K: 1_000 }), []);
  assert.equal(session.reserve(), false);
  assert.equal(session.op<Action[]>("ei", { K: 400_000 }).length, 1);
  assert.equal(session.reserve(), true);
});
check("limits and modes", (session) => {
  assert.equal(call("acs", { z: 40_000, x: WINDOW, h: 0.8 }), 0.4);
  assert.equal(call("acs", { z: null, x: WINDOW, h: 0.8 }), 0.8);
  assert.equal(call("acs", { z: 90_000, x: WINDOW, h: 0.8 }), 0.8);
  assert.equal(call("cor", { M: "handoff" }), true);
  assert.equal(call("cor", { M: "native" }), false);
  assert.equal(call("cwa", { M: "none", D: true, R: true }), true);
  assert.equal(call("cwa", { M: "none", D: true, R: false }), false);
  assert.equal(session.op("ti", { M: "native", D: true }), true);
  assert.equal(session.op("ti", { M: "native", D: false }), false);
  assert.equal(session.op("up"), null);
  assert.equal(session.op("ic"), 120_000);
});

const report = { ok: true, total: passed.length, passed };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length })}\n`);
