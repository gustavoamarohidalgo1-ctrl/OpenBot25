import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { resultTextNative } from "../src/backend/routine-results/result-text-native";
import { resultText } from "../src/backend/routine-results/routine-results";

const outDir = join(import.meta.dir, "..", ".openbot-build", "result-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly routineName: string;
  readonly answer: string;
}

const cases: Case[] = [
  { name: "plain", routineName: "Daily report", answer: "All done." },
  { name: "empty-answer", routineName: "Daily report", answer: "" },
  { name: "empty-name", routineName: "", answer: "Done" },
  { name: "both-empty", routineName: "", answer: "" },
  { name: "unicode", routineName: "café 日本", answer: "🚀 done" },
  { name: "newlines", routineName: "multi", answer: "line1\nline2" },
  { name: "asterisks", routineName: "**stars**", answer: "**bold**" },
  { name: "long", routineName: "informe", answer: "año ".repeat(40_000) },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = resultTextNative(entry.routineName, entry.answer);
  const pass = native !== undefined && resultText(entry.routineName, entry.answer) === native;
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
  throw new Error(`${report.failed} result text case(s) differ. See ${join(outDir, "report.json")}`);
}
