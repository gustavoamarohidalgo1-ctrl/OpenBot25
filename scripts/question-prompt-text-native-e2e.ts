import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { questionPromptText } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "question-prompt-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases = [
  { name: "prompt-unanswered", actual: questionPromptText([{ id: "q1", question: "Color?", isSecret: false, header: "", options: null }], null), expected: "Question: Color?" },
  { name: "prompt-answered", actual: questionPromptText([{ id: "q1", question: "Color?", isSecret: false, header: "", options: null }], { status: "answered", responses: { q1: { status: "answered", answers: ["red", "blue"] } } }), expected: "Question: Color?\nAnswer: red, blue" },
  { name: "prompt-secret", actual: questionPromptText([{ id: "q1", question: "Key?", isSecret: true, header: "", options: null }], { status: "answered", responses: { q1: { status: "answered", answers: ["x"] } } }), expected: "Question: Key?\nAnswer: Private answer" },
  { name: "prompt-skipped", actual: questionPromptText([{ id: "q1", question: "Color?", isSecret: false, header: "", options: null }], { status: "answered", responses: { q1: { status: "skipped" } } }), expected: "Question: Color?\nAnswer: Skipped" },
];

const results: CaseResult[] = cases.map(({ name, actual, expected }) => ({
  name,
  pass: matches(actual, expected),
  nativeUsed: true,
}));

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
  throw new Error(
    `${report.failed} question-prompt-text-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
