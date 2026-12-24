import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { toolCallIdempotencyKey } from "../src/backend/agent/tool-call-idempotency";

const callNative = nativeInlineAdapter("agent/tool-call-idempotency", "openbot_native_tool_call_idempotency_v1");
function toolCallIdempotencyKeyNative(params: NativeRecord<"ToolCallIdempotencyKeyInput">): string | undefined { const result = callNative.api.toolCallIdempotencyKey(params.threadId, params.turnId, params.callId, INPUT_LIMITS.identifier); if (result === undefined || typeof result.key !== "string" || result.key.length === 0)
    return undefined; return result.key; }

const outDir = join(import.meta.dir, "..", ".openbot-build", "tool-call-idempotency-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function oracle(params: { threadId: string; turnId: string; callId: string }): string {
  const key = `${params.threadId}:${params.turnId}:${params.callId}`;
  if (key.length <= INPUT_LIMITS.identifier) return key;
  const digest = createHash("sha256")
    .update(JSON.stringify([params.threadId, params.callId]))
    .digest("hex");
  return `${digest}:${params.turnId}:tool-call`;
}

interface KeyCase {
  readonly name: string;
  readonly params: { threadId: string; turnId: string; callId: string };
  readonly nativeExpected: boolean;
}

const cases: KeyCase[] = [
  { name: "short-key", params: { threadId: "thread-1", turnId: "turn-1", callId: "call-1" }, nativeExpected: true },
  {
    name: "exactly-at-limit",
    params: { threadId: "t".repeat(60), turnId: "u".repeat(10), callId: "c".repeat(56) },
    nativeExpected: true,
  },
  {
    name: "one-over-limit",
    params: { threadId: "t".repeat(60), turnId: "u".repeat(10), callId: "c".repeat(57) },
    nativeExpected: true,
  },
  {
    name: "long-thread",
    params: { threadId: "t".repeat(200), turnId: "turn-1", callId: "call-1" },
    nativeExpected: true,
  },
  { name: "empty-fields", params: { threadId: "", turnId: "", callId: "" }, nativeExpected: true },
  {
    name: "colons-inside-ids",
    params: { threadId: "a:b", turnId: "c:d", callId: "e:f" },
    nativeExpected: true,
  },
  {
    name: "hashed-quotes-and-backslashes",
    params: { threadId: `th"read\\${"x".repeat(120)}`, turnId: "turn-9", callId: `ca"ll\\y${"z".repeat(20)}` },
    nativeExpected: true,
  },
  {
    name: "hashed-newline-and-tab",
    params: { threadId: `line1\nline2\t${"x".repeat(130)}`, turnId: "turn-2", callId: "call\t3" },
    nativeExpected: true,
  },
  {
    name: "nonascii",
    params: { threadId: `café${"x".repeat(140)}`, turnId: "turn-1", callId: "call-1" },
    nativeExpected: true,
  },
];

for (const entry of cases) {
  process.env.OPENBOT_TOOL_CALL_IDEMPOTENCY_DISABLED = "1";
  const expected = toolCallIdempotencyKey(entry.params);
  delete process.env.OPENBOT_TOOL_CALL_IDEMPOTENCY_DISABLED;
  const native = toolCallIdempotencyKeyNative(entry.params);
  record(
    entry.name,
    toolCallIdempotencyKey(entry.params) === expected &&
      oracle(entry.params) === expected &&
      (entry.nativeExpected ? native === expected : native === undefined),
    native !== undefined,
  );
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} tool call idempotency case(s) differ. See ${join(outDir, "report.json")}`);
}
