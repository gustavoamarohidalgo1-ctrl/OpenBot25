import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-8-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; value: number; max: number; expected: number }[] = [
  { name: "inside", value: 42, max: 1000000, expected: 42 },
  { name: "over-max", value: 2000000, max: 1000000, expected: 1000000 },
  { name: "under-min", value: -2000000, max: 1000000, expected: -1000000 },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = workflowLayoutOps.clampCoordinateNative(entry.value, entry.max);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} workflow layout 8 case(s) differ. See ${join(outDir, "report.json")}`);
}
