import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const callNative = nativeAdapter("database/thread-message-fold");


import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

import { operations as conversationWriterKeysOps } from "../src/backend/database/conversation-writer-keys-native";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { operations as workflowWalkTextOps } from "../src/backend/workflows/workflow-walk-text-native";

const browserCdpValuesOps = nativeInlineAdapter("browser-cdp-values", "openbot_native_browser_cdp_values_v1").api;
const subagentUpdatesOps = nativeInlineAdapter("agent/subagent-updates", "openbot_native_subagent_updates_v1").required;
const { isNoUpdateToolCallNative } = nativeAdapter("agent/quiet-routine-run").required;
const providerModelsOps = nativeInlineAdapter("agent/provider-models", "openbot_native_provider_models_v1").required;

function mergeReplayValuesNative(fields: NativeRecord<"MergeReplayValuesInput">): string | undefined {
  const value = callNative.api.mergeReplayValues(fields);
  return typeof value === "string" ? value : JSON.stringify(value);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fifteen-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "earlier-job-ids",
  workflowWalkTextOps.earlierJobIdsNative({ kind: "agent", input: "in", settings: { model: "m" }, sources: [] }, [
    { id: "j1", status: "failed", kind: "agent", input: "in", settings: { model: "m" }, sources: [] },
    { id: "j2", status: "stopped", kind: "agent", input: "in", settings: { model: "m" }, sources: [] },
    { id: "j3", status: "done", kind: "agent", input: "in", settings: { model: "m" }, sources: [] },
    { id: "j4", status: "failed", kind: "agent", input: "in", settings: { model: "m" }, sources: [] },
  ]),
  ["j1", "j2"],
);

push(
  results,
  "serialize-subagent-state",
  subagentUpdatesOps.serializeSubagentStateNative({
    turns: [["t1", { subagents: [{ id: "s1" }], ended: true, extra: "drop" }]],
    turnOf: [["s1", "t1"]],
    aliases: [["alias", "s1"]],
    streams: [["stream-1", [["k", "v"]]]],
  }),
  {
    turns: [["t1", { subagents: [{ id: "s1" }], ended: true }]],
    turnOf: [["s1", "t1"]],
    aliases: [["alias", "s1"]],
    streams: [["stream-1", [["k", "v"]]]],
  },
);
push(
  results,
  "is-no-update-tool-call",
  isNoUpdateToolCallNative({
    itemType: "toolCall",
    bridgedName: null,
    name: "mcp__openbot__routine_no_update",
    tool: null,
    noUpdateTool: "routine_no_update",
  }),
  true,
);
push(
  results,
  "model-variant",
  providerModelsOps.modelVariantNative("GPT-5_medium-High_custom", ["medium", "high", "custom", "low"]),
  "custom-high-medium",
);
push(
  results,
  "merge-replay-values",
  parsed(
    mergeReplayValuesNative({
      existingUndefined: false,
      importedUndefined: false,
      existing: [
        ["a", 1],
        ["b", 2],
      ],
      imported: [
        ["b", 20],
        ["c", 3],
      ],
    }),
  ),
  [1, 20, 3],
);
push(
  results,
  "merge-replay-undefined",
  mergeReplayValuesNative({ existingUndefined: true, importedUndefined: true, existing: [], imported: [] }),
  "undefined",
);

push(results, "next-ordinal", conversationWriterKeysOps.nextOrdinalNative(true, 41), 41);
push(results, "next-ordinal-none", conversationWriterKeysOps.nextOrdinalNative(false, null), 0);
push(
  results,
  "read-viewport",
  browserCdpValuesOps.readViewportNative({
    clientWidth: 800.4,
    clientHeight: null,
    fallbackWidth: 1024,
    fallbackHeight: 768,
  }),
  { width: 800, height: 768 },
);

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
  throw new Error(`${report.failed} misc sweep fifteen case(s) differ. See ${join(outDir, "report.json")}`);
}
