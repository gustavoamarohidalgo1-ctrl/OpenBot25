import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { rustLogic } from "../src/backend/rust-logic";
import type { TurnRulesContract } from "../src/backend/turns-rust-contract";

type Operation = keyof TurnRulesContract;

interface RecordedCase<Name extends Operation> {
  readonly op: Name;
  readonly input: TurnRulesContract[Name]["input"];
  readonly expected: unknown;
}

type AnyCase = { [Name in Operation]: RecordedCase<Name> }[Operation];

const EXPECTED_OPERATIONS: readonly Operation[] = [
  "recoveredWork",
  "noteLines",
  "deliveryOutcome",
  "endNotice",
  "restartNote",
];
const outDir = join(import.meta.dirname, "..", ".openbot-build", "turns-rules-native-e2e");
const fixture = join(import.meta.dirname, "fixtures", "turns-rules-cases.json");
const cases: AnyCase[] = JSON.parse(readFileSync(fixture, "utf8"));
const rules = rustLogic<TurnRulesContract>("turnRules");
const passed = new Map<Operation, number>();
const failures: { index: number; op: Operation; detail: string }[] = [];

function recordedFields(actual: unknown, expected: unknown): unknown {
  if (!isDynamicRecord(actual) || !isDynamicRecord(expected)) return actual;
  return Object.fromEntries(Object.keys(expected).map((key) => [key, actual[key]]));
}

for (const [index, { op, input, expected }] of cases.entries()) {
  try {
    assert.deepEqual(recordedFields(rules(op, input), expected), expected);
    passed.set(op, (passed.get(op) ?? 0) + 1);
  } catch (error) {
    failures.push({ index, op, detail: error instanceof Error ? error.message : String(error) });
  }
}

const missing = EXPECTED_OPERATIONS.filter((op) => !passed.has(op));
const pass = failures.length === 0 && missing.length === 0;
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ pass, total: cases.length, passed: Object.fromEntries(passed), missing, failures }, null, 2)}\n`,
);
console.log(`turns-rules-native-e2e: ${cases.length - failures.length}/${cases.length} cases passed`);
if (!pass) {
  console.error(JSON.stringify({ missing, failures: failures.slice(0, 5) }, null, 2));
  process.exitCode = 1;
}
