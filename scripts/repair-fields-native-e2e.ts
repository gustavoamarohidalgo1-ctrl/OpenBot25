import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { repairBrowserToolInput } from "../src/backend/browser-tool-input";

const outDir = join(import.meta.dir, "..", ".openbot-build", "repair-fields-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  {
    name: "ref-becomes-target",
    actual: repairBrowserToolInput("click", { ref: "3:abc:1" }),
    expected: { value: { target: { kind: "ref", ref: "3:abc:1", revision: 3 } } },
  },
  {
    name: "clear-becomes-mode",
    actual: repairBrowserToolInput("type", { target: "x", text: "é", clear: true }),
    expected: { value: { target: { kind: "css", selector: "x" }, text: "é", mode: "replace" } },
  },
  { name: "not-an-object", actual: repairBrowserToolInput("click", "no"), expected: { value: "no" } },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} repaired field case(s) differ. See ${join(outDir, "report.json")}`);
