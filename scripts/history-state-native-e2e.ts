import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";
const claudeHistoryOps = nativeAdapter("claude-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "history-state-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | null | undefined): object | string | null | undefined {
  return text === undefined || text === null ? text : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  claudeHistoryOps.readHistoryStateNative([
    { key: "dev", value: "1" },
    { key: "ino", value: "2" },
    { key: "size", value: "300" },
    { key: "mtime_ms", value: "4000" },
    { key: "prefix_hash", value: "abc" },
    { key: "scan_offset", value: "50" },
    { key: "scan_hash", value: "def" },
  ]),
);
results.push({
  name: "history-state",
  pass:
    isDynamicRecord(native) &&
    native.dev === 1 &&
    native.size === 300 &&
    native.prefixHash === "abc" &&
    native.scanOffset === 50 &&
    native.scanHash === "def",
  nativeUsed: native !== null && native !== undefined,
});
const missing = claudeHistoryOps.readHistoryStateNative([{ key: "dev", value: "1" }]);
results.push({
  name: "history-state-missing",
  pass: missing === null,
  nativeUsed: missing !== undefined,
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
  throw new Error(`${report.failed} history state case(s) differ. See ${join(outDir, "report.json")}`);
}
