import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nullStructuredItemPaths } from "../src/backend/agent/schema-typed-arguments";
import { chatTranscript } from "../src/backend/agent/side-question";
import { toolGuidance } from "../src/backend/agent/tool-guidance";
import { OPENBOT_BROWSER_NAMESPACE } from "../src/backend/browser-tools";
import { catalogNpxRowNative } from "../src/backend/mcp-server-store-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;
const customAgents = nativeInlineAdapter("custom-acp-agents", "openbot_native_custom_acp_agents_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentyfour-native-e2e");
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

const guidance = toolGuidance(OPENBOT_BROWSER_NAMESPACE, "read", { passwordVault: false });
push(
  results,
  "browser-guidance-core",
  guidance.length === 1 && guidance[0]?.startsWith("Describe only a tool"),
  true,
);
const guidanceVault = toolGuidance(OPENBOT_BROWSER_NAMESPACE, "fill_card", { passwordVault: true });
push(
  results,
  "browser-guidance-vault",
  guidanceVault.length === 2 && guidanceVault[1]?.includes("list_vault_items"),
  true,
);
const transcriptOf = (author: "user" | "agent", itemType: string) =>
  chatTranscript({ name: "Ada" }, [
    { id: "message-1", author, text: "hi", itemType, status: "completed", createdAt: "2026-01-01T00:00:00.000Z" },
  ]);
push(results, "chat-message-yes", transcriptOf("user", "agentMessage"), [{ from: "User", text: "hi" }]);
push(results, "chat-message-quiet", transcriptOf("agent", "routine_quiet_answer"), []);
push(
  results,
  "null-paths-object",
  nullStructuredItemPaths(
    { a: null, b: { c: [null] } },
    {
      type: "object",
      properties: {
        a: { type: ["null", "object"] },
        b: { type: "object", properties: { c: { type: "array", items: { type: "object" } } } },
      },
    },
  ),
  ["b.c.0"],
);
push(
  results,
  "null-paths-array",
  nullStructuredItemPaths(
    { list: [1, null] },
    { type: "object", properties: { list: { type: "array", items: { type: "object" } } } },
  ),
  ["list.1"],
);
const acpState = customAgents.answer<number>("stateCreate", { confined: false, hint: "" });
const modelsApply = (steersTurns: boolean, data: readonly object[]): object[] => {
  const fields = { instance: acpState, configId: "cfg", configName: "My Agent", steersTurns, data };
  return JSON.parse(customAgents.answer("modelsApply", fields)).models;
};
push(
  results,
  "routed-models",
  modelsApply(true, [{ model: " raw ", displayName: "Raw" }]),
  [{ model: "cfg/raw", displayName: "My Agent/Raw", steersTurns: true }],
);
push(results, "routed-models-empty", modelsApply(false, []), [
  { model: "cfg/default", displayName: "My Agent" },
]);
customAgents({ op: "stateDrop", instance: acpState });
const catalogRow = (args: readonly string[]) =>
  catalogNpxRowNative(
    { name: "apps", transport: "stdio", command: "npx", args_json: JSON.stringify(args) },
    "apps",
    ["a", "b"],
  );
push(results, "string-list-yes", catalogRow(["a", "b"]), true);
push(results, "string-list-no", catalogRow(["a"]), false);
push(
  results,
  "unlisted-endpoints",
  agentServiceOps.logUnlistedEndpointsNative({
    harness: "opencode",
    defaultHarness: "opencode",
    endpoints: [
      { id: "ep1", harness: null, modelsLen: 2 },
      { id: "ep2", harness: "opencode", modelsLen: 1 },
      { id: "ep3", harness: "other", modelsLen: 1 },
    ],
    catalog: [{ provider: "opencode", id: "ep2/model-a" }],
  }),
  ["ep1"],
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
  throw new Error(`${report.failed} misc sweep twentyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
