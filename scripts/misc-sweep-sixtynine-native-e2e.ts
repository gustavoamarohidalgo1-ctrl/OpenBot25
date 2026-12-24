import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const { advanceDecisionNative } = nativeAdapter("browser-script").api;

const channelStoreNativeCallNative = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1");

const channelStoreNativeOperations = channelStoreNativeCallNative.api;

const channelStoreOps = channelStoreNativeOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtynine-native-e2e");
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

push(results, "unread-cached", channelStoreOps.unreadCountDecisionNative({ keptValue: 7, dbCount: null, keep: true }), {
  code: "cached",
  count: 7,
  cacheStore: true,
});
push(
  results,
  "advance-stuck",
  advanceDecisionNative({ jobsErrorPresent: false, promisePresent: false, stateType: null }),
  { code: "stuck" },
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
  throw new Error(`${report.failed} misc sweep sixty-nine case(s) differ. See ${join(outDir, "report.json")}`);
}
