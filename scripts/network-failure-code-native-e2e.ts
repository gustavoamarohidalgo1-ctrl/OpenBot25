import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { networkFailureCode } from "../src/backend/mcp-probe";
import { nativeAdapter } from "../src/backend/native-request";

const { networkFailureCodeNative } = nativeAdapter("network-failure").required;
const both = (error: unknown, codes: (string | null)[]) => ({
  product: networkFailureCode(error),
  native: networkFailureCodeNative(codes),
});
const withCode = (code: string) => Object.assign(new Error("x"), { code });

const cases = [
  {
    name: "direct",
    run: () => both(withCode("ECONNREFUSED"), ["ECONNREFUSED"]),
    expected: { product: "ECONNREFUSED", native: "ECONNREFUSED" },
  },
  {
    name: "in-cause",
    run: () => both(new Error("wrap", { cause: withCode("ENOTFOUND") }), [null, "ENOTFOUND"]),
    expected: { product: "ENOTFOUND", native: "ENOTFOUND" },
  },
  { name: "none", run: () => both(new Error("x"), [null]), expected: { product: null, native: "" } },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "network-failure-code-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} network-failure-code-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
