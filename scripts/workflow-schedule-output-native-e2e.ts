import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { workflowScheduleOutputNative } from "../src/backend/workflows/workflow-schedule-output-native";
import { workflowScheduleOutput } from "../src/backend/workflows/workflow-triggers";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-schedule-output-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; runAt: string; localLines: string[] }[] = [
  {
    name: "with-local",
    runAt: "2026-12-10T09:00:00.000Z",
    localLines: ["Local time of this run: Thursday, 2026-12-10 09:00 in UTC"],
  },
  { name: "no-local", runAt: "2026-12-10T09:00:00.000Z", localLines: [] },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = workflowScheduleOutputNative(entry.runAt, entry.localLines);
  const expected = [`Run time: ${entry.runAt}`, ...entry.localLines].join("\n");
  results.push({ name: entry.name, pass: native === expected, nativeUsed: native !== undefined });
}
results.push({
  name: "wired-utc",
  pass:
    workflowScheduleOutput("2026-12-10T09:00:00.000Z", "UTC") ===
    [
      "Run time: 2026-12-10T09:00:00.000Z",
      "Local time of this run: Thursday, 2026-12-10 09:00 in UTC (GMT+00:00). Read dates such as today on this clock.",
    ].join("\n"),
  nativeUsed: true,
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
  throw new Error(`${report.failed} workflow schedule output case(s) differ. See ${join(outDir, "report.json")}`);
}
