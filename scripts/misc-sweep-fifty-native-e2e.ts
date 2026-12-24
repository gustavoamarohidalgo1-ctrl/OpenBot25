import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fifty-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "loop-stop-stopped",
  turnLifecycleOps.loopStopMessageNative({
    providerIsCodex: false,
    agentIsCodex: true,
    isRoutineSession: false,
    restartedRecently: false,
    loopFailure: false,
  }),
  "stopped",
);
push(
  results,
  "loop-stop-fresh",
  turnLifecycleOps.loopStopMessageNative({
    providerIsCodex: true,
    agentIsCodex: true,
    isRoutineSession: false,
    restartedRecently: false,
    loopFailure: false,
  }),
  "fresh",
);
push(
  results,
  "no-answer-notice",
  turnLifecycleOps.noAnswerNoticeNative({
    turnId: "t9",
    createdAt: "2026-01-01T00:00:00.000Z",
    itemType: "no_answer",
    text: "No answer text",
  }),
  {
    message: {
      id: "t9:no-answer",
      author: "system",
      source: "system",
      status: "completed",
      createdAt: "2026-01-01T00:00:00.000Z",
      itemType: "no_answer",
      text: "No answer text",
    },
    text: "No answer text",
  },
);
push(
  results,
  "own-task-reports",
  turnLifecycleOps.ownTaskReportsNative([
    {
      senderTaskPresent: true,
      channelPresent: false,
      senderIsAgent: true,
      senderEqRecipient: true,
      heldCount: 0,
      requesterCount: 0,
    },
  ]),
  true,
);
push(
  results,
  "own-task-reports-no",
  turnLifecycleOps.ownTaskReportsNative([
    {
      senderTaskPresent: true,
      channelPresent: false,
      senderIsAgent: true,
      senderEqRecipient: true,
      heldCount: 1,
      requesterCount: 0,
    },
  ]),
  false,
);
push(
  results,
  "failure-flags",
  turnLifecycleOps.failureFlagsNative({
    resetDelayMs: null,
    quiet: true,
    isBalance: true,
    causeCode: "authentication",
    provider: "claude",
    isGeminiLicense: false,
  }),
  { resetDelayMs: null, spent: true, refused: true, notOffered: false, unlicensed: false, usageLimit: false },
);
push(
  results,
  "track-subagents-add",
  turnLifecycleOps.trackSubagentsNative({ hasRunning: true, turnsHasTurn: false, turnsSize: null }),
  {
    value: "add",
    deleteAgent: false,
  },
);
push(
  results,
  "track-subagents-delete-last",
  turnLifecycleOps.trackSubagentsNative({ hasRunning: false, turnsHasTurn: true, turnsSize: 1 }),
  { value: "delete", deleteAgent: true },
);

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
  throw new Error(`${report.failed} misc sweep fifty case(s) differ. See ${join(outDir, "report.json")}`);
}
