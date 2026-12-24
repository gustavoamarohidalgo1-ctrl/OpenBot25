import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { dynamicPromptResult } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "dynamic-prompt-result-native-e2e");
mkdirSync(outDir, { recursive: true });

const questions = [{ id: "q1", header: "", question: "Color?", isSecret: false, options: null }];

const cases = [
  { name: "dynamic-answered", check: () => assert.deepEqual(dynamicPromptResult(questions, { q1: ["red"] }), {"success":true,"contentItems":[{"type":"inputText","text":"{\"responses\":[{\"id\":\"q1\",\"question\":\"Color?\",\"status\":\"answered\",\"answer\":[\"red\"]}]}"}]}) },
  { name: "dynamic-skipped", check: () => assert.deepEqual(dynamicPromptResult(questions, {}), {"success":true,"contentItems":[{"type":"inputText","text":"{\"responses\":[{\"id\":\"q1\",\"question\":\"Color?\",\"status\":\"skipped\"}]}"}]}) },
];

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
