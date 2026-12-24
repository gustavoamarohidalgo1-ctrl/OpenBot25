import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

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

push(
  results,
  "page-cursor-from-row",
  bridgeValue({
    op: "backendMediumLogic.conversationPageCursor",
    c: { version: 1, messageId: "m1", createdAt: "2026-01-01", ordinal: 4 },
    r: { group_start: "g1", group_first: 1, group_id: "gid1", turn_rank: 2 },
  }),
  {
    version: 2,
    messageId: "m1",
    createdAt: "2026-01-01",
    ordinal: 4,
    groupStart: "g1",
    groupFirst: 1,
    groupId: "gid1",
    turnRank: 2,
  },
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
