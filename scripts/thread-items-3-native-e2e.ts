import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicToolCall, reportedError, resultParts, toolProgressText } from "../src/backend/agent/thread-items";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "thread-items-3-native-e2e");
mkdirSync(outDir, { recursive: true });

const progress = (tool: string) =>
  toolProgressText({ type: "dynamicToolCall", namespace: "openbot_browser", tool }, false);
const longError = bridgeValue({
  op: "threadItems.reportedError",
  part: '{"error":"boom"}',
  limit: 4,
  errorText: "boom",
});

const dynamicCases: { name: string; value: unknown; expected: boolean }[] = [
  {
    name: "full",
    value: { threadId: "t", turnId: "u", callId: "c", namespace: null, tool: "read", arguments: {} },
    expected: true,
  },
  {
    name: "missing-arguments",
    value: { threadId: "t", turnId: "u", callId: "c", namespace: "ns", tool: "read" },
    expected: false,
  },
  {
    name: "bad-thread",
    value: { threadId: 1, turnId: "u", callId: "c", namespace: null, tool: "read", arguments: {} },
    expected: false,
  },
  { name: "not-record", value: [1, 2], expected: false },
];

const cases = [
  { name: "open", check: () => assert.equal(progress("open"), "Opening a web page…") },
  { name: "navigate", check: () => assert.equal(progress("navigate"), "Opening a web page…") },
  { name: "snapshot", check: () => assert.equal(progress("snapshot"), "Reading the web page…") },
  { name: "click", check: () => assert.equal(progress("click"), "Clicking on the web page…") },
  { name: "type", check: () => assert.equal(progress("type"), "Typing on the web page…") },
  { name: "pay", check: () => assert.equal(progress("request_near_payment"), "Sending the payment…") },
  { name: "other", check: () => assert.equal(progress("scroll"), "Using the web page…") },
  ...dynamicCases.map(({ name, value, expected }) => ({
    name,
    check: () => assert.equal(isDynamicToolCall(value), expected),
  })),
  { name: "reported-short", check: () => assert.equal(reportedError("plain text"), "plain text") },
  { name: "reported-json-error", check: () => assert.equal(longError, "boom") },
  { name: "result-parts", check: () => assert.deepEqual(resultParts({ text: "  hello  " }), ["hello"]) },
];

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
