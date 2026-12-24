import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";
const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;
const {
  modelNames: modelNamesNative,
} = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").api;

const acpCheckCallNative = nativeAdapter("acp-agent-check");
function capabilityNamesNative(capabilities: unknown, identifierLimit: number): string[] | undefined {
  if (capabilities !== null && !isDynamicRecord(capabilities)) return undefined;
  return acpCheckCallNative.select("strings", { op: "capabilityNames", capabilities, identifierLimit });
}

import type { AcpModel } from "../src/backend/acp-configuration";

const outDir = join(import.meta.dir, "..", ".openbot-build", "acp-agent-check-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

const capabilities = {
  loadSession: true,
  promptCapabilities: { image: true, audio: false },
  mcpCapabilities: { http: true, _meta: {} },
  sessionCapabilities: { resume: {}, close: {} },
};
const models: AcpModel[] = [
  {
    id: "gpt-5",
    name: " GPT-5 ",
    description: "",
    defaultReasoningEffort: "",
    supportedReasoningEfforts: [],
    reasoningEffortConfigurable: false,
    reasoningEffortWireValues: new Map(),
    usesModelReasoningEffort: null,
  },
  {
    id: "gpt-5",
    name: "GPT-5",
    description: "",
    defaultReasoningEffort: "",
    supportedReasoningEfforts: [],
    reasoningEffortConfigurable: false,
    reasoningEffortWireValues: new Map(),
    usesModelReasoningEffort: null,
  },
  {
    id: "claude-x",
    name: "  ",
    description: "",
    defaultReasoningEffort: "",
    supportedReasoningEfforts: [],
    reasoningEffortConfigurable: false,
    reasoningEffortWireValues: new Map(),
    usesModelReasoningEffort: null,
  },
];

const capsExpected = ["loadSession", "image", "mcp:http", "session:resume", "session:close"];
const modelsExpected = ["GPT-5", "claude-x"];
const maskedExpected = "the key is [redacted] and [redacted] again";

push(results, "capability-names", capabilityNamesNative(capabilities, 128), capsExpected);
const boundedName = (name: string) => modelNamesNative([{ id: "m", name }], 70_000, 1);
const fittingName = "x".repeat(65_500);
push(results, "model-unicode", boundedName("  Perú 🚀  "), ["Perú 🚀"]);
push(results, "model-exact-buffer", boundedName(fittingName), [fittingName]);
for (const [name, input] of [
  ["model-one-byte-over", `${fittingName}x`],
  ["model-multibyte-over", "界".repeat(24_000)],
] as const) {
  push(results, name, boundedName(input), [input]);
}
push(
  results,
  "model-names",
  modelNamesNative(
    models.map((model) => ({ name: model.name, id: model.id })),
    160,
    256,
  ),
  modelsExpected,
);
push(
  results,
  "mask-values",
  acpAgentCheckOps.maskValuesNative("the key is hunter2 and hunter2 again", ["hunter2"]),
  maskedExpected,
);
push(
  results,
  "check-result",
  acpAgentCheckOps.checkResultNative({
    title: "My Agent",
    name: "ignored",
    executableBase: "acp-bin",
    version: "2.0.0",
    protocolVersion: 1,
    capabilities,
    models: modelsExpected,
    agentNameLimit: 80,
    versionLimit: 160,
    capabilitiesLimit: 32,
    identifierLimit: 128,
  }),
  {
    agentName: "My Agent",
    version: "2.0.0",
    protocolVersion: 1,
    capabilities: capsExpected,
    models: modelsExpected,
  },
);
push(
  results,
  "check-result-fallback-name",
  acpAgentCheckOps.checkResultNative({
    title: null,
    name: "",
    executableBase: "acp-bin",
    version: null,
    protocolVersion: 1,
    capabilities: null,
    models: [],
    agentNameLimit: 80,
    versionLimit: 160,
    capabilitiesLimit: 32,
    identifierLimit: 128,
  }),
  { agentName: "acp-bin", version: null, protocolVersion: 1, capabilities: [], models: [] },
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
  throw new Error(`${report.failed} acp agent check case(s) differ. See ${join(outDir, "report.json")}`);
}
