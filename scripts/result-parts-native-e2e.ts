import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { CONVERSATION_TRACE_TEXT_LIMIT } from "@openbot/contracts/ipc";
import { boundedResultText, reportedError, resultParts } from "../src/backend/agent/thread-items";

const LIMIT = 500;
const long = "x".repeat(600);
const unchanged = (text: string) => text;
const bounded = (type: string, text: string) => boundedResultText({ id: "item-1", type }, [text], unchanged);

const cases = [
  { name: "trace-limit", run: () => CONVERSATION_TRACE_TEXT_LIMIT, expected: LIMIT },
  { name: "parts-string", run: () => resultParts(" hello "), expected: ["hello"] },
  { name: "parts-array", run: () => resultParts([" a ", { output: "b" }]), expected: ["a", "b"] },
  { name: "parts-first-key", run: () => resultParts({ text: "t", output: "o" }), expected: ["o"] },
  { name: "parts-empty", run: () => resultParts("   "), expected: [] },
  {
    name: "reported-long-error",
    run: () => reportedError(JSON.stringify({ error: " boom ", detail: long })),
    expected: "boom",
  },
  {
    name: "reported-long-not-json",
    run: () => reportedError(`{"error":" boom "}${long}`),
    expected: `{"error":" boom "}${long}`,
  },
  { name: "reported-short-plain", run: () => reportedError("plain failure"), expected: "plain failure" },
  {
    name: "bounded-head-truncate",
    run: () => bounded("mcpToolCall", `start${long}`),
    expected: `start${"x".repeat(LIMIT - 6)}…`,
  },
  {
    name: "bounded-tail-truncate",
    run: () => bounded("commandExecution", `${long}end`),
    expected: `…${"x".repeat(LIMIT - 4)}end`,
  },
  { name: "bounded-short", run: () => bounded("mcpToolCall", "short"), expected: "short" },
  { name: "bounded-empty", run: () => bounded("mcpToolCall", ""), expected: null },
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
const directory = join(import.meta.dirname, "..", ".openbot-build", "result-parts-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} result-parts-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
