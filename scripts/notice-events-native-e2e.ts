import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { routineNoticeEventNative, workflowNoticeEventNative } from "../src/backend/notice-events-native";
import { routineFlowNoticeEvent } from "../src/backend/routine-flows/routine-flows";
import { routineResultNoticeEvent } from "../src/backend/routine-results/routine-results";
import { workflowNoticeEvent } from "../src/backend/workflows/workflows";

const events = [
  ["turn-completed", true, true],
  ["queue-changed", true, true],
  ["routines-changed", true, false],
  ["agents-changed", false, true],
  ["workflows-changed", false, false],
  ["agent-access-changed", false, false],
] as const;

const cases = events.map(([type, routine, workflow]) => ({
  name: type,
  run: () => ({
    result: routineResultNoticeEvent({ type }),
    flow: routineFlowNoticeEvent({ type }),
    workflow: workflowNoticeEvent({ type }),
    routineNative: routineNoticeEventNative(type),
    workflowNative: workflowNoticeEventNative(type),
  }),
  expected: { result: routine, flow: routine, workflow, routineNative: routine, workflowNative: workflow },
}));

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "notice-events-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} notice-events-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
