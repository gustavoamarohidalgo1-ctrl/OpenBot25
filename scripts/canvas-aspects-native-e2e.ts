import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { higgsfieldCatalogEntry } from "../src/backend/workflows/higgsfield-catalog";

const aspectsOf = (listed: string[]) =>
  higgsfieldCatalogEntry({ id: "probe_model", name: "Probe", output_type: "image", aspect_ratios: listed })?.model
    .aspects ?? null;

const cases = [
  { name: "listed-aspects", run: () => aspectsOf(["16:9", "1:1"]), expected: ["1:1", "16:9"] },
  { name: "unknown-aspect", run: () => aspectsOf(["bogus", "4:3"]), expected: ["4:3"] },
  { name: "empty-list", run: () => aspectsOf([]), expected: null },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "canvas-aspects-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} canvas-aspects-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
