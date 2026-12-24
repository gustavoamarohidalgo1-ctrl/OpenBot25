import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";
const claudeHistoryOps = nativeAdapter("claude-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "turn-list-digest-native-e2e");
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
const empty = claudeHistoryOps.turnListDigestNative({ rows: [], selectedBefore: 0 });
results.push({
  name: "digest-empty",
  pass: empty === null,
  nativeUsed: empty !== undefined,
});
const native = parseNative(
  claudeHistoryOps.turnListDigestNative({
    rows: [
      ["t1", 1, 5, null],
      ["t2", 6, 9, "m1"],
    ],
    selectedBefore: 3,
  }),
);
results.push({
  name: "digest-rows",
  pass:
    isDynamicRecord(native) &&
    native.turns === 2 &&
    native.lastStart === 6 &&
    typeof native.digest === "string" &&
    native.digest.length === 64,
  nativeUsed: native !== undefined && native !== null,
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
  throw new Error(`${report.failed} turn list digest case(s) differ. See ${join(outDir, "report.json")}`);
}
