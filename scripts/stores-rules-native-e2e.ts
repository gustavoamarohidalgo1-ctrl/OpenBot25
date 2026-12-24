import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { rustLogic } from "../src/backend/rust-logic";

interface RecordedContract {
  usageTargets: { input: DynamicRecord; output: unknown };
  accountUsageTargets: { input: DynamicRecord; output: unknown };
  startOrder: { input: DynamicRecord; output: unknown };
  adoptThreads: { input: DynamicRecord; output: unknown };
  routineFieldIssue: { input: DynamicRecord; output: unknown };
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const outDir = join(import.meta.dirname, "..", ".openbot-build", "stores-rules-native-e2e");
mkdirSync(outDir, { recursive: true });

const storeRules = rustLogic<RecordedContract>("storeRules");
const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function record(value: unknown): DynamicRecord {
  if (!isDynamicRecord(value)) throw new Error("Expected an object.");
  return value;
}

function list(value: unknown): unknown[] {
  if (!Array.isArray(value)) throw new Error("Expected a list.");
  return value;
}

const recorded = record(
  JSON.parse(readFileSync(join(import.meta.dirname, "fixtures", "stores-rules-cases.json"), "utf8")),
);

function eachCase(group: string, run: (entry: DynamicRecord) => void): void {
  const cases = list(recorded[group]);
  check(`${group}-recorded`, () => assert.ok(cases.length > 0));
  cases.forEach((entry, index) => {
    check(`${group}-${index}`, () => run(record(entry)));
  });
}

eachCase("usageTargets", (entry) => {
  assert.deepEqual(storeRules("usageTargets", record(entry.input)), entry.expected);
});

eachCase("accountUsageTargets", (entry) => {
  assert.deepEqual(storeRules("accountUsageTargets", record(entry.input)), entry.expected);
});

eachCase("startOrder", (entry) => {
  assert.deepEqual(storeRules("startOrder", record(entry.input)), entry.expected);
});

eachCase("adoptThreads", (entry) => {
  const plan = record(storeRules("adoptThreads", record(entry.input)));
  const adopted = list(plan.adopted).map(record);
  const threadIds = [...list(entry.before)];
  for (const { agentIndex, threadId } of adopted) threadIds[Number(agentIndex)] = threadId;
  assert.deepEqual({ threadIds, saved: adopted.length > 0, left: plan.unclaimed }, entry.expected);
});

function routineFieldIssue(name: unknown, instruction: unknown): unknown {
  return storeRules("routineFieldIssue", {
    name,
    instruction,
    nameLimit: INPUT_LIMITS.routineName,
    instructionLimit: INPUT_LIMITS.routineInstruction,
  });
}

eachCase("routineFields", (entry) => {
  assert.equal(routineFieldIssue(entry.name, entry.instruction), entry.expected);
});

check("routine-instruction-limit", () => {
  const limit = INPUT_LIMITS.routineInstruction;
  assert.equal(routineFieldIssue("a", "b".repeat(limit)), null);
  assert.equal(routineFieldIssue("a", "b".repeat(limit + 1)), "instructionTooLong");
  assert.equal(routineFieldIssue("a", " ".repeat(limit + 1)), "instructionRequired");
  assert.equal(routineFieldIssue("a", "😀".repeat(limit / 2)), null);
  assert.equal(routineFieldIssue("a", `${"😀".repeat(limit / 2)}b`), "instructionTooLong");
});

const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, failed: failed.length, total: results.length, cases: results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, failed, total: report.total })}\n`);
if (failed.length > 0)
  throw new Error(`${failed.length} store rule case(s) differ. See ${join(outDir, "report.json")}`);
