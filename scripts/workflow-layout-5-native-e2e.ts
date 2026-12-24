import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeAdapter } from "../src/backend/native-request";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const callNative = nativeAdapter("workflows/workflow-layout");

const checkTriggerEventNative = (fields: NativeRecord<"CheckTriggerEventInput">) =>
  callNative.api.checkTrigger(fields.trigger, fields.event, [...fields.events], fields.op);

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-5-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; trigger: string; event: string | null; events: string[]; op: number; expected: string }[] =
  [
    {
      name: "known-event",
      trigger: "github",
      event: "issue.opened",
      events: ["issue.opened", "issue.closed"],
      op: 2,
      expected: "",
    },
    {
      name: "unknown-event",
      trigger: "github",
      event: "issue.pinned",
      events: ["issue.opened", "issue.closed"],
      op: 3,
      expected:
        'Op 3: the github trigger has event "issue.pinned", which is unknown. Set event to one of: issue.opened, issue.closed.',
    },
    {
      name: "missing-event",
      trigger: "github",
      event: null,
      events: ["issue.opened"],
      op: 1,
      expected: "Op 1: the github trigger has no event. Set event to one of: issue.opened.",
    },
    { name: "no-events", trigger: "manual", event: null, events: [], op: 4, expected: "" },
  ];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = checkTriggerEventNative({
    trigger: entry.trigger,
    event: entry.event,
    events: entry.events,
    op: entry.op,
  });
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}
results.push({
  name: "schedule-valid",
  pass: workflowLayoutOps.checkedScheduleNative(true) === "",
  nativeUsed: workflowLayoutOps.checkedScheduleNative(true) !== undefined,
});
results.push({
  name: "schedule-invalid",
  pass: workflowLayoutOps.checkedScheduleNative(false) === "The schedule is not a valid routine schedule.",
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
  throw new Error(`${report.failed} workflow layout 5 case(s) differ. See ${join(outDir, "report.json")}`);
}
