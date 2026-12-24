import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Z } from "../src/backend/browser-tools";

const cases = [
  { name: "optional-text", schema: { q: ["s"], reason: ["s", "opt"] }, value: { q: "a" }, accepted: true },
  { name: "optional-list-form", schema: { q: ["s", ["opt"]] }, value: {}, accepted: true },
  { name: "optional-choice", schema: { button: ["e", ["left", "right"], "opt"] }, value: {}, accepted: true },
  { name: "optional-null", schema: { id: ["s", ["min", 1], "null", "opt"] }, value: { id: null }, accepted: true },
  { name: "optional-wrong-type", schema: { save: ["b", "opt"] }, value: { save: "yes" }, accepted: false },
  { name: "required-missing", schema: { q: ["s"] }, value: {}, accepted: false },
];
const results = cases.map(({ name, schema, value, accepted }) => ({
  name,
  pass: Z(schema).safeParse(value).success === accepted,
}));
const failed = results.filter((entry) => !entry.pass);
const out = join(import.meta.dirname, "..", ".openbot-build", "tool-optional-fields-e2e");
mkdirSync(out, { recursive: true });
writeFileSync(join(out, "report.json"), `${JSON.stringify({ total: results.length, failed, results }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed.length > 0) process.exit(1);
