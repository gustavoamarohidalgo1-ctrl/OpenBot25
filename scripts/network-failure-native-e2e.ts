import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isNetworkFailure } from "../src/backend/mcp-probe";
import { nativeAdapter } from "../src/backend/native-request";

const { isNetworkFailureNative } = nativeAdapter("network-failure").required;
const both = (error: unknown, codes: (string | null)[], fetchFailed = false) => ({
  product: isNetworkFailure(error),
  native: isNetworkFailureNative(codes, fetchFailed),
});
const withCode = (code: string) => Object.assign(new Error("x"), { code });
const failure = { product: true, native: true };
const other = { product: false, native: false };

const cases = [
  { name: "refused", run: () => both(withCode("ECONNREFUSED"), ["ECONNREFUSED"]), expected: failure },
  {
    name: "dns-in-cause",
    run: () => both(new Error("wrap", { cause: withCode("ENOTFOUND") }), [null, "ENOTFOUND"]),
    expected: failure,
  },
  { name: "fetch-failed-type", run: () => both(new TypeError("fetch failed"), [null], true), expected: failure },
  { name: "other-code", run: () => both(withCode("EACCES"), ["EACCES"]), expected: other },
  { name: "plain", run: () => both(new Error("x"), [null]), expected: other },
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
const directory = join(import.meta.dirname, "..", ".openbot-build", "network-failure-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} network-failure-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
