import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "scheduler-voice-logic-native-e2e");
mkdirSync(out, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `schedulerVoiceLogic.${op}`, ...payload }))),
  );
}

function direct<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

check("lane-for-and-of", () => {
  assert.deepEqual(call("lnf", { a: ["agent-1", null] }), {
    agentId: "agent-1",
    taskId: null,
    key: "agent-1",
    messaging: false,
    channelId: null,
    ownTaskId: null,
  });
  assert.deepEqual(call("lnf", { a: ["agent-1", "task-1"] }), {
    agentId: "agent-1",
    taskId: "task-1",
    key: "agent-1\0task-1",
    messaging: false,
    channelId: null,
    ownTaskId: "task-1",
  });
  assert.deepEqual(call("lnf", { a: ["agent-1", "\u0001messaging"] }), {
    agentId: "agent-1",
    taskId: "\u0001messaging",
    key: "agent-1\0\u0001messaging",
    messaging: true,
    channelId: null,
    ownTaskId: null,
  });
  assert.deepEqual(call("lnf", { a: ["agent-1", "\u0001channel:c1"] }), {
    agentId: "agent-1",
    taskId: "\u0001channel:c1",
    key: "agent-1\0\u0001channel:c1",
    messaging: false,
    channelId: "c1",
    ownTaskId: null,
  });
  assert.equal(call<DynamicRecord>("lof", { a: ["agent-1\0task-9"] }).agentId, "agent-1");
  assert.equal(call<DynamicRecord>("lof", { a: ["agent-1\0task-9"] }).taskId, "task-9");
});

check("lane-keys-owners-owned", () => {
  assert.deepEqual(call("owk", { a: ["agent-1", ["agent-1", "agent-1\0t", "agent-2"]] }), ["agent-1", "agent-1\0t"]);
  assert.deepEqual(
    call("lks", {
      a: ["\u0001messaging", [{ g: "agent-1", t: ["task-1"], c: ["\u0001channel:c1"] }]],
    }),
    ["agent-1", "agent-1\0\u0001messaging", "agent-1\0task-1", "agent-1\0\u0001channel:c1"],
  );
  assert.deepEqual(call("lwo", { a: [["a", "a\0t", "b", "a"]] }), ["a", "b"]);
});

check("delivery-plan", () => {
  const routine = call<DynamicRecord>("dlp", {
    a: ["agent-1", "lane-1", "task-1", "routine", false, false, false, true],
  });
  assert.equal(routine.ownSession, true);
  assert.equal(routine.includeReplies, false);
  assert.equal(routine.includeUsers, false);
  assert.equal(routine.startWithLater, false);
  assert.equal(routine.holdRefresh, true);
  assert.equal(routine.needsExecution, true);
  assert.equal(routine.canWake, false);
  const agent = call<DynamicRecord>("dlp", {
    a: ["agent-1", null, null, "agent", false, false, false, false],
  });
  assert.equal(agent.ownSession, false);
  assert.equal(agent.includeReplies, true);
  assert.equal(agent.includeUsers, true);
  assert.equal(agent.startWithLater, false);
  assert.equal(agent.holdRefresh, false);
  assert.equal(agent.needsExecution, false);
  assert.equal(agent.canWake, true);
  assert.equal(call("osn", { a: ["routine", null, false, false, false] }), true);
  assert.equal(call("osn", { a: ["routine", null, false, true, false] }), false);
  assert.equal(call("osn", { a: ["routine", "task", true, true, false] }), true);
});

check("compaction-and-capacity", () => {
  assert.equal(call("cmh", { a: [null, "c1", null, [["p", "c1", false, false]]] }), true);
  assert.equal(call("cmh", { a: ["\u0001messaging", null, null, [["p", null, true, false]]] }), true);
  assert.equal(call("cmh", { a: [null, null, null, [["p", null, false, false]]] }), true);
  assert.equal(call("cmh", { a: ["t", null, "thread-1", [["thread-1", null, false, true]]] }), true);
  assert.equal(call("cmh", { a: ["t", null, null, [["other", null, false, true]]] }), false);
  assert.equal(call("ctl", { a: [5, ["t1", "t2"]] }), 3);
  assert.equal(call("ctl", { a: [2, ["t1", "t2"]] }), 1);
});

check("lane-hold", () => {
  const base = [
    "task-1",
    "c1",
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    [],
    [],
    [],
    4,
    false,
    false,
    false,
    false,
    false,
    [],
    null,
    false,
    false,
    false,
    false,
  ];
  assert.equal(call("lhd", { a: base }), null);
  assert.equal(call("lhd", { a: ["task-1", ...base.slice(1, 2), true, ...base.slice(3)] }), "deleting");
  assert.equal(call("lhd", { a: ["task-1", ...base.slice(1, 3), true, ...base.slice(4)] }), "session-settings");
  const active = [...base];
  active[4] = true;
  assert.equal(call("lhd", { a: active }), "active-turn");
  const closed = [...base];
  closed[8] = true;
  assert.equal(call("lhd", { a: closed }), "task-closed");
  const usage = [...base];
  usage[21] = true;
  assert.equal(call("lhd", { a: usage }), "usage-limit");
});

check("report-hold-plan", () => {
  const plan = call<DynamicRecord>("rhp", {
    a: [false, true, true, true, false, "task-1", "c1", false, null, null, "agent-1", "endpoint-reload", null],
  });
  assert.equal(plan.proceed, true);
  assert.equal(plan.emitQueue, true);
  assert.equal(plan.signInWait, false);
  assert.equal(plan.announceUsage, true);
  assert.equal(typeof plan.logJson, "string");
  const skipped = call<DynamicRecord>("rhp", {
    a: [true, true, false, false, false, null, null, true, "thread-1", "turn-1", "agent-1", "active-turn", "codex"],
  });
  assert.equal(skipped.proceed, false);
  assert.equal(skipped.emitQueue, false);
});

check("hold-plan-failure-limit-first-start", () => {
  assert.deepEqual(call("hlp", { a: [null, true] }), {
    blocked: false,
    report: false,
    settleStale: false,
    settleTaskTurns: false,
    recoverIdle: false,
    followPending: false,
    followUsage: true,
  });
  assert.deepEqual(call("hlp", { a: ["active-turn", true] }), {
    blocked: true,
    report: true,
    settleStale: true,
    settleTaskTurns: false,
    recoverIdle: false,
    followPending: false,
    followUsage: false,
  });
  assert.equal(call("flm", { a: [false, true] }), "normal");
  assert.equal(call("flm", { a: [true, true] }), "channel");
  assert.equal(call("flm", { a: [true, false] }), "restore");
  assert.equal(call("fsp", { a: [false, true, false] }), "compaction");
  assert.equal(call("fsp", { a: [true, true, false] }), "throw");
  assert.equal(call("fsp", { a: [false, false, true] }), "recover");
  assert.equal(call("fsp", { a: [false, false, false] }), "throw");
});

check("stalled-start-decisions", () => {
  assert.equal(call("ssw", { a: [1000, 2000] }), 299000);
  assert.deepEqual(
    call("sts", {
      a: [
        [
          ["d1", true, "starting", null, false],
          ["d2", true, "running", "turn-1", false],
          ["d3", false, "starting", null, false],
        ],
      ],
    }),
    { unstarted: ["d1"], forget: ["d2"] },
  );
  assert.deepEqual(call("sts", { a: [[["d1", true, "starting", null, true]]] }), {
    unstarted: [],
    forget: ["d1"],
  });
  assert.equal(call("ssd", { a: [true, 0, false, false, false] }), "stop");
  assert.equal(call("ssd", { a: [false, 0, false, false, false] }), "break");
  assert.equal(call("ssd", { a: [false, 1, false, false, false] }), "settle-unstarted");
  assert.equal(call("ssd", { a: [false, 1, true, false, false] }), "settle-ended");
  assert.equal(call("ssd", { a: [false, 1, false, false, true] }), "wait");
});

check("start-message-and-handoff", () => {
  const item = {
    id: "delivery-1",
    text: "hello",
    createdAt: "2026-01-01T00:00:00.000Z",
    sender: {
      kind: "routine",
      routineId: "routine-1",
      runId: "run-1",
      routineName: "Daily",
      scheduledFor: "2026-01-01T00:00:00.000Z",
    },
  };
  const message = call<DynamicRecord>("stm", { a: [item, null, false, false] });
  assert.equal(message.id, "delivery-1");
  assert.equal(message.author, "user");
  assert.equal(message.source, "routine");
  assert.equal(message.itemType, "routine");
  assert.equal(message.status, "completed");
  const routine = message.routine;
  assert.ok(isDynamicRecord(routine));
  assert.equal(routine.routineId, "routine-1");
  const welcome = call<DynamicRecord>("stm", {
    a: [{ id: "d2", sender: { kind: "user" } }, null, true, false],
  });
  assert.equal(welcome.itemType, "agent_welcome");
  const merged = call<DynamicRecord[]>("mgh", {
    a: [[{ type: "text", text: "current" }], "handoff", "\n---\n", ["image.png"]],
  });
  assert.equal(merged.length, 2);
  assert.equal(merged[0]?.text, "handoff\n---\ncurrent");
  assert.deepEqual(merged[1], { type: "localImage", path: "image.png" });
});

check("start-failure-and-reason", () => {
  const base = [
    true,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    false,
    1,
    false,
  ];
  const failed = call<DynamicRecord>("sfp", { a: base });
  assert.equal(failed.action, "failure");
  assert.equal(failed.tail, "failure");
  assert.equal(failed.stoppedKey, null);
  const waited = call<DynamicRecord>("sfp", {
    a: [true, false, false, false, true, false, false, true, ...base.slice(8)],
  });
  assert.equal(waited.action, "wait-turn");
  assert.equal(waited.holdProviderTurn, true);
  const failedOver = call<DynamicRecord>("sfp", {
    a: [
      true,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      true,
      true,
      false,
      false,
      false,
      false,
      1,
      false,
    ],
  });
  assert.equal(failedOver.action, "model-failover");
  assert.equal(
    failedOver.modelMessage,
    "A session does not offer the agent's model. The agent moves to its backup model.",
  );
  const timeout = call<DynamicRecord>("sfp", { a: [true, ...base.slice(1, 17), true] });
  assert.equal(timeout.action, "turn-start-timeout");
  const stopped = call<DynamicRecord>("sfp", { a: [true, true, ...base.slice(2)] });
  assert.equal(stopped.stoppedKey, "error.provider.stoppedBeforeStart");
  assert.equal(call("str", { a: [true, false, false, false] }), "raw");
  assert.equal(call("str", { a: [false, true, true, false] }), "raw");
  assert.equal(call("str", { a: [false, true, false, false] }), "sign-in");
  assert.equal(call("str", { a: [false, false, false, true] }), "sign-in");
  assert.equal(call("str", { a: [false, false, false, false] }), "none");
});

check("service-tier", () => {
  const models = [{ provider: "codex", id: "m1", fastServiceTier: "fast", ultrafastServiceTier: "ultra" }];
  assert.deepEqual(call("srt", { a: [true, true, "m1", "codex", models] }), { serviceTier: "ultra" });
  assert.deepEqual(call("srt", { a: [true, false, "m1", "codex", models] }), { serviceTier: "fast" });
  assert.deepEqual(call("srt", { a: [false, false, "m1", "codex", models] }), { serviceTier: null });
  assert.deepEqual(call("srt", { a: [null, false, "m1", "codex", models] }), { serviceTier: null });
  assert.deepEqual(call("srt", { a: [null, false, "missing", "codex", models] }), {});
});

check("drain-start-messages-and-turn-params", () => {
  const agentItem = {
    id: "delivery-2",
    messageId: "message-2",
    recipientAgentId: "agent-2",
    replyToMessageId: null,
    expectsReply: false,
    sender: { kind: "agent", agentId: "agent-1" },
    text: "teammate",
  };
  const routineItem = {
    id: "delivery-1",
    sender: {
      kind: "routine",
      routineId: "r",
      runId: "run",
      routineName: "Daily",
      scheduledFor: "2026-01-01T00:00:00.000Z",
    },
  };
  const messages = call<DynamicRecord[]>("dsm", {
    a: [
      [{ delivery: routineItem }, { delivery: agentItem, senderTaskId: "task-1" }, { delivery: routineItem }],
      [
        [false, false],
        [false, false],
        [false, false],
      ],
      [{ id: "delivery-1" }],
    ],
  });
  assert.equal(messages.length, 1);
  assert.equal(messages[0]?.id, "delivery-2");
  const exchange = messages[0]?.exchange;
  assert.ok(isDynamicRecord(exchange));
  assert.equal(exchange.messageId, "message-2");
  assert.equal(exchange.senderAgentId, "agent-1");
  assert.equal(exchange.expectsReply, false);
  assert.equal(exchange.senderTaskId, "task-1");
  const params = call<DynamicRecord>("dtp", {
    a: [
      "thread-1",
      "model-1",
      null,
      { setting: "value" },
      "message-1",
      "turn-client-1",
      true,
      true,
      { taskThreadId: "task-1" },
      [{ type: "text", text: "hello" }],
      { openBotStopNote: "stop" },
      "/workspace",
      ["/workspace"],
      "never",
      { type: "danger-full-access" },
      { serviceTier: "fast" },
    ],
  });
  assert.equal(params.threadId, "thread-1");
  assert.equal(params.model, "model-1");
  assert.equal(params.clientTurnId, "turn-client-1");
  assert.equal(params.answerOptional, true);
  assert.equal(params.taskThreadId, "task-1");
  assert.equal(params.openBotStopNote, "stop");
  assert.equal(params.approvalsReviewer, "user");
  assert.equal(params.sandboxPolicy !== undefined, true);
  assert.equal(params.serviceTier, "fast");
  assert.equal("effort" in params, false);
});

check("routine-state-wrappers", () => {
  const instance = call<number>("rtc");
  assert.equal(typeof instance, "number");
  assert.equal(
    call("rts", {
      a: [
        instance,
        "routineScheduler.dueAction",
        {
          c: { active: false, trigger: { id: "t", schedule: {}, nextRunAt: "x" } },
          d: { triggerId: "t", nextRunAt: "x" },
        },
      ],
    }),
    "stale",
  );
  const invalid = call<DynamicRecord>("rtp", { a: [instance, "routineScheduler.trid", { a: {} }] });
  assert.equal(invalid.ok, false);
  assert.equal(invalid.e, "routineId is required.");
  assert.equal(invalid.p, false);
  const valid = call<DynamicRecord>("rtp", {
    a: [instance, "routineScheduler.trid", { a: { routineId: "routine-1" } }],
  });
  assert.deepEqual(valid, { ok: true, v: { r: "routine-1" } });
  assert.equal(call("rtd", { a: [instance] }), null);
});

check("memory-redaction-and-review", () => {
  const step = call<DynamicRecord>("mrs", {
    a: [{ at: 1, kind: "click", host: "example.com", path: "/a", title: "Title" }, "/redacted", "Redacted", null],
  });
  assert.equal(step.path, "/redacted");
  assert.equal(step.title, "Redacted");
  assert.equal("name" in step, false);
  const message = call<DynamicRecord>("mrm", {
    a: [
      {
        id: "m1",
        author: "assistant",
        text: "secret body",
        trace: { steps: [{ text: "secret", command: "cmd" }] },
      },
      "redacted body",
      [["redacted text", "redacted cmd", null]],
    ],
  });
  assert.equal(message.text, "redacted body");
  const trace = message.trace;
  assert.ok(isDynamicRecord(trace));
  const steps = trace.steps;
  assert.ok(Array.isArray(steps));
  const first = steps[0];
  assert.ok(isDynamicRecord(first));
  assert.equal(first.text, "redacted text");
  assert.equal("command" in first, true);
  const learned = call<DynamicRecord>("mlc", {
    a: [{ description: "a", instructions: "b" }, "a", "b"],
  });
  assert.equal(learned.problem, "");
  const changed = call<DynamicRecord>("mlc", {
    a: [{ description: "a", instructions: "b" }, "x", "b"],
  });
  assert.notEqual(changed.problem, "");
  assert.equal(call("mlp", { a: [true, false, false, false] }), true);
  assert.equal(call("mlp", { a: [true, true, true, false] }), false);
  assert.equal(call("mlp", { a: [false, false, true, false] }), true);
  assert.equal(call("mlp", { a: [false, false, true, true] }), false);
  const skillMessage = call<DynamicRecord>("msm", {
    a: ["turn-1", "2026-01-01T00:00:00.000Z", { action: "created", skillId: "skill-1", revision: 1 }, "Skill name"],
  });
  assert.equal(skillMessage.id, "turn-1:skill-created");
  assert.equal(skillMessage.itemType, "skill-event:created:skill-1:1");
  assert.equal(skillMessage.text, "Skill name");
});

check("live-voice-state-flow", () => {
  const created = direct<DynamicRecord>("liveVoiceState.create");
  const instance = created.instance;
  assert.equal(typeof instance, "number");
  const sessionId = "session-1";
  direct("liveVoiceState.sessionCreate", { instance, sessionId });
  const delta = call<DynamicRecord>("vnf", {
    a: [
      instance,
      sessionId,
      true,
      false,
      "thread-1",
      {
        method: "thread/realtime/transcript/delta",
        threadId: "thread-1",
        params: { threadId: "thread-1", role: "user", delta: "hello" },
      },
    ],
  });
  assert.equal(delta.kind, "transcript");
  assert.equal(delta.emit, true);
  assert.equal(delta.text, "hello");
  const line = delta.userLine;
  assert.ok(isDynamicRecord(line));
  assert.equal(line.action, "append");
  assert.equal(line.startNew, true);
  const snapshot = direct<DynamicRecord>("liveVoiceState.sessionSnapshot", { instance, sessionId });
  assert.equal(snapshot.userSpoke, true);
  assert.equal(snapshot.userLines, 1);
  const done = call<DynamicRecord>("vnf", {
    a: [
      instance,
      sessionId,
      true,
      true,
      "thread-1",
      {
        method: "thread/realtime/transcript/done",
        threadId: "thread-1",
        params: { threadId: "thread-1", role: "user", text: "hello" },
      },
    ],
  });
  assert.equal(done.kind, "transcript");
  const finish = done.userLine;
  assert.ok(isDynamicRecord(finish));
  assert.equal(finish.action, "finish");
  assert.equal(finish.complete, true);
  const send = call<DynamicRecord>("vsp", { a: [instance, sessionId, false, null, "next request"] });
  assert.equal(send.taken, false);
  assert.equal(send.sent, "next request");
  assert.equal(send.shown, "hello");
  assert.equal(send.repeated, false);
  assert.equal(send.userLines, 1);
  assert.deepEqual(send.words, ["next request"]);
  assert.equal(
    call("vss", {
      a: [instance, sessionId, "delivery-1", ["next request"], 1, 1000],
    }),
    null,
  );
  assert.equal(
    direct<string | null>("liveVoiceState.repeatedAskCheck", { instance, sessionId, text: "next request" }),
    "delivery-1",
  );
  assert.equal(call("vsf", { a: [instance, sessionId, false, [], []] }), null);
  const narration = call<DynamicRecord>("vnr", {
    a: [
      instance,
      sessionId,
      "delivery-1",
      {
        id: "m:assistant:0",
        turnId: "turn-1",
        author: "assistant",
        itemType: "commentary",
        status: "completed",
        text: "Hello world",
      },
      "turn-1",
      "codex",
      null,
      0,
      [],
    ],
  });
  assert.equal(narration.eligible, true);
  assert.equal(narration.show, true);
  assert.equal(narration.key, "Hello world");
  const repeated = call<DynamicRecord>("vnr", {
    a: [
      instance,
      sessionId,
      "delivery-1",
      {
        id: "m:assistant:0",
        turnId: "turn-1",
        author: "assistant",
        itemType: "commentary",
        status: "completed",
        text: "Hello world",
      },
      "turn-1",
      "codex",
      null,
      0,
      [],
    ],
  });
  assert.equal(repeated.eligible, false);
  direct("liveVoiceState.drop", { instance });
});

check("hosted-site-state-flow", () => {
  const instance = call<number>("hcr");
  assert.equal(typeof instance, "number");
  const failure = call<DynamicRecord>("htf", { a: ["No site"] });
  assert.equal(failure.success, false);
  const items = failure.contentItems;
  assert.ok(Array.isArray(items));
  const first = items[0];
  assert.ok(isDynamicRecord(first));
  assert.equal(first.text, JSON.stringify({ error: "No site" }));
  const prepared = call<DynamicRecord>("hap", {
    a: [
      "request-1",
      "agent-1",
      "thread-1",
      "turn-1",
      "operation-1",
      { threadId: "thread-1", turnId: "turn-1" },
      {
        action: "publish",
        reason: "Hosted site change",
        permissions: { network: ["example.com"] },
        eventDetails: { siteId: null, title: "Site", hostname: null, url: null },
      },
    ],
  });
  const approval = prepared.approval;
  assert.ok(isDynamicRecord(approval));
  assert.equal(approval.agentId, "agent-1");
  assert.equal(approval.kind, "permissions");
  assert.equal(approval.threadId, "thread-1");
  const mutation = prepared.mutation;
  assert.ok(isDynamicRecord(mutation));
  assert.equal(mutation.action, "publish");
  assert.equal(mutation.operationId, "operation-1");
  const event = call<DynamicRecord>("htr", {
    a: [
      instance,
      mutation,
      "succeeded",
      { siteId: null, title: "Site", hostname: null, url: null },
      "thread-1",
      "2026-01-01T00:00:00.000Z",
      false,
    ],
  });
  assert.equal(event.markerCommandId, "hosted-site:operation-1:succeeded");
  const entries = call<DynamicRecord[]>("hfe", { a: [instance] });
  assert.equal(entries.length, 1);
  const key = entries[0]?.[0];
  assert.equal(key, event.markerCommandId);
  const context = call<DynamicRecord>("htc", { a: [event] });
  assert.equal(context.agentId, "agent-1");
  assert.equal(context.operationId, "operation-1");
  assert.equal(call("hff", { a: [instance, key, true, true] }), true);
  assert.equal(call("hhp", { a: [instance] }), false);
  const event2 = call<DynamicRecord>("htr", {
    a: [
      instance,
      mutation,
      "failed",
      { siteId: null, title: "Site", hostname: null, url: null },
      "thread-1",
      "2026-01-01T00:00:00.000Z",
      false,
    ],
  });
  const kept = call<DynamicRecord>("hfa", { a: [instance, "agent-1"] });
  assert.equal(kept.empty, true);
  assert.ok(Array.isArray(kept.keep));
  assert.equal(event2.status, "failed");
  call("hrp", { a: [instance, [event2]] });
  assert.equal(call("hhp", { a: [instance] }), true);
  const reconciled = call<DynamicRecord[]>("hrc", {
    a: [
      instance,
      [
        {
          agentId: "agent-2",
          operationId: "operation-2",
          action: "delete",
          threadId: "thread-2",
          turnId: "turn-2",
          details: { siteId: "site-1", title: "Site", hostname: null, url: null },
        },
      ],
    ],
  });
  assert.equal(reconciled.length, 1);
  assert.equal(reconciled[0]?.agentId, "agent-2");
  assert.equal(call("hcl", { a: [instance] }), null);
  assert.equal(call("hhp", { a: [instance] }), false);
  assert.equal(call("hdp", { a: [instance] }), null);
});

check("compaction-error-text", () => {
  assert.deepEqual(call("cme", { a: ["error.backend.contextCompactionIneffective", 40] }), [
    "error.backend.contextCompactionIneffective",
    "40",
  ]);
  assert.deepEqual(call("cme", { a: ["error.backend.contextCompactionFailed", null] }), [
    "error.backend.contextCompactionFailed",
    null,
  ]);
  assert.equal(call("cme", { a: ["custom.text", 1] }), null);
});

const passed = results.filter((result) => result.pass).length;
writeFileSync(join(out, "report.json"), JSON.stringify({ passed, total: results.length, results }, null, 2));
if (passed !== results.length) {
  process.exitCode = 1;
}
