import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ROUTINE_QUIET_ANSWER_ITEM_TYPE } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "channel-capture-message-native-e2e");
mkdirSync(outDir, { recursive: true });

const assignment = {
  id: "as1",
  channelId: "c1",
  taskId: "task1",
  agentId: "a1",
  taskRevision: 1,
  requestMessageId: "req1",
  deliveryId: "d1",
  turnId: "t1",
  state: "running",
  throughSequence: 0,
  summaryVersion: 1,
  awaitedTaskIds: [],
  pendingRevision: null,
  pendingOutcome: null,
};
const task = {
  id: "task1",
  channelId: "c1",
  requestMessageId: "req1",
  rootTaskId: "task1",
  parentTaskId: null,
  dependencies: [],
  state: "running",
  revision: 1,
};

function makeContext(overrides: DynamicRecord): DynamicRecord {
  const base = {
    message: {
      id: "m1",
      author: "assistant",
      turnId: "t1",
      itemType: "agentMessage",
      text: "hello",
      status: "completed",
      createdAt: "2026-01-01T00:00:00.000Z",
    },
    channelId: "c1",
    snapshotAgentId: "a1",
    snapshotActiveTurnId: null,
    authorName: "Amy",
    candidate: true,
    note: null,
    existingMessage: null,
    existingResultNote: null,
    hasProviderTurn: false,
    ownerAssignment: assignment,
    lateAssignment: null,
    activeAssignment: assignment,
    turnIdFilterSet: false,
    transformedText: "hello",
    isNoUpdateMarker: false,
    provisionalAnswers: true,
    quietTurn: false,
    isTextAnswer: true,
    archived: false,
    routineQuietType: ROUTINE_QUIET_ANSWER_ITEM_TYPE,
    resultNoteSuffix: ":result",
    tasksByAssignment: { as1: task },
    resultsByAssignment: { as1: null },
    resultIsEndByAssignment: { as1: false },
    endRepliesByAssignment: { as1: null },
    shownByAssignment: { as1: false },
    replyTaskByAssignment: { as1: false },
    activeFlagsByAssignment: { as1: true },
  };
  return { ...base, ...overrides };
}

const contexts = [
  { name: "capture-push", overrides: {} },
  { name: "capture-skip-pending", overrides: { note: "pending" } },
  { name: "capture-skip-non-candidate", overrides: { candidate: false } },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "capture-push":
    '{"action":"push","entryId":"m1","messageId":"m1","value":{"id":"m1","channelId":"c1","sequence":0,"author":{"kind":"agent","id":"a1","name":"Amy"},"taskId":"task1","superseded":false,"message":{"id":"m1","author":"assistant","turnId":"t1","itemType":"agentMessage","text":"hello","status":"completed","createdAt":"2026-01-01T00:00:00.000Z"}}}',
  "capture-skip-pending": '{"action":"skip"}',
  "capture-skip-non-candidate": '{"action":"skip"}',
};

const cases = contexts.map(({ name, overrides }) => ({
  name,
  check: () =>
    assert.deepEqual(
      bridgeValue({ op: "channelLogic.captureMessageDecision", ...makeContext(overrides) }),
      JSON.parse(EXPECTED[name] ?? "null"),
    ),
}));

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
