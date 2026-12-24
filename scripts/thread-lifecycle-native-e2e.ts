import type { NativeRecord } from "../src/backend/native-protocol-types";
import type { CodexFeaturesConfigNative } from "../src/backend/agent/thread-lifecycle-native-types";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { Effect } from "effect";
import type { AgentClient } from "../src/backend/agent-client";
import { ThreadLifecycle } from "../src/backend/agent/thread-lifecycle";
import type { ThreadLifecycleOptions } from "../src/backend/agent/thread-lifecycle-types";
import type { McpToolRuntimes } from "../src/backend/mcp-provider-shapes";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/thread-lifecycle", "openbot_native_thread_lifecycle_v1", "OPENBOT_THREAD_LIFECYCLE_DISABLED");
function featuresConfigNative(fields: NativeRecord<"FeaturesConfigInput">): CodexFeaturesConfigNative | undefined { const result = callNative({ op: "featuresConfig", ...fields }); if (!result || !isDynamicRecord(result.config))
    return undefined; const config = result.config; if (config["features.goals"] !== false || config["features.request_permissions_tool"] !== false)
    return undefined; const multi = config["features.multi_agent_v2_dynamic_tools"]; const mcp = config["features.mcp_tool_list_changed"]; if (multi !== undefined && multi !== true)
    return undefined; if (mcp !== undefined && mcp !== true)
    return undefined; for (const key of Object.keys(config))
    if (key !== "features.goals" && key !== "features.request_permissions_tool" && key !== "features.multi_agent_v2_dynamic_tools" && key !== "features.mcp_tool_list_changed")
        return undefined; return { "features.goals": false, "features.request_permissions_tool": false, ...(multi === true ? { "features.multi_agent_v2_dynamic_tools": true as const } : {}), ...(mcp === true ? { "features.mcp_tool_list_changed": true as const } : {}), }; }

const { missingSessionFileNative, waitingForMcpStartupNative } = nativeInlineAdapter("agent/thread-lifecycle", "openbot_native_thread_lifecycle_v1", "OPENBOT_THREAD_LIFECYCLE_DISABLED").api;
const OUT = resolve(import.meta.dirname, "../.openbot-build/thread-lifecycle-native-e2e");

function libraryFile():
  | "openbot_thread_lifecycle.dll"
  | "libopenbot_thread_lifecycle.dylib"
  | "libopenbot_thread_lifecycle.so" {
  if (process.platform === "win32") return "openbot_thread_lifecycle.dll";
  if (process.platform === "darwin") return "libopenbot_thread_lifecycle.dylib";
  return "libopenbot_thread_lifecycle.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const BASE = {
  "features.goals": false,
  "features.request_permissions_tool": false,
  "features.multi_agent_v2_dynamic_tools": true,
  "features.mcp_tool_list_changed": true,
};

function directChecks(): void {
  check("features-config", () => {
    assert.deepStrictEqual(
      featuresConfigNative({ base: BASE, versionUnknown: true, takes164: false, takes162: false }),
      BASE,
    );
    assert.deepStrictEqual(
      featuresConfigNative({ base: BASE, versionUnknown: false, takes164: false, takes162: true }),
      {
        "features.goals": false,
        "features.request_permissions_tool": false,
        "features.multi_agent_v2_dynamic_tools": true,
      },
    );
    assert.deepStrictEqual(
      featuresConfigNative({ base: BASE, versionUnknown: false, takes164: false, takes162: false }),
      { "features.goals": false, "features.request_permissions_tool": false },
    );
  });
  check("waiting-for-mcp-startup", () => {
    assert.deepStrictEqual(waitingForMcpStartupNative({ config: { model: "x" } }, 0), {
      config: { model: "x", mcp_optional_startup_grace_ms: 0 },
    });
    assert.deepStrictEqual(waitingForMcpStartupNative({ other: 1 }, 0), { other: 1 });
  });
  check("missing-session-file", () => {
    assert.strictEqual(missingSessionFileNative(true, "ENOENT"), true);
    assert.strictEqual(missingSessionFileNative(true, "EACCES"), false);
    assert.strictEqual(missingSessionFileNative(false, "ENOENT"), false);
    assert.strictEqual(missingSessionFileNative(true, null), false);
  });
}

async function catalogRuntimeCheck(): Promise<void> {
  const agent = { id: "agent-é", name: "É", workspacePath: OUT, provider: "codex", model: "m", access: "full" };
  const server = {
    id: "s1",
    name: "catálogo",
    transport: "stdio",
    command: "npx",
    args: ["-y", "app"],
    url: "",
    env: [],
    headers: [],
    envPassthrough: [],
    workingDirectory: "",
    enabled: true,
  };
  const asked = new Set<string>();
  const catalogCommand: McpToolRuntimes["catalogCommand"] = ({ name }) => {
    asked.add(name);
    return { command: "/managed/bunx", args: ["--bun"] };
  };
  const options: unknown = {
    store: { database: { userDataPath: OUT }, sharedRoot: OUT, list: () => [agent], agentDefaults: () => ({}) },
    hooks: { logReleaseFailure: () => undefined },
    mcpServers: () => [server],
    mcpToolRuntimes: () => ({ binDirectories: [], commandAliases: {}, catalogCommand }),
  };
  const client: unknown = {
    provider: "codex",
    running: true,
    request: () =>
      Effect.succeed({
        config: { mcp_servers: {} },
        layers: [{ name: { type: "user", file: "/codex/config.toml" }, version: "1", config: {} }],
      }),
  };
  const lifecycle = new ThreadLifecycle(options as ThreadLifecycleOptions);
  const manifest = lifecycle["toolManifestPath"]("thread-1");
  await mkdir(dirname(manifest), { recursive: true });
  await writeFile(manifest, "old\n[]");
  const current = await Effect.runPromise(
    lifecycle["hasCurrentToolsEffect"](agent as never, client as AgentClient, "thread-1"),
  );
  results.push({ name: "catalog-runtime-reaches-codex", pass: current === false && asked.has("catálogo") });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_THREAD_LIFECYCLE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `thread lifecycle library not found at ${libraryPath}`);

  directChecks();
  await catalogRuntimeCheck();

  process.env.OPENBOT_THREAD_LIFECYCLE_DISABLED = "1";
  
  delete process.env.OPENBOT_THREAD_LIFECYCLE_DISABLED;

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  process.exit(failed.length > 0 ? 1 : 0);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
