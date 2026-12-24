import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";
import { nativeInlineAdapter } from "../src/backend/native-request";
const serviceNative = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1");

function service() {
  const state = bridgeValue({ op: "agentService.create" });
  assert.ok(isDynamicRecord(state) && typeof state.instance === "number");
  const instance = state.instance;
  return (method: string, args: DynamicRecord = {}) => bridgeValue({ op: `agentService.${method}`, instance, ...args });
}

const call = service();
const other = service();
const agentId = "agent";
const threadId = "thread";
const turnId = "turn";
const base = {
  agentId,
  threadId,
  turnId,
  deliveryId: "message",
  taskId: null,
  taskStoppedTurnId: null,
  explain: true,
  mode: "steer",
  answersQuestion: false,
};
const ready = { provider: true, routine: false, request: false };
const steer = (facts: DynamicRecord, args: DynamicRecord = {}) => call("dispatch.steer", { ...base, facts, ...args });
const queued = (reason: string | null = null, fallback: string | null = null) => ({
  action: "queue",
  reason,
  fallback,
});
const running = { action: "steer", turnId };

function steerMessages() {
  assert.deepEqual(steer({}), { probe: "provider", turnId });
  assert.deepEqual(steer({ provider: true }), { probe: "routine", turnId });
  assert.deepEqual(steer({ provider: true, routine: false }), { probe: "request", turnId });
  assert.deepEqual(steer({ provider: false }), queued("provider-unsupported", "provider-unsupported"));
  assert.deepEqual(steer({ provider: false }, { mode: "queue" }), queued("provider-unsupported"));
  const routine = { provider: true, routine: true };
  assert.deepEqual(steer(routine), queued("routine-run", "steer-failed"));
  assert.deepEqual(steer(routine, { explain: false }), queued("routine-run"));
  assert.deepEqual(steer(ready, { mode: "queue" }), queued("recipient-queues"));
  const request = { ...ready, request: true };
  assert.deepEqual(steer(request), queued("recipient-queues", "steer-failed"));
  assert.deepEqual(steer(request, { answersQuestion: true }), running);
  assert.deepEqual(steer(request, { explain: false }), running);
  assert.deepEqual(steer(ready), running);
  call("stoppedTurnSet", { agentId, turnId });
  assert.deepEqual(steer({}), queued());
  assert.equal(call("dispatch.stopHolds", base), true);
  assert.equal(other("dispatch.stopHolds", base), false);
  call("failedStopSet", { key: agentId, value: turnId });
  assert.deepEqual(steer(ready), running);
  const task = { taskId: "task", taskStoppedTurnId: turnId };
  assert.deepEqual(steer({}, task), queued());
  const key = `${agentId}\0task`;
  call("failedStopSet", { key, value: turnId });
  assert.deepEqual(steer(ready, task), running);
  call("failedStopDelete", { key });
  assert.equal(call("dispatch.stopHolds", { ...base, ...task }), true);
  assert.equal(call("dispatch.stopHolds", base), false);
}

function startTurn() {
  const pending = { turnId: null };
  assert.deepEqual(steer({}, pending), { probe: "lane", turnId: "" });
  assert.deepEqual(steer({ lane: false }, pending), queued());
  assert.deepEqual(steer({}, { ...pending, mode: "queue" }), queued());
  assert.deepEqual(steer({}, { ...pending, threadId: null }), queued());
  assert.deepEqual(steer({}, { ...pending, explain: false }), queued());
  assert.deepEqual(call("dispatch.steerIds"), []);
  const ids = ["first", "missing", "fallback", "other", "completed", "task", "other-agent"];
  for (const deliveryId of ids)
    assert.deepEqual(
      steer(
        { lane: true },
        {
          ...pending,
          deliveryId,
          taskId: deliveryId === "task" ? "task-id" : null,
          threadId: deliveryId === "other" ? "second" : threadId,
          agentId: deliveryId === "other-agent" ? "another" : agentId,
        },
      ),
      queued(),
    );
  assert.deepEqual(call("dispatch.steerIds"), ids);
  assert.deepEqual(other("dispatch.steerIds"), []);
  const deliveries = ids.map((deliveryId) => ({
    deliveryId,
    status: deliveryId === "missing" ? null : deliveryId === "completed" ? "completed" : "queued",
    fallback: deliveryId === "fallback",
  }));
  const take = (thread: string) => call("dispatch.takeSteers", { threadId: thread, agentId, deliveries });
  assert.throws(() => call("dispatch.takeSteers", { threadId, agentId, deliveries: [...deliveries, {}] }));
  assert.deepEqual(call("dispatch.steerIds"), ids);
  const waiting = take(threadId);
  assert.deepEqual(waiting, [
    { deliveryId: "first", taskId: null },
    { deliveryId: "task", taskId: "task-id" },
  ]);
  assert.deepEqual(take(threadId), []);
  assert.deepEqual(take("second"), [{ deliveryId: "other", taskId: null }]);
  assert.deepEqual(call("dispatch.steerIds"), ["other-agent"]);
  return waiting;
}

function skipWelcome() {
  const skip = (status: string, linked: string | null, started: string | null) =>
    call("dispatch.skipWelcome", { agentId, status, turnId: linked, startedTurnId: started });
  const take = (ownThreadId: string) => call("dispatch.takeWelcome", { agentId, threadId, ownThreadId });
  assert.deepEqual(skip("queued", null, turnId), { action: "cancel" });
  assert.deepEqual(skip("starting", null, turnId), { action: "interrupt", turnId });
  assert.deepEqual(skip("running", turnId, "another"), { action: "interrupt", turnId });
  assert.equal(take(threadId), false);
  assert.deepEqual(skip("starting", null, null), { action: "defer" });
  assert.equal(take("second"), false);
  assert.equal(take(threadId), true);
  assert.equal(take(threadId), false);
}

function recover() {
  const candidates = (queuedIds: string[]) =>
    call("dispatch.unsavedTurns", {
      queuedIds,
      running: [
        { turnId: "saved", ended: true },
        { turnId: "retry", ended: false },
        { turnId: "working", ended: false },
        { turnId: "ended", ended: true },
      ],
    });
  call("unsavedTurnEndSet", { turnId: "saved", queued: "a\nb" });
  call("unsavedTurnEndSet", { turnId: "retry", queued: "" });
  const result = candidates(["a", "b"]);
  assert.deepEqual(result, { queued: "a\nb", turnIds: ["retry", "ended"] });
  assert.deepEqual(candidates([]), { queued: "", turnIds: ["saved", "ended"] });
  call("unsavedTurnEndDelete", { turnId: "retry" });
  assert.deepEqual(candidates(["b", "a"]), { queued: "b\na", turnIds: ["saved", "ended"] });
  const begin = () => call("dispatch.beginTaskSettlement", { agentId });
  assert.equal(begin(), true);
  assert.equal(begin(), false);
  assert.equal(other("dispatch.beginTaskSettlement", { agentId }), true);
  call("settlingTaskDelete", { agentId });
  assert.equal(begin(), true);
  return result;
}

function readPool() {
  const provider = "claude";
  const interval = 240_000;
  const begin = (now: number) => call("dispatch.beginPoolRead", { provider, now, interval });
  assert.equal(begin(interval), true);
  assert.equal(begin(interval * 2), false);
  assert.equal(call("poolReadGet", { provider }), interval);
  call("poolReadingDelete", { provider });
  assert.equal(begin(interval * 2 - 1), false);
  assert.equal(begin(interval * 2), true);
  call("poolReadingDelete", { provider });
  call("poolReadDelete", { provider });
  assert.equal(begin(interval * 2), true);
}

function limitDeliveries() {
  const ids = Array.from({ length: 201 }, (_, index) => String(index));
  call("dispatch.noteChrome", { deliveryIds: ids.slice(0, 200) });
  call("dispatch.noteChrome", { deliveryIds: ["0", "200"] });
  assert.deepEqual(call("fromChromeKeys"), ids.slice(1));
  for (const deliveryId of ids.slice(0, 51)) call("dispatch.noteVoice", { deliveryId, value: { text: deliveryId } });
  assert.equal(call("liveVoiceGet", { deliveryId: "0" }), null);
  assert.deepEqual(call("liveVoiceGet", { deliveryId: "1" }), { text: "1" });
  assert.deepEqual(call("liveVoiceKeys"), ids.slice(1, 51));
  return { chrome: call("fromChromeSize"), voice: call("liveVoiceSize") };
}

function signInChanges() {
  const update = (providers: { id: string; state: string }[]) => call("dispatch.providerStatus", { providers });
  const codex = { id: "codex", state: "sign-in-required" };
  const claude = { ...codex, id: "claude" };
  const pi = { ...codex, id: "pi" };
  const entered = update([codex, claude, codex]);
  assert.deepEqual(entered, { changed: ["codex", "claude"], resumed: [] });
  assert.deepEqual(update([codex, claude]), { changed: [], resumed: [] });
  assert.deepEqual(other("dispatch.providerStatus", { providers: [] }), { changed: [], resumed: [] });
  const changed = update([{ ...codex, state: "ready" }, pi]);
  assert.deepEqual(changed, { changed: ["pi", "codex", "claude"], resumed: ["codex", "claude"] });
  const cleared = update([]);
  assert.deepEqual(cleared, { changed: ["pi"], resumed: ["pi"] });
  assert.deepEqual(update([]), { changed: [], resumed: [] });
  return { entered, changed, cleared };
}

function activeWork() {
  const held = { started: false, working: false, queued: true, waiting: true, draining: true };
  const work = (agents: (typeof held)[], flags: DynamicRecord = {}) =>
    call("dispatch.activeWork", {
      agents,
      agentTurn: false,
      routine: false,
      channelRoutine: false,
      channel: false,
      provider: false,
      question: false,
      ...flags,
    });
  assert.deepEqual(work([held]), []);
  assert.deepEqual(work([{ ...held, working: true }]), ["drain-task"]);
  assert.deepEqual(work([{ ...held, started: true }]), ["agent-turn", "drain-task"]);
  assert.deepEqual(work([{ ...held, waiting: false, draining: false }]), ["queued-delivery"]);
  assert.deepEqual(work([], { agentTurn: true, channelRoutine: true }), ["agent-turn", "routine-run"]);
  const running = work(
    [
      { ...held, started: true },
      { ...held, waiting: false },
    ],
    {
      routine: true,
      channelRoutine: true,
      channel: true,
      provider: true,
      question: true,
    },
  );
  assert.deepEqual(running, [
    "agent-turn",
    "queued-delivery",
    "drain-task",
    "routine-run",
    "channel-work",
    "provider-process",
    "open-question",
  ]);
  assert.deepEqual(work([], { question: true }), ["open-question"]);
  return running;
}

function retryModels() {
  const current = { provider: "codex", model: "base" };
  const backup = { ...current, model: "backup", usageReady: true };
  const choices = [
    { ...current, usageReady: true, providerAccountId: "default" },
    { ...backup, usageReady: false },
    { ...backup, model: "restricted", enforcement: "confined-process" },
    backup,
    { ...backup, providerAccountId: "default" },
    { ...backup, providerAccountId: "second" },
    { ...backup, provider: "claude" },
  ];
  const select = (canConfine: boolean, workspaceEnforced: boolean, limit: number) =>
    serviceNative.select("numbers", {
      op: "retryModels",
      current,
      choices,
      defaultAccountId: "default",
      limit,
      workspaceEnforced,
      canConfine,
    });
  const restricted = select(false, true, 4);
  const allowed = select(true, true, 4);
  assert.deepEqual(restricted, [3, 5, 6]);
  assert.deepEqual(allowed, [2, 3, 5, 6]);
  assert.deepEqual(select(false, false, 2), [2, 3]);
  assert.deepEqual(select(false, false, 0), []);
  return { restricted, allowed };
}

try {
  steerMessages();
  const waiting = startTurn();
  skipWelcome();
  const recovery = recover();
  readPool();
  const retained = limitDeliveries();
  const signIn = signInChanges();
  const work = activeWork();
  const retries = retryModels();
  call("clear");
  assert.deepEqual(call("dispatch.steerIds"), []);
  assert.equal(call("liveVoiceSize"), 0);
  assert.equal(call("fromChromeSize"), 0);
  assert.equal(call("settlingTaskHas", { agentId }), false);
  assert.equal(other("settlingTaskHas", { agentId }), true);
  const out = join(import.meta.dirname, "..", ".openbot-build", "agent-service-dispatch-e2e");
  mkdirSync(out, { recursive: true });
  writeFileSync(
    join(out, "report.json"),
    `${JSON.stringify({ waiting, recovery, retained, signIn, work, retries }, null, 2)}\n`,
  );
} finally {
  call("drop");
  other("drop");
}
