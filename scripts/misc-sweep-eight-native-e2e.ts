import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeInlineAdapter } from "../src/backend/native-request";

const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eight-native-e2e");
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

push(results, "near-weekly", grokClientOps.nearWeeklyDurationNative(10080), true);
push(results, "near-weekly-off", grokClientOps.nearWeeklyDurationNative(5000), false);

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
  throw new Error(`${report.failed} misc sweep eight case(s) differ. See ${join(outDir, "report.json")}`);
}
