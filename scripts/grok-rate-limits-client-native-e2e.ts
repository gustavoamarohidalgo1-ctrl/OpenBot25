import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const outDir = join(import.meta.dir, "..", ".openbot-build", "grok-rate-limits-client-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native: unknown = JSON.parse(
  nativeAdapter("grok-home").required.grokRateLimitsNative({
  usedPercent: 25,
  startMs: Date.parse("2026-01-01T00:00:00.000Z"),
  endMs: Date.parse("2026-01-08T00:00:00.000Z"),
  periodType: "weekly",
}),
);
const rateLimits = isDynamicRecord(native) && isDynamicRecord(native.rateLimits) ? native.rateLimits : undefined;
const secondary = isDynamicRecord(rateLimits?.secondary) ? rateLimits.secondary : undefined;
results.push({
  name: "grok-rate-limits-client",
  pass: secondary?.usedPercent === 25 && secondary?.windowDurationMins === 10080,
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
  throw new Error(`${report.failed} grok rate limits client case(s) differ. See ${join(outDir, "report.json")}`);
}
