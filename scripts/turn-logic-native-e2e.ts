import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { type BridgeValue, bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "turn-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `turnLogic.${op}`, ...fields }))));
}

function stateCall(op: string, fields: DynamicRecord): BridgeValue {
  return bridgeValue({ op: `turnLifecycleState.${op}`, ...fields });
}

function flowCall(op: string, fields: DynamicRecord): BridgeValue {
  return bridgeValue({ op: `turnLifecycleFlow.${op}`, ...fields });
}

function resolveMarkers(value: unknown): BridgeValue {
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean" || value === null) {
    return value;
  }
  if (Array.isArray(value)) return value.map((item) => resolveMarkers(item));
  if (isDynamicRecord(value)) {
    if (typeof value["@r"] === "string" && Object.keys(value).length === 1) return value["@r"];
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, resolveMarkers(item)]));
  }
  throw new Error("Unexpected value.");
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean | null;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = false;
  try {
    run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

let available = true;
try {
  call<boolean>("memoryDrainGate", { level: "ok" });
} catch {
  available = false;
}

if (!available) {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: 22,
    failed: 0,
    cases: [
      "memoryDrainGate",
      "memoryTurnLimit",
      "memorySampledPlan",
      "memoryToldAndNotice",
      "errorWillRetry",
      "errorQuietEmpty",
      "errorUsage",
      "errorCompactionFailedAndCutOff",
      "notificationItemMessage",
      "notificationItemCompaction",
      "completionEnter",
      "dropSkippedWelcome",
      "teammateWorksInBackground",
      "turnStarted",
      "turnCompleted",
      "turnContinues",
      "finishCheck",
      "helperTextAndItems",
      "helperImagesAndSafety",
      "helperRepeatedWork",
      "helperDropAttempts",
      "helperFailureNotice",
    ].map((name) => ({ name, pass: null })),
    script: "scripts/turn-logic-native-e2e.ts",
    reason:
      "turn_logic.rs is not yet built into native/target/release/libopenbot_backend_bridge; the coordinator builds after all agents finish and reruns this script.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: report.total })}\n`);
  process.exit(0);
}

check("memoryDrainGate", () => {
  assert.equal(call<boolean>("memoryDrainGate", { level: "ok" }), true);
  assert.equal(call<boolean>("memoryDrainGate", { level: "low" }), false);
  assert.equal(call<boolean>("memoryDrainGate", { level: "critical" }), false);
});

check("memoryTurnLimit", () => {
  assert.equal(call<number | null>("memoryTurnLimit", { chosenKind: "number", chosenValue: 4, memoryLimit: 8 }), 4);
  assert.equal(call<number | null>("memoryTurnLimit", { chosenKind: "none", chosenValue: null, memoryLimit: 8 }), 8);
  assert.equal(
    call<number | null>("memoryTurnLimit", { chosenKind: "unlimited", chosenValue: null, memoryLimit: 8 }),
    null,
  );
  assert.equal(
    call<number | null>("memoryTurnLimit", { chosenKind: "none", chosenValue: null, memoryLimit: null }),
    null,
  );
});

check("memorySampledPlan", () => {
  assert.deepEqual(
    call("memorySampledPlan", { level: "low", criticalReleased: false, releasing: false, toldCount: 1 }),
    { critical: false, releaseQuiet: true, releaseIdle: true, resetReleaseFailed: false, clearTold: false },
  );
  assert.deepEqual(
    call("memorySampledPlan", { level: "critical", criticalReleased: false, releasing: false, toldCount: 0 }),
    { critical: true, releaseQuiet: true, releaseIdle: true, resetReleaseFailed: false, clearTold: false },
  );
  assert.deepEqual(call("memorySampledPlan", { level: "ok", criticalReleased: true, releasing: false, toldCount: 2 }), {
    critical: false,
    releaseQuiet: false,
    releaseIdle: false,
    resetReleaseFailed: true,
    clearTold: true,
  });
});

check("memoryToldAndNotice", () => {
  assert.equal(call<boolean>("memoryToldDecision", { alreadyTold: false }), true);
  assert.equal(call<boolean>("memoryToldDecision", { alreadyTold: true }), false);
  assert.equal(call<boolean>("memoryNoticeSuppressed", { releaseFailed: false, critical: false }), false);
  assert.equal(call<boolean>("memoryNoticeSuppressed", { releaseFailed: true, critical: false }), true);
  assert.equal(call<boolean>("memoryNoticeSuppressed", { releaseFailed: true, critical: true }), false);
});

function instanceOf(created: BridgeValue): number {
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  return created.instance;
}

function newState(): number {
  return instanceOf(bridgeValue({ op: "turnLifecycleState.create" }));
}

function newFlow(): number {
  return instanceOf(bridgeValue({ op: "turnLifecycleFlow.create" }));
}

function errorInput(state: number): DynamicRecord {
  return {
    state,
    method: "error",
    provider: "codex",
    causeCode: "provider_unavailable",
    agentId: "agent-1",
    threadId: "thread-1",
    params: { turnId: "turn-1", error: { message: "overloaded", codexErrorInfo: "serverOverloaded" } },
    now: 1000,
    runningHas: true,
    runningActedFalse: false,
    compactionTurn: false,
    quietNoUpdate: false,
    answeredOrUnasked: false,
    silentTaskReport: false,
    refusedSession: false,
    answerCutOff: false,
    mayFailOver: false,
    mayHoldError: false,
    poolHasOtherAccount: false,
    poolMovesOffAccount: false,
    backupReadyAt: null,
    taskId: null,
    reportsUsage: true,
    warningNoText: false,
    licenseText: null,
    accountSettingsText: null,
  };
}

check("errorWillRetry", () => {
  const state = newState();
  const d = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    params: { turnId: "turn-1", willRetry: true, error: { message: "overloaded", codexErrorInfo: "serverOverloaded" } },
  });
  assert.equal(d.action, "willRetry");
  assert.equal(d.capacityMessage, "overloaded");
  stateCall("drop", { instance: state });
});

check("errorQuietEmpty", () => {
  const state = newState();
  const d = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    causeCode: "empty_answer",
    quietNoUpdate: true,
    params: { turnId: "turn-2" },
  });
  assert.equal(d.action, "quietEmpty");
  assert.equal(typeof d.log, "string");
  assert.equal(stateCall("setHas", { instance: state, bucket: "quietEmptyAnswers", key: "turn-2" }), true);
  stateCall("drop", { instance: state });
});

check("errorUsage", () => {
  const state = newState();
  const d = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    causeCode: "usage_limit",
    params: { turnId: "turn-3", error: { message: "limit", codexErrorInfo: "usageLimitExceeded" } },
  });
  assert.equal(d.action, "usage");
  assert.equal(d.setTurnError, true);
  assert.equal(d.setLimitedPlan, true);
  assert.equal(stateCall("mapGet", { instance: state, bucket: "turnErrors", key: "turn-3" }), "limit");
  assert.equal(stateCall("mapHas", { instance: state, bucket: "limitedTurns", key: "turn-3" }), true);
  stateCall("drop", { instance: state });
});

check("errorCompactionFailedAndCutOff", () => {
  const state = newState();
  stateCall("mapSet", { instance: state, bucket: "observedCompactions", key: "thread-1", value: "turn-4" });
  const failed = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    causeCode: "timeout",
    params: { turnId: "turn-4", error: { message: "timeout" } },
  });
  assert.equal(failed.action, "compactionFailed");
  const cut = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    provider: "claude",
    causeCode: "provider_exited",
    params: { turnId: "turn-5", error: { message: "gone" } },
  });
  assert.equal(cut.action, "answerCutOff");
  const failover = call<DynamicRecord>("notificationError", {
    ...errorInput(state),
    causeCode: "network",
    params: { turnId: "turn-6", error: { message: "net" } },
    mayHoldError: true,
    runningHas: true,
  });
  assert.equal(failover.action, "failover");
  stateCall("drop", { instance: state });
});

function itemInput(state: number, flow: number): DynamicRecord {
  return {
    state,
    flow,
    method: "item/completed",
    provider: "claude",
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    params: { turnId: "turn-1", item: { id: "item-1", type: "agentMessage", phase: "final_answer", text: "hello" } },
    item: { id: "item-1", type: "agentMessage", phase: "final_answer", text: "hello" },
    running: null,
    compactionTurn: false,
    openClientMatches: true,
    contextCompactionEvents: false,
  };
}

check("notificationItemMessage", () => {
  const state = newState();
  const flow = newFlow();
  const p = call<DynamicRecord>("notificationItem", itemInput(state, flow));
  assert.equal(p.itemId, "item-1");
  assert.equal(p.acted, true);
  assert.equal(p.markProduced, true);
  assert.equal(p.emptyAnswer, false);
  assert.equal(p.compaction, false);
  assert.equal(stateCall("mapGet", { instance: state, bucket: "itemTurns", key: "item-1" }), "turn-1");
  stateCall("drop", { instance: state });
  flowCall("drop", { instance: flow });
});

check("notificationItemCompaction", () => {
  const state = newState();
  const flow = newFlow();
  const running = { narration: null, narrationStepKnown: false, narrationOpenTools: [], openTools: [] };
  const item = { id: "compact-1", type: "contextCompaction" };
  const params = { turnId: "turn-1", item };
  const started = call<DynamicRecord>("notificationItem", {
    state,
    flow,
    method: "item/started",
    provider: "claude",
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    params,
    item,
    running,
    compactionTurn: false,
    openClientMatches: true,
    contextCompactionEvents: true,
  });
  assert.equal(started.compaction, true);
  assert.equal(started.setCompacted, true);
  assert.equal(started.compactionCheckDeadline, true);
  assert.equal(started.observeStatus, "running");
  assert.equal(stateCall("mapGet", { instance: state, bucket: "observedCompactions", key: "thread-1" }), "turn-1");
  const completed = call<DynamicRecord>("notificationItem", {
    state,
    flow,
    method: "item/completed",
    provider: "claude",
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    params,
    item,
    running,
    compactionTurn: true,
    openClientMatches: true,
    contextCompactionEvents: true,
  });
  assert.equal(completed.compactionMark, true);
  assert.equal(completed.observeStatus, null);
  assert.equal(stateCall("mapGet", { instance: state, bucket: "observedCompactions", key: "thread-1" }), null);
  stateCall("drop", { instance: state });
  flowCall("drop", { instance: flow });
});

check("completionEnter", () => {
  const state = newState();
  const flow = newFlow();
  const e = call<DynamicRecord>("completionEnter", {
    state,
    flow,
    agentId: "agent-1",
    threadId: "thread-1",
    turnId: "turn-1",
    status: "completed",
    now: 1000,
    image: { model: null, publicThreadId: "public-1", executionThread: false, routineSession: false },
    running: { startedAt: 500, sentAt: 400, firstOutputAt: 600 },
  });
  assert.equal(e.noUpdateCalled, false);
  assert.equal(e.taskStarted, false);
  assert.equal(e.quietChannelRun, false);
  assert.equal(e.reportedFailure, null);
  assert.equal(e.reportedError, null);
  assert.equal(e.failureCause, null);
  assert.equal(e.needsFreshSession, false);
  assert.equal(e.contextFull, false);
  assert.equal(e.limitedFound, false);
  assert.equal(e.resetsAt, null);
  assert.equal(e.failover, null);
  assert.equal(e.compactionFailure, null);
  assert.deepEqual(e.timing, { waitMs: 100, firstOutputMs: 100, durationMs: 500 });
  assert.equal(stateCall("setHas", { instance: state, bucket: "completingTurns", key: "turn-1" }), true);
  stateCall("drop", { instance: state });
  flowCall("drop", { instance: flow });
});

check("dropSkippedWelcome", () => {
  const state = newState();
  const flow = newFlow();
  stateCall("setAdd", { instance: state, bucket: "skippedWelcomes", key: "turn-9" });
  const removed = call<string[]>("dropSkippedWelcome", {
    state,
    flow,
    turnId: "turn-9",
    messages: [
      { id: "message-1", author: "assistant", turnId: "turn-9", text: "hi" },
      { id: "message-2", author: "system", turnId: null, text: "note" },
      { id: "message-3", author: "assistant", turnId: "other", text: "other" },
    ],
  });
  assert.deepEqual(removed, ["message-1"]);
  stateCall("drop", { instance: state });
  flowCall("drop", { instance: flow });
});

check("teammateWorksInBackground", () => {
  const state = newState();
  stateCall("mapSet", {
    instance: state,
    bucket: "lastResults",
    key: "worker\u0000public-thread",
    value: {
      interim: true,
      requests: [{ delivery: { sender: { kind: "agent", agentId: "agent-1" } }, senderTaskId: "task-1" }],
    },
  });
  assert.equal(
    call<boolean>("teammateWorksInBackground", {
      state,
      agentId: "agent-1",
      taskId: "task-1",
      waiting: [{ agentId: "worker", publicThreadId: "public-thread" }],
    }),
    true,
  );
  assert.equal(
    call<boolean>("teammateWorksInBackground", {
      state,
      agentId: "agent-1",
      taskId: "task-2",
      waiting: [{ agentId: "worker", publicThreadId: "public-thread" }],
    }),
    false,
  );
  stateCall("drop", { instance: state });
});

check("turnStarted", () => {
  const flow = newFlow();
  const p = call<DynamicRecord>("turnStarted", {
    flow,
    provider: "claude",
    params: {
      turn: { id: "turn-1" },
      unprompted: true,
      continues: ["origin-1", "origin-2"],
      taskReports: [
        { origin: "report-origin", text: "line-1" },
        { origin: "report-origin", text: "line-2" },
      ],
    },
    threadId: "thread-1",
    agentId: "agent-1",
  });
  assert.equal(p.cm, false);
  assert.equal(p.turnId, "turn-1");
  assert.equal(p.unprompted, true);
  assert.deepEqual(p.continues, ["origin-1", "origin-2"]);
  assert.deepEqual(p.reports, [["report-origin", ["line-1", "line-2"]]]);
  assert.deepEqual(flowCall("sog", { instance: flow, turnId: "turn-1" }), ["origin-1", "origin-2"]);
  flowCall("drop", { instance: flow });
});

check("turnCompleted", () => {
  const state = newState();
  const flow = newFlow();
  const p = call<DynamicRecord>("turnCompleted", {
    state,
    flow,
    reported: "completed",
    noAnswer: false,
    threadId: "thread-1",
    turnId: "turn-1",
    turnStopped: false,
  });
  assert.equal(p.status, "completed");
  assert.equal(p.completed, true);
  assert.equal(p.cc, true);
  assert.equal(p.fs, false);
  assert.equal(p.observed, false);
  stateCall("drop", { instance: state });
  flowCall("drop", { instance: flow });
});

check("turnContinues", () => {
  const flow = newFlow();
  const p = call<DynamicRecord>("turnContinues", {
    flow,
    turnId: "turn-1",
    params: { continues: "origin-3", report: "report-3" },
    existing: ["origin-1"],
    reports: [["origin-1", ["report-1"]]],
  });
  assert.deepEqual(p.c, ["origin-1", "origin-3"]);
  assert.deepEqual(p.r, [
    ["origin-1", ["report-1"]],
    ["origin-3", ["report-3"]],
  ]);
  assert.deepEqual(flowCall("sog", { instance: flow, turnId: "turn-1" }), ["origin-3"]);
  flowCall("drop", { instance: flow });
});

check("finishCheck", () => {
  const serialized = call<DynamicRecord>("finishCheckSerialize", {
    t: "turn-1",
    o: null,
    d: [{ delivery: { id: "delivery-1", text: "hello", sender: { kind: "user" } } }],
    m: [{ id: "message-1", author: "user", turnId: "turn-1", text: "hello" }],
    s: [],
    oc: [],
    p: null,
    a: "done",
    g: [],
    c: 0,
    aw: false,
    r: [],
    cf: [null],
    l: 6,
  });
  const resolved = resolveMarkers(serialized);
  const built = call<DynamicRecord | null>("finishCheckBuild", { s: resolved });
  assert.ok(built);
  assert.equal(built.skip, false);
  assert.deepEqual(built.request, ["hello"]);
  assert.equal(built.answer, "done");
  assert.deepEqual(built.context, []);
  const empty = call<DynamicRecord>("finishCheckSerialize", {
    t: "turn-1",
    o: null,
    d: [],
    m: [],
    s: [],
    oc: [],
    p: null,
    a: "done",
    g: [],
    c: 0,
    aw: false,
    r: [],
    cf: [],
    l: 6,
  });
  const emptyResolved = resolveMarkers(empty);
  assert.equal(call("finishCheckBuild", { s: emptyResolved }), null);
});

check("helperTextAndItems", () => {
  assert.deepEqual(
    call("turnMessageFields", {
      message: {
        author: "assistant",
        turnId: "turn-1",
        itemType: "final_answer",
        text: "hello",
        status: "completed",
        attachments: [{ id: "file" }],
      },
    }),
    {
      author: "assistant",
      turnId: "turn-1",
      itemType: "final_answer",
      text: "hello",
      status: "completed",
      hasAttachments: true,
      hasImage: false,
      hasVideo: false,
      hasQuestionPrompt: false,
      hasUiBlock: false,
      hasLetterNumber: false,
      isFiller: false,
    },
  );
  assert.equal(call("commandLine", { command: "ls", argumentsCommand: "pwd" }), "ls");
  assert.equal(call("commandLine", { command: null, argumentsCommand: "pwd" }), "pwd");
  assert.equal(call("commandLine", { command: null, argumentsCommand: null }), "");
  assert.equal(
    call("isReplyAnswer", {
      message: { author: "assistant", itemType: "final_answer", status: "completed", text: " yes " },
    }),
    true,
  );
  assert.equal(
    call("isReplyAnswer", {
      message: { author: "assistant", itemType: "final_answer", status: "completed", text: "   " },
    }),
    false,
  );
  assert.equal(
    call("showsOutput", {
      message: { author: "assistant", itemType: "agentMessage", text: "hello" },
    }),
    true,
  );
  assert.equal(
    call("showsOutput", {
      message: { author: "assistant", itemType: "commentary", text: "hello" },
    }),
    false,
  );
  assert.equal(
    call("subagentStates", {
      subagents: [
        { id: "one", status: "running" },
        { id: "two", status: "completed" },
      ],
    }),
    "one:running\ntwo:completed",
  );
  assert.deepEqual(
    call("startedTaskReports", {
      params: {
        taskReports: [
          { origin: "origin", text: "a" },
          { origin: "origin", text: "b" },
          { origin: "second", text: "c" },
        ],
      },
    }),
    [
      ["origin", ["a", "b"]],
      ["second", ["c"]],
    ],
  );
  assert.equal(call("isStreamingDelta", { method: "item/agentMessage/delta" }), true);
  assert.equal(call("isStreamingDelta", { method: "item/started" }), false);
  assert.equal(
    call("isRefusedGeminiToken", {
      provider: "antigravity",
      message: "Request had invalid authentication credentials",
    }),
    true,
  );
  assert.equal(
    call("isRefusedGeminiToken", { provider: "codex", message: "Request had invalid authentication credentials" }),
    false,
  );
  assert.equal(call("teammateReply", { senderKind: "agent", replyToMessageId: "message-1" }), true);
  assert.equal(call("teammateReply", { senderKind: "user", replyToMessageId: "message-1" }), false);
});

check("helperImagesAndSafety", () => {
  assert.deepEqual(
    call("failedTurnImages", {
      deliveries: [
        {
          delivery: { sender: { kind: "user" } },
          managedAttachments: [
            { kind: "image", path: "/tmp/a.png" },
            { kind: "file", path: "/tmp/a.txt" },
          ],
        },
        {
          delivery: { sender: { kind: "agent" } },
          managedAttachments: [{ kind: "image", path: "/tmp/b.png" }],
        },
      ],
    }),
    ["/tmp/a.png"],
  );
  assert.equal(
    call("safetyBlockText", {
      providerId: "claude",
      dropped: true,
      texts: { claudeDropped: "dropped", claudeKept: "kept", codexDropped: "cd", codexKept: "ck" },
    }),
    "dropped",
  );
  assert.equal(
    call("safetyBlockText", {
      providerId: "codex",
      dropped: false,
      texts: { claudeDropped: "dropped", claudeKept: "kept", codexDropped: "cd", codexKept: "ck" },
    }),
    "ck",
  );
});

check("helperRepeatedWork", () => {
  assert.equal(call("isRepeatedWork", { item: { type: "userMessage", text: "x" } }), false);
  assert.equal(call("isRepeatedWork", { item: { type: "toolCall", text: "x" } }), true);
  assert.equal(call("isRepeatedWork", { item: { type: "agentMessage", phase: "commentary", text: "x" } }), false);
  assert.equal(call("isRepeatedWork", { item: { type: "agentMessage", phase: "final_answer", text: " " } }), false);
  assert.equal(call("isRepeatedWork", { item: { type: "agentMessage", phase: "final_answer", text: "x" } }), true);
  assert.equal(
    call("isRepeatedWork", { item: { type: "agentMessage", phase: "final_answer", text: "x", failureReport: true } }),
    false,
  );
});

check("helperDropAttempts", () => {
  const messages = [
    { author: "assistant", turnId: "turn-1", itemType: "agentMessage", text: "  " },
    { author: "assistant", turnId: "turn-1", itemType: "final_answer", text: "" },
    { author: "user", turnId: "turn-1", itemType: "agentMessage", text: "" },
  ];
  assert.deepEqual(call("dropEmptyAttempts", { messages, turnId: "turn-1" }), [0, 1]);
  assert.equal(
    call("isEmptyAttemptText", {
      message: messages[0],
      turnId: "turn-1",
    }),
    true,
  );
  assert.equal(
    call("isEmptyAttemptText", {
      message: messages[1],
      turnId: "turn-1",
    }),
    false,
  );
});

check("helperFailureNotice", () => {
  const message = call<DynamicRecord>("turnFailureNotice", {
    turnId: "turn-1",
    createdAt: "2026-12-21T00:00:00.000Z",
    itemType: "turn_failure",
    text: "failure",
  });
  assert.equal(message.id, "turn-1:turn-failure");
  assert.equal(message.author, "system");
  assert.equal(message.text, "failure");
});

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} turn logic case(s) differ. See ${join(out, "report.json")}`);
}
