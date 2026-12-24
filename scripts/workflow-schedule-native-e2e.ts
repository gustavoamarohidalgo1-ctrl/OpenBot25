import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-schedule-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
const triggerNode = {
  id: "n1",
  kind: "trigger",
  at: { x: 0, y: 0 },
  fields: { trigger: "manual" },
};
check(
  "with-schedule-new",
  parseNative(
    workflowLayoutOps.withScheduleNative({
      node: triggerNode,
      scheduled: { kind: "daily", time: "08:00" },
      scheduleTimezone: "Europe/Berlin",
      hasTimezone: false,
    }),
  ),
  {
    id: "n1",
    kind: "trigger",
    at: { x: 0, y: 0 },
    fields: { trigger: "schedule", timezone: "Europe/Berlin" },
    schedule: { kind: "daily", time: "08:00" },
  },
);
check(
  "with-schedule-none",
  parseNative(
    workflowLayoutOps.withScheduleNative({
      node: triggerNode,
      scheduled: null,
      scheduleTimezone: null,
      hasTimezone: false,
    }),
  ),
  triggerNode,
);
check(
  "with-schedule-nontrigger",
  parseNative(
    workflowLayoutOps.withScheduleNative({
      node: { id: "a1", kind: "agent", at: { x: 1, y: 2 }, fields: { prompt: "hi" } },
      scheduled: { kind: "daily", time: "08:00" },
      scheduleTimezone: null,
      hasTimezone: false,
    }),
  ),
  { id: "a1", kind: "agent", at: { x: 1, y: 2 }, fields: { prompt: "hi" } },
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
  throw new Error(`${report.failed} workflow schedule case(s) differ. See ${join(outDir, "report.json")}`);
}
