import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/mailbox-sync-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}
const sync = <T>(op: string, payload: DynamicRecord): T => call<T>(`agentPromptLogic.${op}`, payload);

const passed: string[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  assert.deepStrictEqual(actual, expected, name);
  passed.push(name);
}

const { instance } = call<{ readonly instance: number }>("mailboxSyncState.create");
const key = { t: "t1", r: 3, s: 7, g: 2, v: 1, c: 4 };
const matches = (agentId: string, candidate: DynamicRecord, same: boolean) =>
  sync<boolean>("x112", { instance, agentId, key: candidate, same });
check("unknown-agent-reconciles", matches("a1", key, true), false);
sync<null>("x113", { instance, agentId: "a1", key });
check("same-key-skips", matches("a1", { ...key }, true), true);
check("other-agent-reconciles", matches("a2", key, true), false);
check("replaced-live-snapshot-reconciles", matches("a1", key, false), false);
for (const [field, value] of Object.entries({ t: "t2", r: 4, s: null, g: 3, v: 2, c: 5 })) {
  check(`changed-${field}-reconciles`, matches("a1", { ...key, [field]: value }, true), false);
}
sync<null>("x114", { instance, agentId: "a1" });
check("deleted-key-reconciles", matches("a1", key, true), false);
const unloaded = { t: "t1", r: 1, s: null, g: 1, v: null, c: null };
sync<null>("x113", { instance, agentId: "a1", key: unloaded });
check("unloaded-key-skips", matches("a1", unloaded, true), true);

const open = (direction: string | null, statuses: string[]) =>
  sync<boolean>("x111", { m: [{ d: direction, s: statuses }] });
check("outgoing-queued-open", open("outgoing", ["queued"]), true);
check("outgoing-starting-open", open("outgoing", ["completed", "starting"]), true);
check("outgoing-running-open", open("outgoing", ["running"]), true);
check("incoming-queued-closed", open("incoming", ["queued"]), false);
check("outgoing-completed-closed", open("outgoing", ["completed", "failed"]), false);
check("no-exchange-closed", open(null, []), false);

const same = (left: string, right: string) => sync<boolean>("x109", { l: left, r: right });
check("stored-same", same('[{"a":1}]', '[{"a":1}]'), true);
check("stored-different", same('[{"a":1}]', '[{"a":2}]'), false);
check("different-content-writes", sync<boolean>("x106", { c: false }), true);
check("same-content-skips", sync<boolean>("x106", { c: true }), false);
check("no-change-no-event", sync<boolean>("x107", { c: 0, r: 0 }), false);
check("changed-message-event", sync<boolean>("x107", { c: 1, r: 0 }), true);
check("removed-message-event", sync<boolean>("x107", { c: 0, r: 1 }), true);

const awaited = (...entries: DynamicRecord[]) => sync<string[]>("x115", { instance, entries }).toSorted();
check("awaited-first", awaited({ s: "a1", d: "d1", t: "queued" }, { s: "a2", d: "d2", t: "running" }), ["a1", "a2"]);
check("awaited-same", awaited({ s: "a1", d: "d1", t: "queued" }, { s: "a2", d: "d2", t: "running" }), []);
check("awaited-status", awaited({ s: "a1", d: "d1", t: "running" }, { s: "a2", d: "d2", t: "running" }), ["a1"]);
check("awaited-end", awaited({ s: "a1", d: "d1", t: "running" }), ["a2"]);
call<null>("mailboxSyncState.drop", { instance });

const report = { ok: true, total: passed.length, passed };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length })}\n`);
