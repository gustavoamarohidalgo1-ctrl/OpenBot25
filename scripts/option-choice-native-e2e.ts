import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { higgsfieldCatalogEntry } from "../src/backend/workflows/higgsfield-catalog";

function choiceOf(parameter: DynamicRecord) {
  const entry = higgsfieldCatalogEntry({
    id: "probe_model",
    name: "Probe",
    output_type: "image",
    aspect_ratios: ["1:1"],
    parameters: [parameter],
  });
  assert.ok(entry);
  return { shown: entry.model.options ?? null, sent: entry.plan.options ?? null };
}

const cases = [
  {
    name: "choice-switch-bool-type",
    run: () => choiceOf({ name: "sound", type: "boolean", default: true }),
    expected: {
      shown: [{ name: "sound", kind: "switch", values: ["off", "on"], default: "on" }],
      sent: { sound: { off: false, on: true } },
    },
  },
  {
    name: "choice-listed",
    run: () => choiceOf({ name: "size", options: ["small", "large"], default: "large" }),
    expected: {
      shown: [{ name: "size", kind: "choice", values: ["small", "large"], default: "large" }],
      sent: { size: { small: "small", large: "large" } },
    },
  },
  {
    name: "choice-too-few",
    run: () => choiceOf({ name: "size", options: ["small"] }),
    expected: { shown: null, sent: null },
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "option-choice-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} option-choice-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
