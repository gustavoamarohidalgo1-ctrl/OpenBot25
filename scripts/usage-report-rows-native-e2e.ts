import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const { readUsageReportRowsNative } = nativeAdapter("database/usage-report-helpers").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "usage-report-rows-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function recordAt(list: unknown, index: number): DynamicRecord | undefined {
  return Array.isArray(list) && isDynamicRecord(list[index]) ? list[index] : undefined;
}
const results: CaseResult[] = [];
const native = parseNative(
  readUsageReportRowsNative({
    input: { startDate: "2026-01-01", endDate: "2026-01-02", timeZone: "UTC" },
    collectionStartedAt: "2025-12-01T00:00:00.000Z",
    records: [
      {
        occurred_at: "2026-01-01T10:00:00.000Z",
        recorded_at: "2026-01-01T10:05:00.000Z",
        provider: "codex",
        model: "gpt-x",
        agent_id: "a1",
        session_id: "s1",
        turn_id: "t1",
      },
      {
        occurred_at: "2026-01-02T11:00:00.000Z",
        recorded_at: "2026-01-02T11:05:00.000Z",
        provider: "codex",
        model: "gpt-x",
        agent_id: "a1",
        session_id: "s1",
        turn_id: "t2",
      },
    ],
    activity: [
      {
        occurred_at: "2026-01-01T10:00:00.000Z",
        recorded_at: "2026-01-01T10:05:00.000Z",
        provider: "codex",
        model: "gpt-x",
        agent_id: "a1",
        session_id: "s1",
        turn_id: "t1",
        kind: "turn",
      },
      {
        occurred_at: "2026-01-02T12:00:00.000Z",
        recorded_at: "2026-01-02T12:00:00.000Z",
        provider: "codex",
        model: "gpt-x",
        agent_id: "a1",
        session_id: "s2",
        turn_id: "t3",
        kind: "user",
      },
    ],
    skills: [{ occurred_at: "2026-01-01T09:00:00.000Z", skill: "alpha", agent_id: "a1" }],
    recordsDates: ["2026-01-01", "2026-01-02"],
    activityDates: ["2026-01-01", "2026-01-02"],
    skillsDates: ["2026-01-01"],
    recordsTokens: [
      { uncachedInput: 100, cachedInput: 10, cacheCreation: null, output: 20 },
      { uncachedInput: 50, cachedInput: null, cacheCreation: 5, output: 10 },
    ],
    recordsCosts: [0.5, null],
    skillLoadTokens: [30],
    skillCosts: [0.25],
  }),
);
const totals = isDynamicRecord(native) && isDynamicRecord(native.totals) ? native.totals : undefined;
const dailyFirst = recordAt(native && isDynamicRecord(native) ? native.daily : undefined, 0);
const modelsFirst = recordAt(native && isDynamicRecord(native) ? native.models : undefined, 0);
const cellsFirst = recordAt(native && isDynamicRecord(native) ? native.providerDaily : undefined, 0);
const skillsFirst = recordAt(native && isDynamicRecord(native) ? native.skills : undefined, 0);
results.push({
  name: "usage-report-rows",
  pass:
    totals?.processedTokens === 195 &&
    totals?.uncachedInput === 150 &&
    totals?.cachedInput === 10 &&
    totals?.output === 30 &&
    totals?.sessions === 1 &&
    totals?.turns === 1 &&
    totals?.missingUsageTurns === 0 &&
    totals?.userMessages === 1 &&
    totals?.unpricedRecords === 1 &&
    totals?.incompleteRecords === 2 &&
    totals?.estimatedCostUsd === 0.5 &&
    dailyFirst?.date === "2026-01-01" &&
    dailyFirst?.processedTokens === 130 &&
    modelsFirst?.model === "gpt-x" &&
    modelsFirst?.share === 1 &&
    cellsFirst?.processedTokens === 130 &&
    cellsFirst?.cachedInput === 10 &&
    skillsFirst?.skill === "alpha" &&
    skillsFirst?.tokens === 30 &&
    skillsFirst?.estimatedCostUsd === 0.25 &&
    skillsFirst?.share === 1,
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
  throw new Error(`${report.failed} usage report rows case(s) differ. See ${join(outDir, "report.json")}`);
}
