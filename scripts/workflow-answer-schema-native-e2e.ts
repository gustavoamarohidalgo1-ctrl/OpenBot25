import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const workflowAnswersOps = nativeAdapter("workflows/workflow-answers").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-answer-schema-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "schema-choice",
  parsed(workflowAnswersOps.answerValueSchemaNative({ name: "color", type: "choice", labels: ["red", "blue"] })),
  { type: "string", enum: ["red", "blue"] },
);
push(
  results,
  "schema-list",
  parsed(workflowAnswersOps.answerValueSchemaNative({ name: "tags", type: "list" })),
  { type: "array", items: { type: "string" } },
);
push(
  results,
  "schema-yesno",
  parsed(workflowAnswersOps.answerValueSchemaNative({ name: "ok", type: "yes/no" })),
  { type: "boolean" },
);
push(
  results,
  "unwrapped-wrapped",
  parsed(workflowAnswersOps.unwrappedAnswerNative(["name"], { answer: { name: "Ada" } })),
  { name: "Ada" },
);
push(
  results,
  "unwrapped-plain",
  parsed(workflowAnswersOps.unwrappedAnswerNative(["name"], { name: "Ada" })),
  { name: "Ada" },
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
  throw new Error(`${report.failed} workflow answer schema case(s) differ. See ${join(outDir, "report.json")}`);
}
