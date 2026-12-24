import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { promptQuestionsProblem } from "../src/backend/agent/prompts";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "problem-empty": "questions must be a non-empty array of question objects, not text.",
  "problem-duplicate-id": "questions[1].id is the id of an earlier question. Give each question a different id, or leave id out.",
  "problem-valid": null
};

const question = (id: string, text: string) => ({ id, header: "", question: text, isSecret: false, options: null });

const cases = [
  { name: "problem-empty", run: () => promptQuestionsProblem([]) },
  { name: "problem-duplicate-id", run: () => promptQuestionsProblem([question("q1", "One?"), question("q1", "Two?")]) },
  { name: "problem-valid", run: () => promptQuestionsProblem([{ ...question("q1", "Color?"), header: "H", options: [{ label: "Red", description: "" }] }]) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "prompt-questions-problem-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} prompt-questions-problem-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
