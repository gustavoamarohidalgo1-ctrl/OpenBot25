import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { rustLogic } from "../src/backend/rust-logic";
import type { ServiceRulesContract } from "../src/backend/service-rust-contract";

type RecordedCase = {
  [Name in keyof ServiceRulesContract]: {
    readonly name: string;
    readonly operation: Name;
    readonly input: ServiceRulesContract[Name]["input"];
    readonly expected: ServiceRulesContract[Name]["output"];
  };
}[keyof ServiceRulesContract];

const OPERATIONS: readonly (keyof ServiceRulesContract)[] = [
  "usageLimit",
  "chosenLimit",
  "otherChoices",
  "choicesOnAccount",
  "providerAgents",
  "moveInput",
];

const rules = rustLogic<ServiceRulesContract>("serviceRules");
const outDir = join(import.meta.dirname, "..", ".openbot-build", "service-rules-native-e2e");
const cases: readonly RecordedCase[] = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "service-rules-cases.json"), "utf8"),
);
const results: { name: string; pass: boolean; detail?: string }[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

for (const entry of cases)
  check(entry.name, () => assert.deepStrictEqual(rules(entry.operation, entry.input), entry.expected));

check("every-operation-has-cases", () => {
  const covered = new Set(cases.map(({ operation }) => operation));
  assert.deepEqual(
    OPERATIONS.filter((operation) => !covered.has(operation)),
    [],
  );
});

const failed = results.filter(({ pass }) => !pass);
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ ok: failed.length === 0, failed: failed.length, total: results.length, cases: results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ ok: failed.length === 0, failed, total: results.length })}\n`);
if (failed.length > 0) throw new Error(`${failed.length} service rule case(s) differ. See ${join(outDir, "report.json")}`);
