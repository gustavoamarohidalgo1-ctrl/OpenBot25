import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { AgentProviderId } from "@openbot/contracts/agent-providers";
import {
  BUILTIN_TOOL_CATALOG,
  browserToolsPrimer,
  callArguments,
  deferredCall,
  deferredCallArgumentsError,
  discoverTools,
  givesBrowserSchemas,
  toolCatalogNames,
  withCatalogTools,
  withChannelTools,
  withCompactDiscoveryTools,
} from "../src/backend/agent/tool-catalog";
import type { DynamicToolCallParams } from "../src/backend/protocol";

const outDir = join(import.meta.dir, "..", ".openbot-build", "tool-discovery-native-e2e");
mkdirSync(outDir, { recursive: true });

function params(arguments_: unknown): DynamicToolCallParams {
  return {
    threadId: "thread-1",
    turnId: "turn-1",
    callId: "call-1",
    namespace: "openbot",
    tool: "tool_search",
    arguments: arguments_,
  };
}

interface SearchCase {
  readonly name: string;
  readonly provider: AgentProviderId;
  readonly arguments: unknown;
}

const cases: SearchCase[] = [
  { name: "exact-qualified", provider: "codex", arguments: { query: "openbot.send_message" } },
  { name: "exact-tool-name", provider: "codex", arguments: { query: "send_message" } },
  { name: "keyword-browser", provider: "codex", arguments: { query: "browser snapshot page" } },
  { name: "keyword-memory", provider: "codex", arguments: { query: "search memories" } },
  { name: "keyword-limit-one", provider: "codex", arguments: { query: "list", limit: 1 } },
  { name: "keyword-limit-ten", provider: "codex", arguments: { queries: ["agent", "routine", "file"], limit: 10 } },
  { name: "workflow-search", provider: "codex", arguments: { query: "workflow" } },
  { name: "canvas-search", provider: "codex", arguments: { query: "canvas" } },
  { name: "workflow-keyword-strong", provider: "codex", arguments: { query: "run workflow step" } },
  { name: "no-match", provider: "codex", arguments: { query: "zzzzqqqq nonexistentthing" } },
  { name: "exact-nonready-provider", provider: "pi", arguments: { query: "openbot.web_search" } },
  { name: "browser-claude", provider: "claude", arguments: { query: "open tab navigate" } },
  { name: "describe-branch", provider: "codex", arguments: undefined },
];

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
for (const entry of cases) {
  const actual =
    entry.name === "describe-branch"
      ? discoverTools({ ...params({ names: ["openbot.send_message"] }), tool: "tool_describe" }, entry.provider)
      : discoverTools(params(entry.arguments), entry.provider);
  results.push({
    name: entry.name,
    pass: Array.isArray(actual.tools) && actual.tools.every((tool) => typeof tool.name === "string"),
  });
}

function checked(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

const toolCall = (arguments_: unknown): DynamicToolCallParams => ({ ...params(arguments_), tool: "tool_call" });
const bridgedName = (arguments_: unknown) => deferredCall(toolCall(arguments_))?.name ?? null;
checked("bridged-name-name-field", bridgedName({ name: "x.y", arguments: {} }), "x.y");
checked("bridged-name-tool-field", bridgedName({ tool: "x.y", arguments: {} }), "x.y");
checked("bridged-name-missing", bridgedName({ other: 1 }), null);
checked("bridged-name-nonstring", bridgedName({ name: 42 }), null);

const callsDiscovery = (arguments_: unknown) =>
  deferredCallArgumentsError(toolCall(arguments_), "codex")?.includes("tool_call cannot run openbot.tool_search") ??
  false;
checked("calls-discovery-search", callsDiscovery({ name: "openbot.tool_search", arguments: {} }), true);
checked("calls-discovery-describe", callsDiscovery({ tool: "openbot.tool_describe", arguments: {} }), true);
checked("calls-discovery-call", callsDiscovery({ name: "openbot.tool_call", arguments: {} }), false);
checked("calls-discovery-other", callsDiscovery({ name: "openbot.send_message", arguments: {} }), false);
checked("calls-discovery-null", callsDiscovery(null), false);

const catalogNames = BUILTIN_TOOL_CATALOG.map(({ name }) => name);
checked("catalog-names", toolCatalogNames("pi"), catalogNames.join(", "));
checked(
  "catalog-names-own-web-search",
  toolCatalogNames("codex"),
  catalogNames.filter((name) => name !== "openbot.web_search").join(", "),
);

const definition = (name: string) => ({
  type: "function" as const,
  name,
  description: name,
  inputSchema: { type: "object" as const },
});
const namespaceWith = (name: string, tools: readonly string[]) => ({
  type: "namespace" as const,
  name,
  description: name,
  tools: tools.map(definition),
});
const compact = withCompactDiscoveryTools([
  namespaceWith("openbot", ["tool_search", "web_search"]),
  namespaceWith("browser", ["snapshot"]),
]);
checked(
  "compact-plan-names",
  compact.map(({ tools }) => tools.map(({ name }) => name)),
  [["tool_search", "web_search"], ["snapshot"]],
);
checked("compact-plan-replaces-discovery", compact[0]?.tools[0]?.description === "tool_search", false);
checked("compact-plan-keeps-other-tool", compact[0]?.tools[1], definition("web_search"));
checked("compact-plan-keeps-other-namespace", compact[1], namespaceWith("browser", ["snapshot"]));

const openbotCatalog = BUILTIN_TOOL_CATALOG.filter(({ namespace }) => namespace === "openbot").map(({ tool }) => tool);
const withCatalog = withCatalogTools([namespaceWith("openbot", ["tool_search", "send_message"])], "codex");
checked(
  "catalog-tools-plan",
  withCatalog[0]?.tools.map(({ name }) => name),
  ["send_message", ...openbotCatalog.filter((tool) => tool !== "send_message" && tool !== "web_search")],
);
const withChannel = withChannelTools([namespaceWith("openbot", ["send_message", "channel_history"])]);
checked("channel-tools-plan", withChannel[0]?.tools.map(({ name }) => name).slice(0, 3), [
  "send_message",
  "channel_history",
  "channel_assign",
]);
checked(
  "channel-tools-plan-no-duplicate",
  withChannel[0]?.tools.filter(({ name }) => name === "channel_history").length,
  1,
);

const schemas = (tools: ReadonlyArray<{ name: string; schema: boolean }>) =>
  givesBrowserSchemas({
    call: "",
    guidance: [],
    tools: tools.map(({ name, schema }) => ({
      namespace: name.split(".")[0] ?? "",
      tool: name.split(".")[1] ?? "",
      name,
      description: name,
      ...(schema ? { inputSchema: {} } : {}),
    })),
  });
checked(
  "gives-browser-schemas-other-namespace",
  schemas([
    { schema: false, name: "openbot_browser.snapshot" },
    { schema: true, name: "openbot.web_search" },
  ]),
  false,
);
checked("gives-browser-schemas", schemas([{ schema: true, name: "openbot_browser.snapshot" }]), true);
checked("browser-primer-schemas", givesBrowserSchemas(browserToolsPrimer()), true);

checked("repair-json-text", callArguments('{"a": "C:\\path\\file"}'), { a: "C:\\path\\file" });
checked("trailing-closers", callArguments('{"a": 1}}  '), { a: 1 });
checked("repair-json-clean", callArguments('{"a": "ok\\n"}'), { a: "ok\n" });

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} tool discovery case(s) differ. See ${join(outDir, "report.json")}`);
}
