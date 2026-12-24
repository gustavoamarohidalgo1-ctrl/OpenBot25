import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { whatsAppSavedNamePartNative } from "../src/backend/messaging/whatsapp/whatsapp-native";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "savedName:cleaning": "my_file_.png",
  "savedName:run-collapses": "a_b",
  "savedName:leading-strip": "hidden_name",
  "savedName:underscore-lead": "lead",
  "savedName:hundred-slice": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
  "savedName:wired": "my_file.png",
  "savedName:keeps-letter": "café",
  "savedName:fits-a-linux-file-name": `告書${"報告書".repeat(21)}.pdf`,
};

const names: readonly (readonly [string, string])[] = [
  ["savedName:cleaning", "my file!.png"],
  ["savedName:run-collapses", "a  b"],
  ["savedName:leading-strip", "..hidden_name"],
  ["savedName:underscore-lead", "__lead"],
  ["savedName:hundred-slice", "x".repeat(120)],
  ["savedName:wired", "my file.png"],
  ["savedName:keeps-letter", "café"],
  ["savedName:fits-a-linux-file-name", `${"報告書".repeat(40)}.pdf`],
];
const saved = new Map<string, string>();
for (const [name, value] of names) saved.set(name, await runCauseEffect(whatsAppSavedNamePartNative(value)));
const cases = names.map(([name]) => ({ name, run: () => saved.get(name) }));

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-render-native-e2e");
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
  throw new Error(`${report.failed} whatsapp-render-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
