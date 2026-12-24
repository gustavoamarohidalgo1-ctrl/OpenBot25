import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { mcpElicitationResult } from "../src/backend/agent/prompts";

const form = (required: string[]) => ({
  mode: "form",
  message: "Fill in the form",
  requestedSchema: {
    type: "object",
    properties: { name: { type: "string", title: "Name" }, email: { type: "string", title: "Email" } },
    required,
  },
});
const declined = { action: "decline", content: null, _meta: null };

const cases = [
  {
    name: "field-accept",
    run: () => mcpElicitationResult(form(["name"]), { name: ["Ada"] }),
    expected: { action: "accept", content: { name: "Ada" }, _meta: null },
  },
  {
    name: "field-missing-required",
    run: () => mcpElicitationResult(form(["email"]), { name: ["Ada"] }),
    expected: declined,
  },
  { name: "field-empty", run: () => mcpElicitationResult(form([]), {}), expected: declined },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "elicitation-field-outcome-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(
  failed,
  0,
  `${failed} elicitation-field-outcome-native-e2e case(s) differ. See ${join(directory, "report.json")}`,
);
