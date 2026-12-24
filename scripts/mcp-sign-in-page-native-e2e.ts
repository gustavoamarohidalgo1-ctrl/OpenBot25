import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { mcpSignInPage } from "../src/backend/agent/prompts";

const cases = [
  {
    name: "signin-page-ok",
    run: () => mcpSignInPage({ url: "https://example.com/login?x=1" }),
    expected: { url: "https://example.com/login?x=1", address: "https://example.com/login" },
  },
  { name: "signin-page-http", run: () => mcpSignInPage({ url: "http://example.com/login" }), expected: null },
  {
    name: "signin-page-parens",
    run: () => mcpSignInPage({ url: "https://example.com/a(b)" }),
    expected: { url: "https://example.com/a%28b%29", address: "https://example.com/a(b)" },
  },
  {
    name: "signin-page-credentials",
    run: () => mcpSignInPage({ url: "https://user:secret@example.com/login" }),
    expected: null,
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
const directory = join(import.meta.dirname, "..", ".openbot-build", "mcp-sign-in-page-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} mcp-sign-in-page-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
