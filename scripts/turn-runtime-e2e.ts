import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { TurnRuntime } from "../src/backend/agent/turn-lifecycle-state-native";

const out = resolve(import.meta.dirname, "../.openbot-build/turn-runtime-e2e");
const passed: string[] = [];
const runtime = new TurnRuntime();
const peer = new TurnRuntime();
const turnId = "turn-1";
const agentId = "agent-a";
const threadId = "thread-a";
const parent = { turnId, agentId, threadId };
try {
  const start = { pickedAt: 70, providerStartMs: 22 };
  runtime.send({ action: "starting", ids: ["old", "a", "b"], start, limit: 2 });
  assert.equal(runtime.takeStart("old"), null);
  assert.equal(peer.takeStart("a"), null);
  assert.deepEqual(runtime.takeStart("a"), start);
  assert.equal(runtime.takeStart("a"), null);
  runtime.send({
    action: "keepTiming",
    turnId,
    limit: 2,
    timing: { startedAt: 90, sentAt: 72, ...start, firstOutputAt: 122, compacted: true, contextTokens: 400 },
  });
  assert.deepEqual(runtime.takeTiming(turnId), {
    compacted: true,
    contextTokens: 400,
    contextWindowTokens: null,
    queueWaitMs: 0,
    startMs: 20,
    providerStartMs: 22,
    firstOutputMs: 32,
  });
  assert.equal(runtime.takeTiming(turnId), null);
  passed.push("Delivery start and timing are private to the service, bounded and read once");

  const retry = (capacity = false) => runtime.retry(turnId, capacity, 3);
  assert.deepEqual(
    [retry(), retry(), retry(), retry(), retry(true), retry(true)].map(({ notice }) => notice),
    [false, false, true, false, true, false],
  );
  assert.deepEqual(
    runtime.progress(turnId, {
      method: "item/reasoning/summaryPartAdded",
      deltaNonBlank: false,
      itemTypeCommentary: true,
      messageTextEmpty: true,
    }),
    { traceKind: "reasoning", skipEmptySummaryPart: true, markAgent: false, markAny: false },
  );
  assert.deepEqual(retry(), { attempts: 7, notice: true });
  assert.deepEqual(retry(true), { attempts: 8, notice: true });
  runtime.send({ action: "giveUp", turnId, attempts: 8, limit: 2 });
  runtime.send({ action: "clearRetry", turnId });
  assert.equal(runtime.send({ action: "exhausted", turnId }).attempts, 8);
  runtime.send({ action: "requeue", turnId });
  assert.equal(runtime.send({ action: "exhausted", turnId }).attempts, null);
  assert.equal(retry().attempts, 1);
  passed.push("Progress enables retry and capacity notices again without losing the attempt count");

  const answer = { id: "answer", author: "assistant", itemType: "final_answer", status: "completed", hasText: true };
  const candidates = [
    answer,
    { ...answer, id: "blank", hasText: false },
    { ...answer, id: "note", itemType: "commentary" },
  ];
  const replace = (replacement: string) => runtime.ids({ action: "replaceAnswer", turnId, replacement, candidates });
  for (const { id } of candidates) {
    runtime.send({ action: "item", turnId, id, user: false });
    runtime.send({ action: "rememberAnswer", turnId, candidates });
  }
  assert.deepEqual(replace("answer"), []);
  assert.deepEqual(replace("new"), ["answer"]);
  assert.deepEqual(replace("new"), []);
  runtime.send({ action: "item", turnId, id: "answer", user: false });
  runtime.send({ action: "rememberAnswer", turnId, candidates });
  runtime.send({ action: "item", turnId, id: "next", user: true });
  assert.deepEqual(replace("new"), []);
  passed.push("Only replaced final answers are removed, and user input resets the selection");

  const queue = (client: string, threadId: string, children: string[] = []) =>
    runtime.send({ action: "queue", client, threadId, owned: children.length > 0, children }).key;
  assert.equal(queue("one", threadId, ["child"]), threadId);
  assert.equal(queue("two", "child"), "child");
  assert.equal(queue("one", "child"), threadId);
  assert.equal(runtime.parent("child"), undefined);
  runtime.send({ action: "drained", client: "one", threadId });
  assert.equal(queue("one", "child"), "child");
  passed.push("Pending child events share the client queue without granting parent access");

  for (const id of [turnId, "turn-2"]) {
    assert.equal(runtime.value({ action: "track", agentId, turnId: id, running: true }), true);
    runtime.send({ action: "bindThread", parent: { ...parent, turnId: id } });
  }
  assert.deepEqual(runtime.latest(new Set([agentId])), [{ agentId, turnId: "turn-2" }]);
  assert.deepEqual(runtime.ids({ action: "threadTurns", threadId, agentId }), [turnId, "turn-2"]);
  assert.equal(runtime.value({ action: "forgetThread", threadId }), true);
  assert.deepEqual(runtime.latest(new Set([agentId])), []);
  runtime.send({
    action: "children",
    parent,
    updates: [
      ["child", true],
      ["stopped", false],
    ],
  });
  runtime.activity({ ...parent, turnId: "turn-2" }, "next", "started");
  runtime.activity({ ...parent, agentId: "other" }, "unrelated", "started");
  const working = (running: string[]) =>
    runtime.ids({ action: "workingChildren", turnId, agentId, running, live: ["child", "next", "unrelated"] });
  assert.deepEqual(working(["turn-2"]), ["child"]);
  assert.deepEqual(working([]), ["child", "next"]);
  assert.equal(runtime.parent("child", [turnId]), undefined);
  assert.deepEqual(runtime.parent("child", []), parent);
  assert.deepEqual(working([]), []);
  runtime.send({ action: "forgetAgent", agentId });
  assert.equal(runtime.parent("next"), undefined);
  assert.equal(runtime.parent("unrelated")?.agentId, "other");
  passed.push("Active children stay with their owner and can finish after the parent stops");

  const stop = {
    kind: "loop" as const,
    agentId,
    turnId,
    chat: "chat",
    now: 0,
    providerIsCodex: true,
    agentIsCodex: true,
    isRoutineSession: false,
    loopFailure: false,
  };
  const failure = {
    kind: "finish" as const,
    ...parent,
    chat: "chat",
    status: "failed",
    provider: "codex",
    refused: false,
    loopFailure: true,
    count: false,
    needsFreshSession: false,
  };
  assert.equal(runtime.recovery({ ...stop, isRoutineSession: true }), false);
  assert.equal(runtime.recovery(stop), true);
  assert.deepEqual(runtime.finish(failure), { freshAfterLoop: true, failingSession: true });
  assert.equal(runtime.finish(failure).failingSession, false);
  runtime.send({ action: "recovery", event: { kind: "restart", agentId, chat: stop.chat, now: 5 } });
  assert.equal(runtime.recovery({ ...stop, now: 3_600_004 }), false);
  assert.equal(runtime.recovery({ ...stop, now: 3_600_005 }), true);
  runtime.finish({ ...failure, status: "completed", loopFailure: false });
  assert.equal(runtime.recovery({ ...stop, now: 10 }), true);
  passed.push("A loop can trigger only one restart per chat in an hour, and success resets it");

  const session = {
    ...failure,
    provider: "antigravity",
    threadId: "session",
    turnId: "another",
    loopFailure: false,
    count: true,
  };
  assert.equal(runtime.finish(session).failingSession, false);
  assert.equal(runtime.finish({ ...session, count: false }).failingSession, false);
  assert.equal(runtime.finish({ ...session, refused: true }).failingSession, false);
  assert.equal(runtime.finish(session).failingSession, true);
  assert.equal(runtime.finish(session).failingSession, false);
  runtime.finish({ ...session, status: "completed" });
  assert.equal(runtime.finish(session).failingSession, false);
  assert.equal(runtime.finish({ ...session, needsFreshSession: true }).failingSession, true);
  passed.push("Only eligible failures count toward session replacement");

  runtime.send({ action: "recovery", event: { kind: "completed", turnId, quiet: true, followUp: false } });
  runtime.send({ action: "recovery", event: { kind: "completed", turnId: "follow", quiet: false, followUp: true } });
  assert.equal(runtime.recovery({ kind: "continues", turns: [turnId, "follow"] }), true);
  assert.equal(runtime.recovery({ kind: "continues", turns: [turnId, "ordinary"] }), false);
  const note = { turnId, messageId: "result" };
  runtime.send({ action: "recovery", event: { ...note, kind: "keepNote" } });
  assert.equal(runtime.recovery({ kind: "hasNote", ...note }), true);
  for (const id of ["old", "second", "old", "third"]) runtime.send({ action: "end", turnId: id, limit: 2 });
  assert.equal(runtime.value({ action: "ended", turnId: "old" }), false);
  assert.equal(runtime.value({ action: "ended", turnId: "second" }), true);
  runtime.send({ action: "dispose" });
  assert.equal(runtime.recovery({ kind: "hasNote", ...note }), false);
  assert.equal(runtime.takeStart("b"), null);
  assert.equal(runtime.parent("unrelated"), undefined);
  passed.push("Quiet continuations, result notes, history order and disposal");
} finally {
  runtime.send({ action: "dispose" });
  peer.send({ action: "dispose" });
}
const report = JSON.stringify({ ok: true, passed });
await mkdir(out, { recursive: true });
await writeFile(resolve(out, "report.json"), `${report}\n`);
process.stdout.write(`${report}\n`);
