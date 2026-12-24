import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const browserLocationOps = nativeInlineAdapter("browser-location", "openbot_native_browser_location_v1").api;
const threadEventCompactionOps = nativeAdapter("database/thread-event-compaction").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyeight-native-e2e");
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
  "ask-auto-allow",
  browserLocationOps.askDecisionNative({
    decisionMatches: false,
    pendingMatches: false,
    alwaysAllowed: true,
  }),
  { code: "autoAllow" },
);

push(results, "compact-guard-done", threadEventCompactionOps.compactCurrentGuardNative({ currentPresent: false }), {
  currentPresent: false,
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
  throw new Error(`${report.failed} misc sweep sixty-eight case(s) differ. See ${join(outDir, "report.json")}`);
}
