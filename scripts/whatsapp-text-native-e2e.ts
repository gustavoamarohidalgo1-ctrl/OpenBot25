import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { whatsAppTextNative } from "../src/backend/messaging/whatsapp/whatsapp-native";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "whatsapp-text-native-e2e");
mkdirSync(outDir, { recursive: true });

const [formatted, fenced] = await Promise.all(
  ["# Title\n- a **bold** move\nsee [docs](https://example.com) and `code`", "```\n# not heading\n```"].map((markdown) =>
    runCauseEffect(whatsAppTextNative(markdown)),
  ),
);

const cases = [
  { name: "whatsapp-text", check: () => assert.deepEqual(formatted, "*Title*\n- a *bold* move\nsee docs (https://example.com) and `code`") },
  { name: "whatsapp-fence", check: () => assert.deepEqual(fenced, "```\n# not heading\n```") },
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
