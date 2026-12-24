import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { collapseWhitespaceNative, lowercaseNative } = nativeAdapter("database/text-functions").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "text-functions-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly text: string;
}

const collapseCases: Case[] = [
  { name: "plain", text: "hello world" },
  { name: "runs", text: "a  \t\n\r  b" },
  { name: "leading-trailing", text: "  padded  " },
  { name: "nbsp", text: "a b" },
  { name: "ideographic-space", text: "a　b" },
  { name: "bom", text: "﻿a﻿b" },
  { name: "nel-not-collapsed", text: "ab" },
  { name: "zwsp-not-collapsed", text: "a​b" },
  { name: "empty", text: "" },
  { name: "only-spaces", text: "   " },
  { name: "long", text: "año  日本 ".repeat(20_000) },
];

const lowercaseCases: Case[] = [
  { name: "ascii", text: "Hello WORLD" },
  { name: "dotted-capital-i", text: "İ" },
  { name: "sigma-pair", text: "ΣΣ" },
  { name: "sigma-word", text: "ΟΔΟΣ Σίσυφος" },
  { name: "sharp-s", text: "ßẞ" },
  { name: "digraph", text: "ǅǄ" },
  { name: "ligature", text: "ﬀ" },
  { name: "accented", text: "CAFÉ" },
  { name: "empty-lower", text: "" },
  { name: "long-lower", text: "AÑO 日本 ".repeat(20_000) },
];
const results: CaseResult[] = [];
for (const entry of collapseCases) {
  const expected = entry.text.replace(/\s+/gu, " ");
  const native = collapseWhitespaceNative(entry.text);
  results.push({ name: `collapse-${entry.name}`, pass: native === expected, nativeUsed: native !== undefined });
}
for (const entry of lowercaseCases) {
  const expected = entry.text.toLocaleLowerCase();
  const native = lowercaseNative(entry.text);
  results.push({ name: `lowercase-${entry.name}`, pass: native === expected, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} text functions case(s) differ. See ${join(outDir, "report.json")}`);
}
