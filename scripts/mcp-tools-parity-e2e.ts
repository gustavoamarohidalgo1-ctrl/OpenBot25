import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import {
  agentFallbackMcpServers,
  findAgentMcpTool,
  isMcpServerTool,
  MCP_SERVER_TOOL_DEFINITIONS,
  mcpFallbackRunsServer,
  mcpToolCallResponse,
} from "../src/backend/agent/mcp-tools";

import type { McpToolCallResult } from "../src/backend/mcp-probe";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-tools-parity-e2e");

function libraryFile(): "openbot_mcp_tools.dll" | "libopenbot_mcp_tools.dylib" | "libopenbot_mcp_tools.so" {
  if (process.platform === "win32") return "openbot_mcp_tools.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_tools.dylib";
  return "libopenbot_mcp_tools.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function config(overrides: Partial<McpServerConfig>): McpServerConfig {
  return {
    id: "cfg-1",
    name: "server",
    transport: "stdio",
    enabled: true,
    command: "",
    args: [],
    env: [],
    envPassthrough: [],
    workingDirectory: "",
    url: "",
    headers: [],
    ...overrides,
  };
}

interface Observed {
  readonly serverTool: boolean;
  readonly found: { readonly id: string; readonly tool: string } | null;
  readonly fallbackIds: string[];
  readonly runsStdio: boolean;
  readonly runsHttp: boolean;
  readonly response: ReturnType<typeof mcpToolCallResponse>;
}

function observe(
  tool: string,
  configs: readonly McpServerConfig[],
  enabled: readonly McpServerConfig[],
  savedIds: ReadonlySet<string>,
  agent: { readonly access?: "workspace" | "full"; readonly computerUse?: boolean },
): Observed {
  const found = findAgentMcpTool(configs, tool);
  const stdioConfig = enabled.find((entry) => entry.transport === "stdio") ?? enabled[0];
  const httpConfig = enabled.find((entry) => entry.transport === "http") ?? enabled[0];
  return {
    serverTool: isMcpServerTool(tool),
    found: found === null ? null : { id: found.config.id, tool: found.tool },
    fallbackIds: agentFallbackMcpServers(enabled, savedIds, agent).map((entry) => entry.id),
    runsStdio: stdioConfig === undefined ? false : mcpFallbackRunsServer(stdioConfig, agent),
    runsHttp: httpConfig === undefined ? false : mcpFallbackRunsServer(httpConfig, agent),
    response: mcpToolCallResponse({ content: [{ type: "text", text: "hi" }] }),
  };
}

interface ParityCase {
  readonly name: string;
  readonly tool: string;
  readonly configs: readonly McpServerConfig[];
  readonly enabled: readonly McpServerConfig[];
  readonly savedIds: ReadonlySet<string>;
  readonly agent: { readonly access?: "workspace" | "full"; readonly computerUse?: boolean };
}

const USUAL: Observed = {"serverTool": false, "found": null, "fallbackIds": ["openbot-github", "openbot-computer-use", "saved-1", "saved-3"], "runsStdio": true, "runsHttp": true, "response": {"success": true, "contentItems": [{"type": "inputText", "text": "hi"}]}};

const EXPECTED: Readonly<Record<string, Partial<Observed>>> = {
  "server-tool-known": {"serverTool": true},
  "find-direct-name": {"found": {"id": "openbot-github", "tool": "search"}},
  "find-openbot-prefix": {"found": {"id": "saved-1", "tool": "read"}},
  "find-provider-transform": {"found": {"id": "spaced", "tool": "do"}},
  "find-longest-wins": {"found": {"id": "second", "tool": "c"}},
  "find-duplicate-first-wins": {"found": {"id": "dup-1", "tool": "t"}},
  "find-non-ascii-gate": {"found": {"id": "uni", "tool": "t"}},
  "fallback-workspace-enforced": {"found": {"id": "openbot-github", "tool": "search"}, "fallbackIds": ["saved-3"], "runsStdio": false},
  "fallback-computer-off-saved": {"found": {"id": "openbot-github", "tool": "search"}},
  "fallback-full-access": {"found": {"id": "openbot-github", "tool": "search"}},
  "server-tool-list_mcp_servers": {"serverTool": true},
  "server-tool-save_mcp_server": {"serverTool": true},
  "server-tool-test_mcp_server": {"serverTool": true},
  "server-tool-set_mcp_server_enabled": {"serverTool": true},
  "server-tool-remove_mcp_server": {"serverTool": true},
};

const RESPONSES: Readonly<Record<string, ReturnType<typeof mcpToolCallResponse>>> = {
  "response-text": {"success": true, "contentItems": [{"type": "inputText", "text": "hello"}]},
  "response-image": {"success": true, "contentItems": [{"type": "inputImage", "imageUrl": "data:image/png;base64,abc123"}]},
  "response-mixed": {"success": true, "contentItems": [{"type": "inputText", "text": "see"}, {"type": "inputImage", "imageUrl": "data:image/jpeg;base64,zz"}]},
  "response-error": {"success": false, "contentItems": [{"type": "inputText", "text": "bad"}]},
  "response-empty-structured": {"success": true, "contentItems": [{"type": "inputText", "text": "{\"answer\":1}"}]},
  "response-empty-plain": {"success": true, "contentItems": [{"type": "inputText", "text": "{}"}]},
  "response-structured-fields": {"success": true, "contentItems": [{"type": "inputText", "text": "{\"b\":1,\"a\":[2.5]}"}]},
  "response-text-and-structured-fields": {"success": true, "contentItems": [{"type": "inputText", "text": "ok"}]},
  "response-resource-text": {"success": true, "contentItems": [{"type": "inputText", "text": "{\"type\":\"resource\",\"resource\":{\"uri\":\"file:///x\",\"text\":\"cuerpo é 🌔\"}}"}]},
  "response-resource-image": {"success": true, "contentItems": [{"type": "inputImage", "imageUrl": "data:image/png;base64,abc123"}]},
  "response-resource-blob": {"success": true, "contentItems": [{"type": "inputText", "text": "{\"type\":\"resource\",\"resource\":{\"uri\":\"file:///x.pdf\",\"mimeType\":\"application/pdf\",\"blob\":\"[8 characters of base64 data left out]\"}}"}]},
  "response-resource-link": {"success": true, "contentItems": [{"type": "inputText", "text": "{\"type\":\"resource_link\",\"uri\":\"https://example.test/a\",\"name\":\"Informe\"}"}]},
  "response-audio": {"success": false, "contentItems": [{"type": "inputText", "text": "see"}, {"type": "inputText", "text": "{\"type\":\"audio\",\"data\":\"[4 characters of base64 data left out]\",\"mimeType\":\"audio/wav\"}"}]},
};

function compare(entry: ParityCase): void {
  const actual = observe(entry.tool, entry.configs, entry.enabled, entry.savedIds, entry.agent);
  results.push({ name: entry.name, pass: isDeepStrictEqual(actual, { ...USUAL, ...EXPECTED[entry.name] }) });
}

const GITHUB = config({ id: "openbot-github", name: "github" });
const COMPUTER = config({ id: "openbot-computer-use", name: "computer_use" });
const SAVED = config({ id: "saved-1", name: "docs" });
const UNSAVED = config({ id: "other-1", name: "extra" });
const RESERVED = config({ id: "saved-2", name: " OpenBot " });
const SAVED_HTTP = config({ id: "saved-3", name: "remote", transport: "http", url: "https://example.invalid" });
const ENABLED: readonly McpServerConfig[] = [GITHUB, COMPUTER, SAVED, UNSAVED, RESERVED, SAVED_HTTP];
const SAVED_IDS: ReadonlySet<string> = new Set(["saved-1", "saved-2", "saved-3", "openbot-computer-use"]);

const DEFAULTS = { configs: ENABLED, enabled: ENABLED, savedIds: SAVED_IDS, agent: {} } as const;

const CASES: readonly ParityCase[] = [
  { name: "server-tool-known", tool: "list_mcp_servers", ...DEFAULTS },
  { name: "server-tool-unknown", tool: "bogus_tool", ...DEFAULTS },
  { name: "find-direct-name", tool: "github.search", ...DEFAULTS },
  { name: "find-openbot-prefix", tool: "openbot_docs.read", ...DEFAULTS },
  { name: "find-empty-remainder", tool: "github.", ...DEFAULTS },
  { name: "find-no-match", tool: "unknown.tool", ...DEFAULTS },
  {
    name: "find-provider-transform",
    tool: "my_server_.do",
    configs: [config({ id: "spaced", name: "my server!" })],
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: {},
  },
  {
    name: "find-longest-wins",
    tool: "a.b.c",
    configs: [config({ id: "first", name: "a" }), config({ id: "second", name: "a.b" })],
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: {},
  },
  {
    name: "find-duplicate-first-wins",
    tool: "x.t",
    configs: [config({ id: "dup-1", name: "x" }), config({ id: "dup-2", name: "x" })],
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: {},
  },
  {
    name: "find-non-ascii-gate",
    tool: "café.t",
    configs: [config({ id: "uni", name: "café" })],
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: {},
  },
  {
    name: "fallback-workspace-enforced",
    tool: "github.search",
    configs: ENABLED,
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: { access: "workspace" },
  },
  {
    name: "fallback-computer-off-saved",
    tool: "github.search",
    configs: ENABLED,
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: { computerUse: false },
  },
  {
    name: "fallback-full-access",
    tool: "github.search",
    configs: ENABLED,
    enabled: ENABLED,
    savedIds: SAVED_IDS,
    agent: { access: "full" },
  },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_TOOLS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `mcp tools library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  for (const definition of MCP_SERVER_TOOL_DEFINITIONS) {
    compare({
      name: `server-tool-${definition.name}`,
      tool: definition.name,
      ...DEFAULTS,
    });
  }

  const answers: readonly { readonly name: string; readonly answer: McpToolCallResult }[] = [
    { name: "response-text", answer: { content: [{ type: "text", text: "hello" }] } },
    {
      name: "response-image",
      answer: { content: [{ type: "image", data: "abc123", mimeType: "image/png" }] },
    },
    {
      name: "response-mixed",
      answer: {
        content: [
          { type: "text", text: "see" },
          { type: "image", data: "zz", mimeType: "image/jpeg" },
        ],
      },
    },
    { name: "response-error", answer: { content: [{ type: "text", text: "bad" }], isError: true } },
    { name: "response-empty-structured", answer: { content: [], structuredContent: { answer: 1 } } },
    { name: "response-empty-plain", answer: { content: [] } },
    { name: "response-structured-fields", answer: { content: [], structuredContent: { b: 1, a: [2.5] } } },
    {
      name: "response-text-and-structured-fields",
      answer: { content: [{ type: "text", text: "ok" }], structuredContent: { b: 1, a: 2 } },
    },
    {
      name: "response-resource-text",
      answer: { content: [{ type: "resource", resource: { uri: "file:///x", text: "cuerpo é 🌔" } }] },
    },
    {
      name: "response-resource-image",
      answer: {
        content: [{ type: "resource", resource: { uri: "file:///x.png", mimeType: "image/png", blob: "abc123" } }],
      },
    },
    {
      name: "response-resource-blob",
      answer: {
        content: [
          { type: "resource", resource: { uri: "file:///x.pdf", mimeType: "application/pdf", blob: "JVBERi0x" } },
        ],
      },
    },
    {
      name: "response-resource-link",
      answer: { content: [{ type: "resource_link", uri: "https://example.test/a", name: "Informe" }] },
    },
    {
      name: "response-audio",
      answer: {
        content: [
          { type: "text", text: "see" },
          { type: "audio", data: "UklG", mimeType: "audio/wav" },
        ],
        isError: true,
      },
    },
  ];
  for (const entry of answers) {
    results.push({ name: entry.name, pass: isDeepStrictEqual(mcpToolCallResponse(entry.answer), RESPONSES[entry.name]) });
  }

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
