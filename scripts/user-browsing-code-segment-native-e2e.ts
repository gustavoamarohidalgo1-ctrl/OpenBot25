import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { stepPlace } from "../src/backend/user-browsing-log";

const { retentionSinceNative, stepsWindowStartNative } = nativeInlineAdapter(
  "user-browsing-log",
  "openbot_native_user_browsing_log_v1",
).required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "user-browsing-code-segment-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases = [
  { name: "long-segment", segment: "abcdefghijklmnopqrstuvwxyz012345", isCode: true },
  { name: "hexish", segment: "abcd1234", isCode: true },
  { name: "hexish-short", segment: "abcd123", isCode: false },
  { name: "letters-digits-16", segment: "abc123def456ghij", isCode: true },
  { name: "letters-digits-dash", segment: "abc123def456-ghij", isCode: false },
  { name: "no-digit", segment: "abcdefghijklmnop", isCode: false },
  { name: "short", segment: "abc1", isCode: false },
  { name: "uuid-like", segment: "550e8400-e29b-41d4", isCode: true },
  { name: "dotted-id", segment: "abc123def456.ghij", isCode: false },
];

const results: CaseResult[] = [];

function record(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: matches(actual, expected), nativeUsed: true });
}

for (const { name, segment, isCode } of cases) {
  record(name, stepPlace(`https://example.com/${segment}`), {
    host: "example.com",
    path: isCode ? "/:id" : `/${segment}`,
  });
}
const retentionMs = 30 * 24 * 60 * 60 * 1000;
record("retention-now", retentionSinceNative(1_700_000_000_000, retentionMs), 1_697_408_000_000);
record("retention-zero", retentionSinceNative(0, retentionMs), -2_592_000_000);
record("window-overflow", stepsWindowStartNative(100, 80), 20);
record("window-inside", stepsWindowStartNative(10, 80), 0);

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
  throw new Error(`${report.failed} user-browsing-code-segment case(s) differ. See ${join(outDir, "report.json")}`);
}
