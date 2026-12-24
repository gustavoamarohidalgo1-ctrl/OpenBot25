import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { nativeInlineAdapter } from "../src/backend/native-request";

const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventyfive-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return isDeepStrictEqual(a, b);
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
  "may-compact-true",
  agentServiceOps.mayCompactNative({
    agentFound: true,
    compactionMode: "auto",
    openOnOtherClient: false,
    sessionMatches: true,
    isMain: true,
    isTask: false,
    isChannel: false,
    usageBlocked: false,
    hasUnfinished: false,
    heldThreadsPresent: false,
    loadedActiveTurn: false,
    workingActiveTurn: false,
    readActiveTurn: false,
    mainContextBusy: false,
    taskBusy: false,
  }),
  { mayCompact: true },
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
  throw new Error(`${report.failed} misc sweep seventyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
