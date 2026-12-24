import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { BrowserRulesContract } from "../src/backend/browser-rust-contract";
import { rustLogic } from "../src/backend/rust-logic";

type RuleName = keyof BrowserRulesContract;
type RuleCases = {
  readonly [Name in RuleName]: readonly {
    readonly input: BrowserRulesContract[Name]["input"];
    readonly expected: BrowserRulesContract[Name]["output"];
  }[];
};

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-rules-native-e2e");
const cases: RuleCases = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "browser-rules-cases.json"), "utf8"),
);
const rules = rustLogic<BrowserRulesContract>("browserRules");
const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function checkRule<Name extends RuleName>(name: Name): void {
  check(`${name} has cases`, () => assert.ok(cases[name].length > 0));
  for (const [index, { input, expected }] of cases[name].entries())
    check(`${name} ${index + 1}`, () => assert.deepEqual(rules(name, input), expected));
}

checkRule("toolTabs");
checkRule("nextActiveTab");
checkRule("currentImage");
checkRule("scriptEnd");

const failed = results.filter((result) => !result.pass);
const report = { total: results.length, passed: results.length - failed.length, failed: failed.length, results };
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
for (const result of failed) console.error(`${result.name}: ${result.detail}`);
console.log(`Browser rules: ${report.passed} of ${report.total} cases passed.`);
if (failed.length > 0) process.exitCode = 1;
