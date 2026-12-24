import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowAnswerField } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { createNativeRequest } from "../src/backend/native-request";

const { answerValueSchemaAllNative, unwrappedAnswerAllNative } = createNativeRequest("openbot_answer_schema", "ascii").operations("workflows/answer-schema");

function answerValueSchemaDecision(field: WorkflowAnswerField): DynamicRecord {
  const native = answerValueSchemaAllNative(field.type, field.labels);
  if (native !== undefined && native !== null) return native;
  throw new Error("Native operation is unavailable.");
}

function unwrappedAnswerDecision(fieldNames: readonly string[], record: DynamicRecord): DynamicRecord {
  const native = unwrappedAnswerAllNative(fieldNames, record);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "answer-schema-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "schema-choice",
    run: () => answerValueSchemaDecision({ name: "color", type: "choice", labels: ["red", "blue"], optional: false }),
    native: () => answerValueSchemaAllNative("choice", ["red", "blue"]),
  },
  {
    name: "schema-list",
    run: () => answerValueSchemaDecision({ name: "tags", type: "list", labels: [], optional: false }),
    native: () => answerValueSchemaAllNative("list", []),
  },
  {
    name: "unwrap-wrapped",
    run: () => unwrappedAnswerDecision(["title"], { answer: { title: "Hi" } }),
    native: () => unwrappedAnswerAllNative(["title"], { answer: { title: "Hi" } }),
  },
  {
    name: "unwrap-keeps-answer-field",
    run: () => unwrappedAnswerDecision(["answer"], { answer: { answer: "x" } }),
    native: () => unwrappedAnswerAllNative(["answer"], { answer: { answer: "x" } }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} answer-schema-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
