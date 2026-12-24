import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
const antigravityUsageOps = nativeInlineAdapter("antigravity-usage", "openbot_native_antigravity_usage_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "antigravity-quota-groups-native-e2e");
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
const requestedAt = Date.parse("2026-01-01T00:00:00.000Z");
const fiveHourReset = new Date(requestedAt + 5 * 60 * 60_000).toISOString();
const laterReset = new Date(requestedAt + 6 * 60 * 60_000).toISOString();
const weeklyReset = new Date(requestedAt + 10080 * 60_000).toISOString();

const native = antigravityUsageOps.quotaGroupsNative({
  entries: [
    {
      name: "Gemini",
      buckets: [
        { id: "gemini-3-pro", window: "5h", remainingFraction: 0.4, resetMs: Date.parse(fiveHourReset) },
        { id: "gemini-3-flash", window: "5h", remainingFraction: 0.1, resetMs: Date.parse(laterReset) },
        { id: "gemini-argon-x", window: "weekly", remainingFraction: 0.9, resetMs: Date.parse(weeklyReset) },
        { id: "3p-claude", window: "weekly", remainingFraction: 0.5, resetMs: Date.parse(weeklyReset) },
        { id: "gemini-off", window: "5h", remainingFraction: 0.5, disabled: true },
      ],
    },
    {
      name: "Work",
      buckets: [
        { id: "custom-1", window: "weekly", remainingFraction: 1, resetMs: Date.parse(weeklyReset) },
        { id: "custom-2", window: "monthly", remainingFraction: 0.5 },
      ],
    },
  ],
  requestedAt,
  fiveHourMins: 300,
  weeklyMins: 10080,
  earliestResetMs: Date.UTC(2000, 0, 1),
  toleranceMs: 60_000,
});

push(results, "quota-groups", native, [
  {
    name: "Gemini",
    models: ["gemini"],
    primary: { usedPercent: 90, windowDurationMins: 300, resetsAt: Date.parse(laterReset) / 1000 },
    secondary: null,
  },
  {
    name: "Gemini",
    models: ["gemini argon"],
    primary: null,
    secondary: { usedPercent: 10, windowDurationMins: 10080, resetsAt: Date.parse(weeklyReset) / 1000 },
  },
  {
    name: "Gemini",
    models: ["claude", "gpt"],
    primary: null,
    secondary: { usedPercent: 50, windowDurationMins: 10080, resetsAt: Date.parse(weeklyReset) / 1000 },
  },
  {
    name: "Work",
    models: [],
    primary: null,
    secondary: { usedPercent: 0, windowDurationMins: 10080, resetsAt: null },
  },
]);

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
  throw new Error(`${report.failed} quota group case(s) differ. See ${join(outDir, "report.json")}`);
}
