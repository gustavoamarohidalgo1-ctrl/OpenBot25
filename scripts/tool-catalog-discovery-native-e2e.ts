import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { mayNameMcpTool } from "../src/backend/agent/tool-catalog";

const cases = [
  { name: "has-real-tool", run: () => mayNameMcpTool(["openbot.tool_search", "srv.do_thing"]), expected: true },
  { name: "only-discovery", run: () => mayNameMcpTool(["openbot.tool_search", "openbot.tool_call"]), expected: false },
  { name: "empty-names", run: () => mayNameMcpTool([]), expected: false },
  { name: "qualified-search", run: () => mayNameMcpTool(["openbot.tool_search"]), expected: false },
  { name: "qualified-other", run: () => mayNameMcpTool(["openbot.tool_other"]), expected: true },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "tool-catalog-discovery-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(
  failed,
  0,
  `${failed} tool-catalog-discovery-native-e2e case(s) differ. See ${join(directory, "report.json")}`,
);
