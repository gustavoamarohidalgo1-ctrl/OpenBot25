import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "mailbox-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const tables: DynamicRecord = {
  routineTable: "projection_agent_routines",
  triggerTable: "projection_agent_routine_triggers",
  webhookTable: "projection_agent_routine_webhooks",
  ownerColumn: "agent_id",
  eventPrefix: "routine",
  commandPrefix: "routine",
  routineAggregate: "routine",
  runAggregate: "routine-run",
  handleColumn: "handle_id",
  runInColumn: true,
  checkScriptColumn: true,
  limit: 500,
  limitMessage: "Routine limit reached.",
  ownerKind: "agent",
};

const routineColumns = call<string>({ op: "mailboxLogic.routineSql", tables, key: "routineColumns" });
assert.ok(routineColumns.includes("run_in, check_script"));
assert.ok(routineColumns.includes("AS paused_by_run"));
const runColumns = call<string>({ op: "mailboxLogic.routineSql", tables, key: "runColumns" });
assert.ok(runColumns.includes("handle_id"));
assert.ok(runColumns.includes("missed_until"));
const hasSchedule = call<string>({ op: "mailboxLogic.routineSql", tables, key: "hasSchedule" });
assert.equal(
  hasSchedule,
  "EXISTS (SELECT 1 FROM projection_agent_routine_triggers WHERE routine_id = projection_agent_routines.routine_id)",
);
const hasTrigger = call<string>({ op: "mailboxLogic.routineSql", tables, key: "hasTrigger" });
assert.ok(hasTrigger.includes("projection_agent_routine_webhooks"));
assert.throws(() => call<string>({ op: "mailboxLogic.routineSql", tables, key: "missing" }));

const created = call<{
  readonly commandId: string;
  readonly name: string;
  readonly instruction: string;
  readonly activeValue: number;
  readonly limitPolicy: string;
  readonly missedPolicy: string;
  readonly createdAt: string;
  readonly runIn: string;
  readonly events: Array<{ readonly aggregateType: string; readonly aggregateId: string; readonly eventType: string }>;
}>({
  op: "mailboxLogic.routineCreatePlan",
  tables,
  ownerId: "owner-1",
  input: {
    name: "  Morning check ",
    instruction: "  Check the logs ",
    active: true,
    timezone: "Europe/Amsterdam",
    schedule: { kind: "daily" },
  },
  schedule: { kind: "daily" },
  routineId: "routine-1",
  nowIso: "2026-12-21T08:00:00.000Z",
});
assert.equal(created.commandId, "routine:create:routine-1");
assert.equal(created.name, "Morning check");
assert.equal(created.instruction, "Check the logs");
assert.equal(created.activeValue, 1);
assert.equal(created.limitPolicy, "wait");
assert.equal(created.missedPolicy, "skip");
assert.equal(created.createdAt, "2026-12-21T08:00:00.000Z");
assert.equal(created.runIn, "chat");
assert.equal(created.events.length, 1);
assert.equal(created.events[0]?.eventType, "routine.created");

const saved = call<{
  readonly commandId: string;
  readonly name: string;
  readonly activeValue: number;
  readonly timezone: string;
  readonly limitPolicy: string;
  readonly missedPolicy: string;
  readonly runIn: string;
  readonly running: boolean;
  readonly unchanged: boolean;
  readonly advanceByRoutine: boolean;
  readonly updateWebhook: boolean;
  readonly filtersJson: string;
  readonly events: Array<{ readonly eventType: string }>;
}>({
  op: "mailboxLogic.routineSavePlan",
  tables,
  ownerId: "owner-1",
  input: {
    name: "  Saved ",
    instruction: " Do it ",
    active: true,
    timezone: "UTC",
    trigger: { kind: "schedule", schedule: { kind: "daily" } },
  },
  current: null,
  schedule: { kind: "daily" },
  id: "routine-2",
  nowIso: "2026-12-21T09:00:00.000Z",
  token: "token-1",
});
assert.equal(saved.commandId, "routine:create:routine-2:token-1");
assert.equal(saved.name, "Saved");
assert.equal(saved.activeValue, 1);
assert.equal(saved.timezone, "UTC");
assert.equal(saved.limitPolicy, "wait");
assert.equal(saved.missedPolicy, "skip");
assert.equal(saved.runIn, "chat");
assert.equal(saved.running, false);
assert.equal(saved.unchanged, false);
assert.equal(saved.advanceByRoutine, false);
assert.equal(saved.updateWebhook, false);
assert.equal(saved.filtersJson, "");
assert.equal(saved.events[0]?.eventType, "routine.created");

const advance = call<{
  readonly commandId: string;
  readonly events: Array<{
    readonly aggregateType: string;
    readonly aggregateId: string;
    readonly eventType: string;
    readonly payload: DynamicRecord;
  }>;
}>({
  op: "mailboxLogic.routineAdvancePlan",
  tables,
  routineId: "routine-1",
  triggerId: "trigger-1",
  nextRunAt: "2027-01-02T03:04:05.000Z",
  lastEventSequence: 7,
});
assert.equal(advance.commandId, "routine-trigger:advance:trigger-1:7:2027-01-02T03:04:05.000Z");
assert.equal(advance.events[0]?.eventType, "routine.trigger-advanced");
assert.equal(advance.events[0]?.payload.nextRunAt, "2027-01-02T03:04:05.000Z");

const scheduledRun = call<{
  readonly commandId: string;
  readonly events: Array<{ readonly payload: DynamicRecord }>;
}>({
  op: "mailboxLogic.routineRunCreatePlan",
  tables,
  routineId: "routine-1",
  triggerId: "trigger-1",
  start: "scheduled",
  scheduledFor: "2026-12-22T08:00:00.000Z",
  runId: "run-1",
});
assert.equal(scheduledRun.commandId, "routine-run:scheduled:trigger-1:2026-12-22T08:00:00.000Z");
assert.equal(scheduledRun.events[0]?.payload.kind, "scheduled");

const manualRun = call<{ readonly commandId: string; readonly events: Array<{ readonly payload: DynamicRecord }> }>({
  op: "mailboxLogic.routineRunCreatePlan",
  tables,
  routineId: "routine-1",
  triggerId: null,
  start: "webhook",
  scheduledFor: "2026-12-22T08:00:00.000Z",
  runId: "run-2",
  token: "run-token",
});
assert.equal(manualRun.commandId, "routine-run:manual:routine-1:run-token");
assert.equal(manualRun.events[0]?.payload.kind, "manual");
assert.equal(manualRun.events[0]?.payload.source, "webhook");

assert.deepEqual(
  call<DynamicRecord>({
    op: "mailboxLogic.routineSkipDecide",
    nowMs: 1000,
    dueMs: 500,
    held: false,
    scheduleKind: "daily",
    policy: "skip",
    firstMs: 500,
    missedCount: 2,
    missedPreviousMs: 400,
    missedLastMs: 900,
    missedNextMs: 1500,
  }),
  { action: "record-missed", firstMs: 500, untilMs: 900, count: 2, nextMs: 1500 },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "mailboxLogic.routineSkipDecide",
    nowMs: 1000,
    dueMs: 2000,
    held: false,
    scheduleKind: "daily",
    policy: "skip",
    nextIso: "2027-01-01T00:00:00.000Z",
  }),
  { action: "advance", at: "2027-01-01T00:00:00.000Z" },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "mailboxLogic.routineSkipDecide",
    nowMs: 1000,
    dueMs: 2000,
    held: false,
    scheduleKind: "once",
    policy: "run-once",
  }),
  { action: "skip" },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "mailboxLogic.routineSkipDecide",
    nowMs: 1000,
    dueMs: 500,
    held: false,
    scheduleKind: "once",
    policy: "run-once",
  }),
  { action: "settle-once" },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "mailboxLogic.routineSkipDecide",
    nowMs: 1000,
    dueMs: 500,
    held: true,
    heldSinceMs: 400,
    heldUntilMs: 600,
    scheduleKind: "daily",
    policy: "skip",
  }),
  { action: "skip-held" },
);
assert.deepEqual(
  call<DynamicRecord>({ op: "mailboxLogic.routineSettleOnce", hasLatestScheduledRun: false, policy: "skip" }),
  { action: "record-once" },
);
assert.deepEqual(
  call<DynamicRecord>({ op: "mailboxLogic.routineSettleOnce", hasLatestScheduledRun: true, policy: "skip" }),
  { action: "complete" },
);

const state: DynamicRecord = {
  messages: [
    { id: "m1", taskId: "task-1", sender: { kind: "agent", agentId: "a1" }, messaging: { linkId: "link-1" } },
    { id: "m2", sender: { kind: "user" } },
  ],
  deliveries: [
    { id: "d1", messageId: "m1", recipientAgentId: "a2", status: "queued" },
    { id: "d2", messageId: "m1", recipientAgentId: "a3", status: "queued" },
    { id: "d3", messageId: "m2", recipientAgentId: "a4", status: "queued" },
  ],
};
assert.deepEqual(call<DynamicRecord>({ op: "mailboxLogic.lanePairs", state }), [
  ["a2", "link-1"],
  ["a3", "link-1"],
]);
assert.deepEqual(call<DynamicRecord>({ op: "mailboxLogic.providerPairs", state }), [
  ["a2", "task-1"],
  ["a3", "task-1"],
  ["a1", "task-1"],
]);

const rawText = "See @[old](attachment:draft-1)";
const editId = "edit-1";
const applied = call<{
  readonly text: string;
  readonly attachments: Array<{ readonly id: string }>;
  readonly newAttachmentPaths: string[];
  readonly finishedEditOutcomes: DynamicRecord;
  readonly senderMemberAction: string;
  readonly senderMember: DynamicRecord | null;
}>({
  op: "mailboxLogic.queuedEditApply",
  message: { id: "m-edit", sender: { kind: "user" }, attachments: [{ id: "att-1", path: "/old" }] },
  delivery: { id: "d-edit", finishedEditOutcomes: {} },
  drafts: [{ id: "draft-1", path: "/draft" }],
  editId,
  text: rawText,
  rawText,
  keepAttachmentIds: ["att-1"],
  attachmentDraftIds: ["draft-1"],
  committed: [{ id: "new-att", name: "new.txt", path: "/new" }],
  sender: null,
});
assert.equal(applied.text, "See @[new.txt](attachment:new-att)");
assert.deepEqual(applied.attachments, [
  { id: "att-1", path: "/old" },
  { id: "new-att", name: "new.txt", path: "/new" },
]);
assert.deepEqual(applied.newAttachmentPaths, ["/new"]);
assert.equal(applied.senderMemberAction, "delete");
assert.equal(applied.senderMember, null);
assert.deepEqual(applied.finishedEditOutcomes[editId], {
  action: "save",
  saveHash: createHash("sha256")
    .update(JSON.stringify([rawText, ["att-1"], ["draft-1"]]))
    .digest("hex"),
});

const built = call<{
  readonly message: DynamicRecord;
  readonly deliveries: DynamicRecord[];
}>({
  op: "mailboxLogic.enqueueBuild",
  input: { sender: { kind: "user" }, text: "Hi" },
  text: "Hi",
  messaging: null,
  messageId: "message-2",
  createdAt: "2026-12-21T10:00:00.000Z",
  attachments: [],
  drafts: [],
  recipients: ["a1"],
  deliveryIds: ["delivery-2"],
  queueOrders: [3],
  voice: null,
});
assert.equal(built.message.id, "message-2");
assert.equal(built.message.text, "Hi");
assert.equal(built.message.replyToMessageId, null);
assert.deepEqual(built.deliveries, [
  {
    id: "delivery-2",
    messageId: "message-2",
    recipientAgentId: "a1",
    queueOrder: 3,
    status: "queued",
    turnId: null,
    error: null,
    createdAt: "2026-12-21T10:00:00.000Z",
  },
]);

const channel = call<{ readonly message: DynamicRecord }>({
  op: "mailboxLogic.channelAttachmentsBuild",
  input: { channelId: "channel-1", messageId: "channel-message-1", text: "Hi @[n](attachment:draft-1)" },
  createdAt: "2026-12-21T11:00:00.000Z",
  attachments: [{ id: "new-att", name: "file.txt", path: "/file" }],
  drafts: [{ id: "draft-1" }],
});
assert.equal(channel.message.channelId, "channel-1");
assert.equal(channel.message.text, "Hi @[file.txt](attachment:new-att)");
assert.deepEqual(channel.message.sender, { kind: "user" });

const report = { ok: true, cases: 18 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
