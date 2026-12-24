import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { readUsageReportFromRows } from "../src/backend/database/usage-report";

const usage = {
  uncachedInput: 10,
  cachedInput: 5,
  cacheCreation: 0,
  output: 3,
  processedTokens: 18,
  estimatedCostUsd: 0.5,
  sessions: 1,
  userMessages: 0,
  assistantMessages: 0,
  turns: 0,
  missingUsageTurns: 0,
  unpricedRecords: 0,
  incompleteRecords: 0,
};

const cases = [
  {
    name: "usage-aggregate-basic",
    run: () =>
      readUsageReportFromRows(
        {
          collectionStartedAt: "2026-01-01T00:00:00.000Z",
          records: [
            {
              occurred_at: "2026-01-01T01:00:00.000Z",
              provider: "claude",
              model: "sonnet",
              agent_id: "a1",
              turn_key: "t1",
              session_key: "s1",
              tokens_json: '{"uncachedInput":10,"cachedInput":5,"cacheCreation":0,"output":3}',
              estimated_cost_usd: 0.5,
            },
          ],
          activity: [],
          skills: [],
        },
        { startDate: "2026-01-01", endDate: "2026-01-01", timeZone: "UTC" },
      ),
    expected: {
      startDate: "2026-01-01",
      endDate: "2026-01-01",
      timeZone: "UTC",
      collectionStartedAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
      totals: usage,
      daily: [{ ...usage, date: "2026-01-01" }],
      models: [{ ...usage, provider: "claude", model: "sonnet", share: 1 }],
      agents: [{ ...usage, agentId: "a1", share: 1 }],
      providerDaily: [
        { date: "2026-01-01", provider: "claude", processedTokens: 18, cachedInput: 5, estimatedCostUsd: 0.5 },
      ],
      skills: [],
    },
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "usage-report-aggregate-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(
  failed,
  0,
  `${failed} usage-report-aggregate-native-e2e case(s) differ. See ${join(directory, "report.json")}`,
);
