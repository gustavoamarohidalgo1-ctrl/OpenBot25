import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { turnStateDecision } from "../src/backend/agent/turn-lifecycle-state-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/turn-lifecycle-state", "openbot_native_turn_lifecycle_state_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "turn-lifecycle-state-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly field: string;
  readonly input: DynamicRecord;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "gave-up",
    field: "gaveUpEntries",
    input: {
      entries: [
        ["a", 1],
        ["t1", 2],
      ],
      turnId: "t1",
      attempts: 3,
      limit: 8,
    },
  },
  {
    name: "keep-stop-set",
    field: "keepStopNote",
    input: { turnStopped: false, stop: "quiet", status: "completed", isRoutineSession: false },
  },
  {
    name: "keep-stop-delete",
    field: "keepStopNote",
    input: { turnStopped: true, stop: "quiet", status: "completed", isRoutineSession: false },
  },
  { name: "clear-stop", field: "clearStopNote", input: { hasSent: true, sameNote: true } },
  {
    name: "keep-timing",
    field: "keepTurnTiming",
    input: {
      startedAt: 100,
      pickedAt: 40,
      sentAt: 10,
      firstOutputAt: 160,
      contextTokens: 5,
      contextWindowTokens: 9,
      compacted: true,
      providerStartMs: 2,
    },
  },
  {
    name: "may-continue",
    field: "mayContinue",
    input: { turnStopped: false, hasOpenWait: false, hasAttention: false, laneQueuedCount: 0 },
  },
  {
    name: "plan-continues",
    field: "planContinues",
    input: { deliveriesCount: 1, limitPositive: true, allEligible: true, mayContinue: true, waitsForUser: false },
  },
  {
    name: "answers-user",
    field: "answersUser",
    input: { outcome: "completed", firstSenderAgent: true, awaitsTeammate: false, hasUserRequest: true },
  },
  { name: "user-request-common", field: "userRequestCommon", input: { originDeliveryIds: ["d1", "d1"] } },
  {
    name: "finish-result-gap",
    field: "finishResult",
    input: { resultPresent: true, mayContinue: true, gapText: "gap", userTurn: false, gapIsRoutineOnlyTool: false },
  },
  { name: "stop-note", field: "stopNote", input: { entries: [["th1", { stop: "quiet" }]], threadId: "th1" } },
  { name: "consume-handoff", field: "consumeHandoff", input: { entries: [["th1", "handoff-1"]], threadId: "th1" } },
  { name: "forget-ended", field: "forgetEnded", input: { entries: ["t1", "t2"], turnId: "t1" } },
  {
    name: "deliveries-starting",
    field: "deliveriesStarting",
    input: { entries: [["d0", { at: 1 }]], deliveryIds: ["d1"], start: { at: 2 }, limit: 64 },
  },
  {
    name: "take-timing",
    field: "takeTiming",
    input: {
      entries: [
        ["t1", 42],
        ["t2", 7],
      ],
      turnId: "t1",
    },
  },
  {
    name: "task-runs",
    field: "taskRuns",
    input: { taskOpen: true, taskReporting: false, threadTaskMatches: [false, true] },
  },
  {
    name: "lane-for-task",
    field: "laneFor",
    input: { taskId: "task-1", channelLaneValue: null, inMessagingLane: false, messagingLane: null },
  },
  { name: "started-task", field: "startedTask", input: { hasRunningTurn: true } },
  { name: "earliest-started", field: "earliestStarted", input: { startedAts: [null, 30, 10] } },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = callNative({ op: "turnLifecycleStateAll", field: entry.field, input: entry.input })?.value;
  let wired: unknown;
  try {
    wired = turnStateDecision(entry.field, entry.input);
  } catch {
    wired = undefined;
  }
  const pass = native !== undefined && matches(wired, native);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(
    `${report.failed} turn-lifecycle-state-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
