import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, realpath, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import { resolveClaudeCli } from "../src/backend/cli";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { testMcpServer } from "../src/backend/mcp-probe";
import { makeGitWorkspace, removeRun, startClaudeAgent } from "./claude-agent-harness";
import { observedClaude } from "./claude-observed-cli";

const OUT = resolve(import.meta.dirname, "../.openbot-build/claude-mcp-working-directory-e2e");
const SERVER_NAME = "workdir";
const TOOL_PREFIX = `mcp__${SERVER_NAME}__`;
const MODEL = "claude-haiku-5-5";
const STATUS_DEADLINE_MS = 60_000;
const SETTLED = new Set(["connected", "failed", "needs-auth", "disabled"]);

const SERVER_SOURCE = `import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
const greeting = readFileSync("greeting.txt", "utf8").trim();
const send = (message) => process.stdout.write(JSON.stringify(message) + "\\n");
createInterface({ input: process.stdin }).on("line", (line) => {
  const message = JSON.parse(line);
  if (message.id === undefined) return;
  if (message.method === "initialize")
    return send({ jsonrpc: "2.0", id: message.id, result: {
      protocolVersion: message.params?.protocolVersion ?? "2025-06-18",
      capabilities: { tools: {} },
      serverInfo: { name: "workdir", version: "1.0.0" },
    } });
  if (message.method === "tools/list")
    return send({ jsonrpc: "2.0", id: message.id, result: { tools: [
      { name: "greet", description: greeting, inputSchema: { type: "object" } },
    ] } });
  send({ jsonrpc: "2.0", id: message.id, error: { code: -32601, message: "Unknown method" } });
});
`;

function stdioServer(workingDirectory: string): McpServerConfig {
  return {
    id: SERVER_NAME,
    name: SERVER_NAME,
    transport: "stdio",
    enabled: true,
    command: "node",
    args: ["server.mjs"],
    env: [],
    envPassthrough: [],
    workingDirectory,
    url: "",
    headers: [],
  };
}

async function claudeStatus(root: string, server: McpServerConfig) {
  const workspace = join(root, "workspace");
  mkdirSync(workspace, { recursive: true });
  await makeGitWorkspace(workspace);
  const seen: { server: { status: string; tools: string[] } | null } = { server: null };
  const cli = await observedClaude(await runCauseEffect(resolveClaudeCli()), (message) => {
    if (message.type !== "system" || message.subtype !== "init") return;
    const row = message.mcp_servers.find(({ name }) => name === SERVER_NAME);
    const tools = message.tools
      .filter((tool) => tool.startsWith(TOOL_PREFIX))
      .map((tool) => tool.slice(TOOL_PREFIX.length));
    seen.server = row ? { status: row.status, tools } : null;
  });
  const agent = startClaudeAgent(cli, {
    requestTimeoutMs: 120_000,
    userSetup: true,
    mcpServers: () => [server],
    stateDirectory: join(root, "state"),
  });
  const settled = () => seen.server !== null && SETTLED.has(seen.server.status);
  let error: string | null = null;
  try {
    const threadId = await agent.startThread({ cwd: workspace, model: MODEL, developerInstructions: "You are Ada." });
    const deadline = Date.now() + STATUS_DEADLINE_MS;
    while (!settled() && Date.now() < deadline) await agent.runTurn(threadId, MODEL, "Reply with OK.");
  } catch (cause) {
    error = cause instanceof Error ? cause.message : String(cause);
  } finally {
    await agent.stop();
  }
  return { ...(seen.server ?? { status: null, tools: [] }), error };
}

const root = await realpath(await mkdtemp(join(tmpdir(), "openbot-claude-mcp-working-directory-e2e-")));
const serverFolder = join(root, "server");
mkdirSync(serverFolder, { recursive: true });
await writeFile(join(serverFolder, "server.mjs"), SERVER_SOURCE);
await writeFile(join(serverFolder, "greeting.txt"), "Says hello from the working directory.\n");
const server = stdioServer(serverFolder);
const probe = await runCauseEffect(testMcpServer(server));
const chat = await claudeStatus(root, server);
await removeRun(root);
const passed =
  probe.error === null && probe.toolCount === 1 && chat.status === "connected" && chat.tools.includes("greet");
const result = { passed, cli: (await runCauseEffect(resolveClaudeCli())).version, probe, chat };
mkdirSync(OUT, { recursive: true });
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(result, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(result, null, 2)}\nReport: ${join(OUT, "report.json")}\n`);
process.exit(passed ? 0 : 1);
