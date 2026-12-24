import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage, ConversationSubagent } from "@openbot/contracts/ipc";
import {
  backgroundRecoveryNative,
  recoveryReportsNative,
  requeueRecoveryNative,
} from "../src/backend/agent/turn-lifecycle-native";
import type { DeliveryContext, UsageLimitContinuation } from "../src/backend/mailbox-store";

const createdAt = "2026-12-01T00:00:00.000Z";
const passed: string[] = [];

function context(id: string, turnId: string | null): DeliveryContext {
  return {
    delivery: {
      id,
      messageId: `message-${id}`,
      recipientAgentId: "recipient",
      sender: { kind: "user" },
      text: "Continue",
      attachments: [],
      replyToMessageId: null,
      status: "completed",
      position: null,
      turnId,
      error: null,
      createdAt,
    },
    managedAttachments: [],
  };
}

function message(id: string, fields: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id,
    author: "assistant",
    turnId: "now",
    text: " ",
    itemType: "agentMessage",
    status: "failed",
    createdAt,
    ...fields,
  };
}

const completed: ConversationSubagent = {
  id: "first",
  title: "Review",
  status: "completed",
  agentType: null,
  prompt: null,
  startedAt: createdAt,
  endedAt: createdAt,
  steps: [
    { id: "1", kind: "text", text: "old" },
    { id: "2", kind: "text", text: "ready" },
    { id: "3", kind: "tool", text: "tool" },
  ],
  error: "ignore",
};
const clipped = "cut\ud83d";
const reports = recoveryReportsNative(
  [
    {
      id: "a:subagents",
      subagents: [
        completed,
        { ...completed, id: "second", title: "Plan", status: "failed", error: "timeout" },
        { ...completed, id: "third", title: "Wait", status: "stopped", error: null, steps: [] },
      ],
    },
    { id: "a:subagents", subagents: [{ ...completed, title: "Duplicate" }] },
  ],
  {
    reports: new Map([
      ["first", "a"],
      ["missing", "absent"],
      ["second", "a"],
      ["third", "a"],
    ]),
    continues: ["b", "a", "b", "c"],
    taskReports: new Map([
      ["a", ["from task"]],
      ["b", [clipped]],
      ["unused", ["skip"]],
    ]),
  },
);
assert.deepEqual(reports, [
  {
    origin: "a",
    lines: [
      'Background subagent "Review" completed: ready',
      'Background subagent "Plan" failed: timeout',
      'Background subagent "Wait" stopped.',
      "from task",
    ],
  },
  { origin: "b", lines: [clipped] },
  { origin: "c", lines: [] },
]);
passed.push("ordered subagent and task reports");

const first = context("one", "start");
first.resumeAfterUsageLimit = { turnId: "old", previousTurnIds: ["old", "start"], workSteps: "old work" };
const second = context("two", null);
const channel = { ...context("channel", "start"), channelId: "channel" };
const routine = context("routine", null);
routine.delivery.sender = {
  kind: "routine",
  routineId: "routine",
  runId: "run",
  routineName: "Routine",
  scheduledFor: createdAt,
};
const excluded = { origin: "skip", turns: ["skip"], lines: ["skip"], requests: [channel, routine] };
assert.equal(backgroundRecoveryNative("now", [excluded]), null);
passed.push("channel and routine exclusion");

const background = backgroundRecoveryNative("now", [
  excluded,
  { origin: "a", turns: ["a", "start"], lines: ["", "redacted"], requests: [first] },
  { origin: "b", turns: ["b", "a"], lines: ["next", ""], requests: [second, context("one", "unrelated")] },
]);
assert.ok(background);
assert.deepEqual(background.deliveries, [first, second]);
assert.deepEqual(
  [...background.continuations],
  [
    ["one", { turnId: "a", previousTurnIds: ["start", "a", "now", "b"], workSteps: "redacted\n\nnext" }],
    ["two", { turnId: "b", previousTurnIds: ["b", "a", "now"], workSteps: "next" }],
  ],
);
passed.push("first delivery and distinct turns in encounter order");

const messages = [
  message("blank"),
  message("answer", { text: "done" }),
  message("file", {
    attachments: [
      { id: "file", name: "f", size: 1, kind: "file", mimeType: "text/plain", previewKind: "none", previewUrl: null },
    ],
  }),
  message("comment", { itemType: "commentary", text: "\t\n" }),
  message("other", { turnId: "elsewhere" }),
  message("user", { author: "user" }),
  message("report", { text: "failed", turnId: "earlier" }),
  message("final", { itemType: "final_answer" }),
];
const failureReports = new Set(["report"]);
assert.deepEqual(requeueRecoveryNative("now", messages, [first], undefined, failureReports), {
  remove: [6, 3, 0],
  entries: [{ deliveryId: "one", continuation: undefined, finished: false }],
});
passed.push("interrupted turn cleanup in descending order");

const resume: UsageLimitContinuation = {
  turnId: "now",
  previousTurnIds: ["start", "now"],
  workSteps: "recent",
  recapSent: true,
};
assert.deepEqual(requeueRecoveryNative("now", messages, [first, second], resume, failureReports), {
  remove: [],
  entries: [
    {
      deliveryId: "one",
      continuation: { ...resume, previousTurnIds: ["old", "start", "now"], workSteps: "old work\n\nrecent" },
      finished: false,
    },
    { deliveryId: "two", continuation: resume, finished: false },
  ],
});
passed.push("usage limit resume preserves messages and recap marker");

const plan = requeueRecoveryNative(
  "now",
  messages,
  background.deliveries,
  undefined,
  failureReports,
  background.continuations,
  "acted",
);
assert.deepEqual(plan, {
  remove: [6, 3, 0],
  entries: [
    {
      deliveryId: "one",
      continuation: {
        turnId: "a",
        previousTurnIds: ["old", "start", "a", "now", "b"],
        workSteps: "redacted\n\nnext\n\nacted",
      },
      finished: true,
    },
    {
      deliveryId: "two",
      continuation: { turnId: "b", previousTurnIds: ["b", "a", "now"], workSteps: "next\n\nacted" },
      finished: true,
    },
  ],
});
passed.push("completed background work and new steps");

const finished = new Map([["one", { turnId: "task", previousTurnIds: ["task"], workSteps: "" }]]);
assert.deepEqual(requeueRecoveryNative("now", [], [first], resume, undefined, finished, "step")?.entries, [
  {
    deliveryId: "one",
    continuation: { turnId: "task", previousTurnIds: ["old", "start", "task"], workSteps: "\n\nstep" },
    finished: true,
  },
]);
passed.push("completed work takes priority over a new resume");

const suffix = "x".repeat(5999);
const limited = backgroundRecoveryNative("now", [
  { origin: "a", turns: ["a"], lines: [`🙂${suffix}`], requests: [first] },
]);
assert.ok(limited);
assert.equal(limited.continuations.get("one")?.workSteps, `\ude42${suffix}`);
const roundTrip = requeueRecoveryNative("now", [], [first], undefined, undefined, limited.continuations);
assert.equal(roundTrip?.entries[0]?.continuation?.workSteps, `\ude42${suffix}`);
assert.equal(
  requeueRecoveryNative("now", [], [first], { ...resume, workSteps: suffix })?.entries[0]?.continuation?.workSteps,
  `\n${suffix}`,
);
passed.push("6000 UTF-16 code units across recovery and requeue");

const folder = join(import.meta.dirname, "..", ".openbot-build", "turn-recovery-e2e");
mkdirSync(folder, { recursive: true });
writeFileSync(join(folder, "report.json"), JSON.stringify({ passed: passed.length, cases: passed }, null, 2));
