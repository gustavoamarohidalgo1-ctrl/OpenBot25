import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { visibleDynamicChoice, visibleToolChoice } from "../src/backend/agent/tool-catalog";

const outDir = join(import.meta.dir, "..", ".openbot-build", "visible-tools-choice-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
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
  { name: "tool-own", run: () => visibleToolChoice("codex"), expected: "own" },
  { name: "tool-all", run: () => visibleToolChoice("deepseek"), expected: "all" },
  { name: "dynamic-kimi", run: () => visibleDynamicChoice("kimi"), expected: "kimi" },
  { name: "dynamic-antigravity", run: () => visibleDynamicChoice("antigravity"), expected: "antigravity" },
];

const results: CaseResult[] = [];
for (const { name, run, expected } of cases) results.push({ name, pass: matches(run(), expected) });

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} visible-tools-choice-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
