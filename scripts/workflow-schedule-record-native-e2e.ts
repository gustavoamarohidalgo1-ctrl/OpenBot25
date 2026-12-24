import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { workflowScheduleRecordNative } from "../src/backend/workflows/workflow-schedule-record-native";
import { workflowScheduleRecord } from "../src/backend/workflows/workflow-triggers";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-schedule-record-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const RUN_TIME = "2026-12-10T09:00:00.000Z";
const cases: { name: string; output: string; expected: Readonly<Record<string, string>> | null }[] = [
  {
    name: "full",
    output: `Run time: ${RUN_TIME}\nLocal time of this run: Thursday, 2026-12-10 04:00 in America/Lima`,
    expected: { runTime: RUN_TIME, weekday: "Thursday", localDate: "2026-12-10", localTime: "04:00" },
  },
  { name: "run-time-only", output: `Run time: ${RUN_TIME}`, expected: { runTime: RUN_TIME } },
  { name: "none", output: "no schedule here", expected: null },
  { name: "empty", output: "", expected: null },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = workflowScheduleRecordNative(entry.output);
  const wired = workflowScheduleRecord(entry.output);
  const pass =
    JSON.stringify(wired) === JSON.stringify(entry.expected) &&
    JSON.stringify(native) === JSON.stringify(entry.expected);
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
  throw new Error(`${report.failed} workflow schedule record case(s) differ. See ${join(outDir, "report.json")}`);
}
