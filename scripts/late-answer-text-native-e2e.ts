import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { lateAnswerText } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "late-answer-text-native-e2e");
mkdirSync(outDir, { recursive: true });

const question = { id: "q1", header: "", question: "Color?", isSecret: false, options: null };

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "late-answered", actual: lateAnswerText([question], { q1: ["red", "blue"] }), expected: "> Color?\n\nred, blue" },
  { name: "late-unanswered", actual: lateAnswerText([question], {}), expected: "" },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} late answer text case(s) differ. See ${join(outDir, "report.json")}`);
