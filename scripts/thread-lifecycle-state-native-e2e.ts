import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "thread-lifecycle-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "threadLifecycle.create" });
const instance = created.instance;
assert.equal(call<number>({ op: "threadLifecycle.incrementSessionStart", instance, key: "claude:new-session" }), 1);
assert.equal(call<number>({ op: "threadLifecycle.incrementSessionStart", instance, key: "claude:new-session" }), 2);
call<null>({ op: "threadLifecycle.pendingHandoffSet", instance, threadId: "thread-1", handoff: "hello" });
assert.equal(call<string | null>({ op: "threadLifecycle.pendingHandoffGet", instance, threadId: "thread-1" }), "hello");
assert.deepEqual(call<Array<[string, string]>>({ op: "threadLifecycle.pendingHandoffEntries", instance }), [
  ["thread-1", "hello"],
]);
call<null>({ op: "threadLifecycle.pendingHandoffDelete", instance, threadId: "thread-1" });
assert.equal(call<string | null>({ op: "threadLifecycle.pendingHandoffGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "threadLifecycle.failedImagesSet", instance, threadId: "thread-1", images: ["a.png", "b.png"] });
assert.deepEqual(call<string[] | null>({ op: "threadLifecycle.failedImagesGet", instance, threadId: "thread-1" }), [
  "a.png",
  "b.png",
]);
call<null>({ op: "threadLifecycle.failedImagesDelete", instance, threadId: "thread-1" });
assert.equal(call<string[] | null>({ op: "threadLifecycle.failedImagesGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "threadLifecycle.givenContextSet", instance, threadId: "thread-1", value: "ctx" });
assert.equal(call<string | null>({ op: "threadLifecycle.givenContextGet", instance, threadId: "thread-1" }), "ctx");
call<null>({ op: "threadLifecycle.givenContextDelete", instance, threadId: "thread-1" });
assert.equal(call<string | null>({ op: "threadLifecycle.givenContextGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "threadLifecycle.pendingHandoffSet", instance, threadId: "thread-2", handoff: "bye" });
call<null>({ op: "threadLifecycle.clear", instance });
assert.equal(call<string | null>({ op: "threadLifecycle.pendingHandoffGet", instance, threadId: "thread-2" }), null);
assert.equal(call<number>({ op: "threadLifecycle.incrementSessionStart", instance, key: "claude:new-session" }), 1);
call<null>({ op: "threadLifecycle.refreshAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "threadLifecycle.refreshHas", instance, agentId: "agent-1" }), true);
call<null>({ op: "threadLifecycle.refreshDelete", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "threadLifecycle.refreshHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "threadLifecycle.mcpRefreshAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "threadLifecycle.mcpRefreshHas", instance, agentId: "agent-1" }), true);
call<null>({ op: "threadLifecycle.mcpRefreshDelete", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "threadLifecycle.mcpRefreshHas", instance, agentId: "agent-1" }), false);
assert.equal(call<number>({ op: "threadLifecycle.threadMarkIncrement", instance, threadId: "thread-1" }), 1);
assert.equal(call<number>({ op: "threadLifecycle.threadMarkIncrement", instance, threadId: "thread-1" }), 2);
assert.equal(call<number>({ op: "threadLifecycle.threadMarkGet", instance, threadId: "thread-1" }), 2);
assert.deepEqual(call<Record<string, number>>({ op: "threadLifecycle.threadMarks", instance }), { "thread-1": 2 });
call<null>({ op: "threadLifecycle.startHold", instance, agentId: "agent-1", sideThread: false });
call<null>({ op: "threadLifecycle.startHold", instance, agentId: "agent-1", sideThread: false });
call<null>({ op: "threadLifecycle.startHold", instance, agentId: "agent-1", sideThread: true });
assert.equal(call<boolean>({ op: "threadLifecycle.startHas", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "threadLifecycle.mainStartHas", instance, agentId: "agent-1" }), true);
call<null>({ op: "threadLifecycle.startRelease", instance, agentId: "agent-1", sideThread: true });
call<null>({ op: "threadLifecycle.startRelease", instance, agentId: "agent-1", sideThread: false });
call<null>({ op: "threadLifecycle.startRelease", instance, agentId: "agent-1", sideThread: false });
assert.equal(call<boolean>({ op: "threadLifecycle.startHas", instance, agentId: "agent-1" }), false);
assert.equal(call<boolean>({ op: "threadLifecycle.mainStartHas", instance, agentId: "agent-1" }), false);
const checks: string[] = [];
const agent = { instance, agentId: "agent-1" };
const refresh = { ...agent, op: "threadLifecycle.refreshPlan", settingsReset: false, reloadable: true };
const busy = {
  ...agent,
  op: "threadLifecycle.contextBusy",
  main: false,
  compacting: false,
  starting: false,
  active: false,
};
assert.equal(call(refresh), null);
assert.equal(call(busy), false);
call({ ...agent, op: "threadLifecycle.startHold", sideThread: true });
assert.equal(call(busy), true);
assert.equal(call({ ...busy, main: true }), false);
assert.equal(call({ ...refresh, settingsReset: true }), null);
assert.equal(call({ ...agent, op: "threadLifecycle.refreshHas" }), true);
call({ ...agent, op: "threadLifecycle.startRelease", sideThread: true });
assert.deepEqual(call(refresh), { reload: true, waitForBackground: true });
checks.push("A side thread holds a settings reset until its start finishes.");

call({ ...agent, op: "threadLifecycle.startHold", sideThread: false });
assert.equal(call({ ...busy, main: true }), true);
assert.equal(call(refresh), null);
call({ ...agent, op: "threadLifecycle.startRelease", sideThread: false });
for (const reason of ["compacting", "starting", "active"]) {
  assert.equal(call({ ...busy, [reason]: true }), true);
  assert.equal(call({ ...busy, main: true, [reason]: true }), true);
}
assert.equal(call({ ...busy, main: true }), false);
checks.push("Main and provider contexts check starts, compaction, delivery and active turns.");

call({ ...agent, op: "threadLifecycle.refreshAdd", immediate: true });
call({ ...agent, op: "threadLifecycle.refreshAdd", immediate: false });
assert.deepEqual(call(refresh), { reload: true, waitForBackground: false });
assert.deepEqual(call({ ...refresh, reloadable: false }), { reload: false, waitForBackground: false });
assert.equal(call({ ...refresh, agentId: "agent-2" }), null);
call({ ...agent, op: "threadLifecycle.refreshComplete" });
assert.equal(call(refresh), null);
assert.equal(call({ ...agent, op: "threadLifecycle.mcpRefreshHas" }), false);
checks.push("An immediate request has priority until the refresh completes.");

const thread = { instance, threadId: "thread-2" };
const prepare = { ...thread, op: "threadLifecycle.refreshSessions", reloadProvider: "claude" };
const first = { state: "active", provider: "claude", externalSessionId: "session-1" };
const old = { state: "inactive", provider: "codex", externalSessionId: "session-2" };
const next = { ...first, externalSessionId: "session-3" };
const current = { ...thread, op: "threadLifecycle.runtimeUnchanged", mark: 0, hasActiveSession: true };
assert.equal(call(current), true);
assert.deepEqual(call({ ...prepare, sessions: [first, old, next] }), {
  reload: true,
  active: ["session-1", "session-3"],
});
assert.equal(call(current), false);
assert.equal(call({ ...current, mark: 1 }), true);
assert.equal(call({ ...current, mark: 1, hasActiveSession: false }), false);
checks.push("Only active sessions of the same provider can reload.");

assert.deepEqual(call({ ...prepare, sessions: [first, { ...old, state: "active" }] }), {
  reload: false,
  active: ["session-1", "session-2"],
});
assert.deepEqual(call({ ...prepare, sessions: [old] }), { reload: false, active: [] });
assert.deepEqual(call({ ...prepare, sessions: [first], reloadProvider: null }), {
  reload: false,
  active: ["session-1"],
});
checks.push("Mixed, inactive and explicitly ended sessions cannot reload.");

const marks = { op: "threadLifecycle.activeMarks", instance, threadIds: ["new", "thread-2"] };
assert.deepEqual(call(marks), [
  ["new", 0],
  ["thread-2", 4],
]);
assert.throws(() => call({ ...prepare, sessions: [first, { state: "active" }] }));
assert.equal(call({ ...current, mark: 4 }), true);
checks.push("An invalid session cannot change the thread mark.");

const compare = { ...thread, op: "threadLifecycle.givenContextChanged", current: "A💬" };
assert.equal(call(compare), false);
call({ ...thread, op: "threadLifecycle.givenContextSet", value: compare.current });
assert.equal(call(compare), false);
assert.equal(call({ ...compare, current: "B💬" }), true);
call({ ...thread, op: "threadLifecycle.givenContextDelete" });
assert.equal(call({ ...compare, current: "B💬" }), false);
checks.push("Only a change to an existing context requires a new session.");

const other = call<{ instance: number }>({ op: "threadLifecycle.create" });
call({ ...thread, op: "threadLifecycle.pendingHandoffSet", handoff: "Keep me" });
call({ instance, op: "threadLifecycle.pendingHandoffSet", threadId: "other", handoff: "💬".repeat(20_000) });
assert.equal(call({ ...thread, op: "threadLifecycle.pendingHandoffGet" }), "Keep me");
assert.equal(call({ ...thread, ...other, op: "threadLifecycle.pendingHandoffGet" }), null);
assert.equal(call({ ...current, ...other }), true);
call({ ...other, op: "threadLifecycle.drop" });
checks.push("Each service has separate handoffs and thread marks.");

call<null>({ op: "threadLifecycle.drop", instance });
const report = { ok: true, cases: 13 + checks.length, checks };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
