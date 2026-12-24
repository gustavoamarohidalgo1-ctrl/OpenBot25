import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const channelGraphOps = nativeAdapter("channel-graph").api;
const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;
const { spawnTargetNative } = nativeInlineAdapter(
  "agent/routine-check-script",
  "openbot_native_routine_check_script_v1",
).required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtyeight-native-e2e");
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
  "task-waits",
  channelGraphOps.taskWaitsNative({
    channelId: "ch1",
    channelName: "Chan",
    parallelLimit: 2,
    tasks: [
      { dependencies: [], id: "t1", ownerAgentId: "a1", resources: [], rootTaskId: "t1", state: "queued" },
      { dependencies: ["t1"], id: "t2", ownerAgentId: "a2", resources: [], rootTaskId: "t2", state: "queued" },
    ],
    assignments: [{ agentId: "a1", taskId: "tx" }],
    settledTasks: [
      { id: "t1", settled: false },
      { id: "t2", settled: false },
    ],
    settledStored: [],
    rootStates: [{ state: "queued" }, { state: "queued" }],
    usageLimited: [
      { agentId: "a1", limited: false },
      { agentId: "a2", limited: false },
    ],
    agentWork: [
      { agentId: "a1", distinctCount: 0, firstChannelId: null, firstChannelName: null, limit: 3 },
      { agentId: "a2", distinctCount: 0, firstChannelId: null, firstChannelName: null, limit: 3 },
    ],
    reservesFlags: [true, true],
    resourceWaits: [null, null],
  }),
  [{ taskId: "t1", agentId: "a1", reason: "agent-busy", channelId: "ch1", channelName: "Chan" }],
);

push(
  results,
  "transform-error-empty",
  acpAgentCheckOps.transformErrorNotificationNative({
    messageIn: "nothing came back",
    causeCodeIn: null,
    codePresent: true,
    emptyTest: true,
    heldPresent: true,
    receivedOutput: false,
    noAnswerText: "No answer",
    staleTest: false,
    staleText: "Stale",
    turnFailurePresent: false,
    failureCause: null,
    turnFailureText: "",
    detailText: "",
    cleaned: { threadId: "th1" },
  }),
  { threadId: "th1", message: "No answer", causeCode: "empty_answer" },
);
push(
  results,
  "transform-error-wrap",
  acpAgentCheckOps.transformErrorNotificationNative({
    messageIn: "boom",
    causeCodeIn: null,
    codePresent: true,
    emptyTest: false,
    heldPresent: false,
    receivedOutput: false,
    noAnswerText: "No answer",
    staleTest: false,
    staleText: "Stale",
    turnFailurePresent: false,
    failureCause: null,
    turnFailureText: "",
    detailText: "detail here",
    cleaned: {},
  }),
  { message: "RequestError: boom: detail here" },
);
push(
  results,
  "spawn-target-plain",
  spawnTargetNative({
    enforced: false,
    canConfine: false,
    confinedPresent: false,
    confinedTarget: null,
    plainTarget: { args: [], command: "run.sh", windowsVerbatimArguments: false },
  }),
  { args: [], command: "run.sh", windowsVerbatimArguments: false },
);
push(
  results,
  "spawn-target-null",
  spawnTargetNative({
    enforced: true,
    canConfine: false,
    confinedPresent: false,
    confinedTarget: null,
    plainTarget: { args: [], command: "run.sh", windowsVerbatimArguments: false },
  }),
  null,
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
  throw new Error(`${report.failed} misc sweep thirtyeight case(s) differ. See ${join(outDir, "report.json")}`);
}
