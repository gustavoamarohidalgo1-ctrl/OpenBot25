import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { rustLogic } from "../src/backend/rust-logic";

interface RecordedCase {
  readonly op: string;
  readonly branch: string;
  readonly input: DynamicRecord;
  readonly expected: unknown;
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

interface AnyRule {
  readonly [name: string]: { readonly input: object; readonly output: unknown };
}

const OPERATIONS = [
  "taskCommand",
  "activeAssignments",
  "unconfirmedStarts",
  "routineDelivery",
  "openTasks",
  "inheritedModel",
];

function isRecordedCase(value: unknown): value is RecordedCase {
  return (
    isDynamicRecord(value) &&
    isString(value.op) &&
    isString(value.branch) &&
    isDynamicRecord(value.input) &&
    "expected" in value
  );
}

const rules = rustLogic<AnyRule>("coordinationRules");
const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

const recorded: unknown = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "coordination-rules-cases.json"), "utf8"),
);
if (!Array.isArray(recorded) || !recorded.every(isRecordedCase)) throw new Error("The recorded cases are not valid.");

for (const [index, { op, branch, input, expected }] of recorded.entries())
  check(`${op} ${branch} ${index}`, () => assert.deepEqual(rules(op, input), expected));

for (const operation of OPERATIONS) {
  check(`${operation} has recorded cases`, () => assert(recorded.some(({ op }) => op === operation)));
  check(`${operation} refuses input without its fields`, () => assert.throws(() => rules(operation, {})));
}
check("an unknown operation is refused", () => assert.throws(() => rules("missing", {})));

const failed = results.filter(({ pass }) => !pass);
const outDir = join(import.meta.dirname, "..", ".openbot-build", "coordination-rules-native-e2e");
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ passed: results.length - failed.length, failed: failed.length, results }, null, 2)}\n`,
);
console.log(`coordination rules: ${results.length - failed.length} passed, ${failed.length} failed`);
if (failed.length > 0) {
  for (const { name, detail } of failed) console.error(`${name}: ${detail}`);
  throw new Error("The coordination rules differ from the recorded results.");
}
