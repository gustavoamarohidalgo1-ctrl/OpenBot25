import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { nativeLibrary } from "../src/backend/native-request";

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const OPERATIONS = ["piThreadArguments"];
const outDir = join(import.meta.dirname, "..", ".openbot-build", "clients-rules-native-e2e");
const fixture = join(import.meta.dirname, "fixtures", "clients-rules-cases.json");
const callBridge = nativeLibrary("backend/bridge");
const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function operationValue(op: string, input: DynamicRecord): unknown {
  const reply = callBridge({ op: `clientRules.${op}`, input });
  assert.ok(isDynamicRecord(reply) && "value" in reply, "The operation gave no value.");
  return reply.value;
}

const cases: unknown = JSON.parse(readFileSync(fixture, "utf8"));
assert.ok(Array.isArray(cases), "The recorded cases are not a list.");
const covered = new Set<string>();
for (const [index, item] of cases.entries())
  check(`case ${index}`, () => {
    assert.ok(isDynamicRecord(item) && isString(item.op) && isDynamicRecord(item.input), "The case is not valid.");
    covered.add(item.op);
    assert.equal(JSON.stringify(operationValue(item.op, item.input)), JSON.stringify(item.expected), item.op);
  });
check("every operation has recorded cases", () => {
  assert.deepEqual([...covered].sort(), OPERATIONS);
});

const failed = results.filter((result) => !result.pass);
const report = { ok: failed.length === 0, passed: results.length - failed.length, failed: failed.length, results };
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
console.log(`${report.passed} passed, ${report.failed} failed`);
for (const failure of failed) console.error(`${failure.name}: ${failure.detail ?? ""}`);
if (failed.length > 0) process.exitCode = 1;
