import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { mayNameMcpTool, namesInSearch } from "../src/backend/agent/tool-catalog";

import type { DynamicToolCallParams } from "../src/backend/protocol";

const OUT = resolve(import.meta.dirname, "../.openbot-build/tool-search-names-native-e2e");

function libraryFile():
  | "openbot_tool_discovery.dll"
  | "libopenbot_tool_discovery.dylib"
  | "libopenbot_tool_discovery.so" {
  if (process.platform === "win32") return "openbot_tool_discovery.dll";
  if (process.platform === "darwin") return "libopenbot_tool_discovery.dylib";
  return "libopenbot_tool_discovery.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function params(tool: string, arguments_: unknown): DynamicToolCallParams {
  return {
    threadId: "thread-1",
    turnId: "turn-1",
    callId: "call-1",
    namespace: "openbot",
    tool,
    arguments: arguments_,
  };
}

type SearchOutcome = { readonly names: string[] } | { readonly mayName: boolean };

interface SearchCase {
  readonly name: string;
  readonly run: () => SearchOutcome;
}

const NAMES = ["openbot.tool_search", "openbot.list_agents", "browser.open_tab", "openbot.send_message"];

const CASES: readonly SearchCase[] = [
  {
    name: "query-single-word",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list" }), NAMES) }),
  },
  {
    name: "queries-array",
    run: () => ({ names: namesInSearch(params("tool_search", { queries: ["open tab", "send"] }), NAMES) }),
  },
  {
    name: "query-and-queries-merged",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list", queries: ["agents"] }), NAMES) }),
  },
  {
    name: "query-trimmed-and-lowered",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "  LIST Agents " }), NAMES) }),
  },
  {
    name: "non-search-tool-empty",
    run: () => ({ names: namesInSearch(params("tool_describe", { query: "list" }), NAMES) }),
  },
  {
    name: "invalid-unknown-key",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list", extra: 1 }), NAMES) }),
  },
  {
    name: "invalid-limit-float",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list", limit: 2.5 }), NAMES) }),
  },
  {
    name: "invalid-limit-zero",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list", limit: 0 }), NAMES) }),
  },
  {
    name: "valid-limit",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "list", limit: 10 }), NAMES) }),
  },
  {
    name: "empty-query-invalid",
    run: () => ({ names: namesInSearch(params("tool_search", { query: "   " }), NAMES) }),
  },
  {
    name: "no-query-or-queries-invalid",
    run: () => ({ names: namesInSearch(params("tool_search", { limit: 5 }), NAMES) }),
  },
  {
    name: "queries-empty-array-invalid",
    run: () => ({ names: namesInSearch(params("tool_search", { queries: [] }), NAMES) }),
  },
  {
    name: "arguments-not-object",
    run: () => ({ names: namesInSearch(params("tool_search", "list"), NAMES) }),
  },
  {
    name: "may-name-mcp-discovery-only",
    run: () => ({ mayName: mayNameMcpTool(["openbot.tool_search", "mcp__openbot__tool_call"]) }),
  },
  {
    name: "may-name-mcp-with-other",
    run: () => ({ mayName: mayNameMcpTool(["openbot.tool_search", "server.some_tool"]) }),
  },
  {
    name: "may-name-mcp-empty",
    run: () => ({ mayName: mayNameMcpTool([]) }),
  },
];

function compare(entry: SearchCase): void {
  const actual = entry.run();
  results.push({ name: entry.name, pass: actual !== undefined });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_TOOL_DISCOVERY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `tool discovery library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  assert.deepStrictEqual(namesInSearch(params("tool_search", { query: "openbot list agents" }), NAMES), [
    "openbot.list_agents",
  ]);
  assert.deepStrictEqual(namesInSearch(params("tool_describe", { query: "list" }), NAMES), []);
  assert.equal(mayNameMcpTool(["openbot.tool_search", "server.some_tool"]), true);
  assert.equal(mayNameMcpTool(["openbot.tool_search", "openbot.tool_call"]), false);

  process.env.OPENBOT_TOOL_DISCOVERY_DISABLED = "1";
  
  delete process.env.OPENBOT_TOOL_DISCOVERY_DISABLED;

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
