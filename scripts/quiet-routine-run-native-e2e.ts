import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
import { quietRoutineRun } from "../src/backend/agent/routine-quiet-runs";

const { quietRoutineRunNative } = nativeAdapter("agent/quiet-routine-run").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-routine-run-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly kind: "scheduled" | "manual";
  readonly source: "test" | "script" | "webhook" | undefined;
}

const cases: Case[] = [
  { name: "scheduled-undefined", kind: "scheduled", source: undefined },
  { name: "scheduled-test", kind: "scheduled", source: "test" },
  { name: "manual-source", kind: "manual", source: "script" },
  { name: "manual-webhook", kind: "manual", source: "webhook" },
  { name: "manual-test", kind: "manual", source: "test" },
  { name: "manual-webhook-again", kind: "manual", source: "webhook" },
  { name: "scheduled-webhook", kind: "scheduled", source: "webhook" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = quietRoutineRun({ kind: entry.kind, source: entry.source });
  const native = quietRoutineRunNative(entry.kind, entry.source);
  const wired = quietRoutineRun({ kind: entry.kind, source: entry.source });
  const pass = wired === expected && native === expected;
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
  throw new Error(`${report.failed} quiet routine run case(s) differ. See ${join(outDir, "report.json")}`);
}
