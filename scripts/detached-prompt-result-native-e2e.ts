import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { detachedPromptResult } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "detached-prompt-result-native-e2e");
mkdirSync(outDir, { recursive: true });

const NOTE =
  "The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.";

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "detached-user-input", actual: detachedPromptResult("user-input"), expected: { answers: {}, note: NOTE } },
  {
    name: "detached-dynamic-tool",
    actual: detachedPromptResult("dynamic-tool"),
    expected: {
      success: true,
      contentItems: [{ type: "inputText", text: JSON.stringify({ status: "waiting", next: NOTE }) }],
    },
  },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} detached prompt result case(s) differ. See ${join(outDir, "report.json")}`);
