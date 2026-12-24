import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { isNoUpdateAnswer } from "../src/backend/agent/routine-quiet-runs";

const quietPredicatesOps = nativeInlineAdapter("agent/quiet-predicates", "openbot_native_quiet_predicates_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-predicates-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; text: string; expected: boolean }[] = [
  { name: "marker", text: "[[no-update]]", expected: true },
  { name: "marker-padded", text: "  [[no-update]]  ", expected: true },
  { name: "silent-upper", text: "[SILENT]", expected: true },
  { name: "silent-padded", text: " [Silent] ", expected: true },
  { name: "other", text: "done", expected: false },
  { name: "partial-marker", text: "[[no-update]", expected: false },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_QUIET_PREDICATES_DISABLED = "1";
  const expected = isNoUpdateAnswer(entry.text);
  delete process.env.OPENBOT_QUIET_PREDICATES_DISABLED;
  const native = quietPredicatesOps.isNoUpdateAnswerNative(entry.text);
  const wired = isNoUpdateAnswer(entry.text);
  process.env.OPENBOT_QUIET_PREDICATES_DISABLED = "1";
  const fallback = isNoUpdateAnswer(entry.text);
  delete process.env.OPENBOT_QUIET_PREDICATES_DISABLED;
  const pass = wired === expected && fallback === expected && native === entry.expected && expected === entry.expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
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
  throw new Error(`${report.failed} quiet predicates 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
