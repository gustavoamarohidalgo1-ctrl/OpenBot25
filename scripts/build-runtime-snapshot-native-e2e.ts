import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { buildRuntimeSnapshotNative } = nativeInlineAdapter("agent/runtime-snapshot", "openbot_native_runtime_snapshot_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "build-runtime-snapshot-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  buildRuntimeSnapshotNative({
    rows: [
      {
        agent: {
          id: "a1",
          name: "One",
          notifications: true,
          preview: "hello world this is long",
          updatedAt: "2026-01-01T00:00:00.000Z",
          avatarSeed: "a1",
          avatarHue: null,
          avatarUrl: null,
        },
        threadId: "t1",
        liveAvailable: true,
        liveActiveTurnId: "turn-1",
        persistedActiveTurnId: null,
        liveLatest: { id: "m1", text: "latest reply text", createdAt: "2026-01-01T01:00:00.000Z" },
        persistedLatest: null,
        planStep: { id: "step-1", title: "Working" },
      },
    ],
    work: [{ agentId: "a1" }],
    attention: { pendingPrompts: [] },
    failedTurns: [],
    usageLimits: [],
    usageLimitedModels: [],
    failedModels: [],
    subagentTurns: [],
    backgroundWork: [],
    hasContextStates: false,
    contextStates: null,
    hasThreadContextStates: false,
    threadContextStates: null,
    textLimit: 10,
  }),
);
const agents = isDynamicRecord(native) && Array.isArray(native.agents) ? native.agents : undefined;
const firstAgent = isDynamicRecord(agents?.[0]) ? agents[0] : undefined;
const activeTurns = isDynamicRecord(native) && Array.isArray(native.activeTurns) ? native.activeTurns : undefined;
const latestMessages =
  isDynamicRecord(native) && Array.isArray(native.latestMessages) ? native.latestMessages : undefined;
const firstLatest = isDynamicRecord(latestMessages?.[0]) ? latestMessages[0] : undefined;
const planSteps = isDynamicRecord(native) && Array.isArray(native.planSteps) ? native.planSteps : undefined;
results.push({
  name: "build-runtime-snapshot",
  pass:
    firstAgent?.preview === "hello worl" &&
    activeTurns?.length === 1 &&
    isDynamicRecord(activeTurns[0]) &&
    activeTurns[0].turnId === "turn-1" &&
    firstLatest?.text === "latest rep" &&
    planSteps?.length === 1 &&
    isDynamicRecord(planSteps[0]) &&
    planSteps[0].title === "Working" &&
    isDynamicRecord(native) &&
    !("contextStates" in native),
  nativeUsed: native !== undefined,
});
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
  throw new Error(`${report.failed} build runtime snapshot case(s) differ. See ${join(outDir, "report.json")}`);
}
