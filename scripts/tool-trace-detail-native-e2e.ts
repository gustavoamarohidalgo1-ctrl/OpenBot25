import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";

type ToolTraceDetailNative = NativeRecord<"ToolTraceDetailNative">;

import { nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("agent/tool-trace-detail");
function traceDetailDecisionNative(input: NativeRecord<"TraceDetailDecisionInput">): ToolTraceDetailNative | undefined {
  const result = callNative({ op: "traceDetailDecision", ...input, recipients: [...input.recipients] });
  if (result === undefined || !isDynamicRecord(result.value)) return undefined;
  const value = result.value;
  if (value.command !== null && typeof value.command !== "string") return undefined;
  if (value.recipientAgentIds === null) return { command: value.command, recipientAgentIds: null };
  if (!Array.isArray(value.recipientAgentIds)) return undefined;
  const recipients = value.recipientAgentIds.filter((item): item is string => typeof item === "string");
  if (recipients.length !== value.recipientAgentIds.length) return undefined;
  return { command: value.command, recipientAgentIds: recipients };
}
function toolTraceDetailDecision(
  command: string | null,
  sendMessage: boolean,
  recipients: readonly string[],
): { command: string | null; recipientAgentIds: string[] | null } {
  const native = traceDetailDecisionNative({ command, sendMessage, recipients });

  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "tool-trace-detail-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  try {
    return run();
  } finally {
  }
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "trace-send-message",
    run: () => toolTraceDetailDecision("ls", true, ["agent-1"]),
    native: () => traceDetailDecisionNative({ command: "ls", sendMessage: true, recipients: ["agent-1"] }),
  },
  {
    name: "trace-plain",
    run: () => toolTraceDetailDecision("ls", false, ["agent-1"]),
    native: () => traceDetailDecisionNative({ command: "ls", sendMessage: false, recipients: ["agent-1"] }),
  },
  {
    name: "trace-empty-recipients",
    run: () => toolTraceDetailDecision(null, true, []),
    native: () => traceDetailDecisionNative({ command: null, sendMessage: true, recipients: [] }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} tool-trace-detail-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
