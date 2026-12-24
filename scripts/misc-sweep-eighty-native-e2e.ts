import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const { pendingReturnDecisionNative } = nativeAdapter("channel-service").api;
const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;
const { abandonStartDecisionNative } = nativeInlineAdapter(
  "agent-data/agent-database-supervisor",
  "openbot_native_agent_database_supervisor_v1",
  "OPENBOT_AGENT_DATABASE_SUPERVISOR_DISABLED",
).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eighty-native-e2e");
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
  "pending-return-include",
  pendingReturnDecisionNative({
    returnedFlag: true,
    handledFlag: false,
    pausedNoted: false,
    movedFlag: false,
    requestFound: true,
    requesterFound: true,
  }),
  { action: "include" },
);
push(
  results,
  "deletion-target-proceed",
  agentServiceOps.deletionTargetDecisionNative({
    agentFound: true,
    taskIdPresent: true,
    taskOwned: true,
    agentThreadPresent: true,
    snapshotThreadPresent: true,
    messageFound: true,
  }),
  { code: "proceed" },
);
push(
  results,
  "abandon-start-retry",
  abandonStartDecisionNative({
    generationMatches: true,
    disposed: false,
    nextFailures: 3,
    baseDelayMs: 100,
    maxDelayMs: 1000,
  }),
  { proceed: true, retryAfterMs: 200, messageKind: "unavailable" },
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
  throw new Error(`${report.failed} misc sweep eighty case(s) differ. See ${join(outDir, "report.json")}`);
}
