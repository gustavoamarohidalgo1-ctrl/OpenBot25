import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  CallToolResultSchema,
  isJSONRPCErrorResponse,
  isJSONRPCResultResponse,
  type JSONRPCErrorResponse,
  type JSONRPCResultResponse,
  LATEST_PROTOCOL_VERSION,
} from "@modelcontextprotocol/sdk/types.js";
import { sourceText } from "@openbot/i18n/source";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { boundedError } from "../src/backend/mcp-probe";
import { type RelayedMcpToolOutcome, startStdioMcpRelay } from "../src/backend/mcp-stdio-relay";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mcp-stdio-relay-native-e2e");

function libraryFile():
  | "openbot_mcp_stdio_relay.dll"
  | "libopenbot_mcp_stdio_relay.dylib"
  | "libopenbot_mcp_stdio_relay.so" {
  if (process.platform === "win32") return "openbot_mcp_stdio_relay.dll";
  if (process.platform === "darwin") return "libopenbot_mcp_stdio_relay.dylib";
  return "libopenbot_mcp_stdio_relay.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: RelayedMcpToolOutcome | null | undefined } | { readonly error: string };

function outcome(run: () => RelayedMcpToolOutcome | null | undefined): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function oracle(answer: JSONRPCResultResponse | JSONRPCErrorResponse | null): RelayedMcpToolOutcome {
  if (answer === null) return { error: sourceText("error.backend.mcpServerStoppedDuringCall") };
  if (!isJSONRPCResultResponse(answer)) return { error: boundedError(answer.error.message) };
  const decoded = CallToolResultSchema.safeParse(answer.result);
  return decoded.success ? { result: decoded.data } : { error: boundedError(decoded.error.message) };
}

function asAnswer(value: unknown): JSONRPCResultResponse | JSONRPCErrorResponse | null {
  return isJSONRPCResultResponse(value) || isJSONRPCErrorResponse(value) ? value : null;
}

const CASES: readonly {
  readonly name: string;
  readonly answer: JSONRPCResultResponse | JSONRPCErrorResponse | null;
}[] = [
  { name: "null-answer", answer: null },
  {
    name: "error-response",
    answer: { jsonrpc: "2.0", id: 1, error: { code: -32000, message: "server boom" } },
  },
  {
    name: "valid-result",
    answer: {
      jsonrpc: "2.0",
      id: 2,
      result: { content: [{ type: "text", text: "hello" }] },
    },
  },
  {
    name: "empty-result-default-content",
    answer: { jsonrpc: "2.0", id: 3, result: {} },
  },
  {
    name: "invalid-result-content",
    answer: asAnswer({ jsonrpc: "2.0", id: 4, result: { content: "nope" } }),
  },
  {
    name: "invalid-result-block",
    answer: asAnswer({
      jsonrpc: "2.0",
      id: 5,
      result: { content: [{ type: "text", text: 42 }] },
    }),
  },
];

const SERVER = `
const answers = JSON.parse(process.argv[2]);
let buffer = "";
const send = (message) => process.stdout.write(JSON.stringify(message) + "\\n");
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  buffer += chunk;
  for (let end = buffer.indexOf("\\n"); end >= 0; end = buffer.indexOf("\\n")) {
    const message = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    if (message.method === "initialize") {
      send({ jsonrpc: "2.0", id: message.id, result: { protocolVersion: message.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "outcomes", version: "1" } } });
    } else if (message.method === "tools/call") {
      const answer = answers[message.params.name];
      if (answer === null) process.exit(0);
      else if (answer) send({ ...answer, id: message.id });
      else send({ jsonrpc: "2.0", id: message.id, result: { content: [] } });
    }
  }
});
`;

async function waitForServer(call: () => Promise<RelayedMcpToolOutcome | null>): Promise<void> {
  const deadline = Date.now() + 10_000;
  while ((await call()) === null) {
    if (Date.now() > deadline) throw new Error("The relayed server did not start.");
    await new Promise((done) => setTimeout(done, 20));
  }
}

async function compareAll(): Promise<void> {
  const root = await mkdtemp(join(tmpdir(), "openbot-mcp-stdio-relay-native-"));
  try {
    const program = join(root, "server.cjs");
    await writeFile(program, SERVER);
    const relay = await runCauseEffect(
      startStdioMcpRelay({
        command: process.execPath,
        args: [program, JSON.stringify(Object.fromEntries(CASES.map((entry) => [entry.name, entry.answer])))],
        env: Object.fromEntries(
          Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined),
        ),
        cwd: root,
      }),
    );
    try {
      const headers = {
        authorization: `Bearer ${relay.token}`,
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
      };
      const opened = await fetch(relay.url, {
        method: "POST",
        headers,
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: 1,
          method: "initialize",
          params: {
            protocolVersion: LATEST_PROTOCOL_VERSION,
            capabilities: {},
            clientInfo: { name: "outcomes", version: "1" },
          },
        }),
      });
      assert.match(await opened.text(), /"serverInfo"/u);
      const initialized = await fetch(relay.url, {
        method: "POST",
        headers: { ...headers, "mcp-session-id": opened.headers.get("mcp-session-id") ?? "" },
        body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }),
      });
      assert.ok(initialized.ok);
      await waitForServer(() => runCauseEffect(relay.callTool("ready", {})));
      const ordered = [...CASES].sort((left, right) => Number(left.answer === null) - Number(right.answer === null));
      for (const entry of ordered) {
        const native = await runCauseEffect(relay.callTool(entry.name, {}));
        let pass = true;
        try {
          assert.deepStrictEqual({ value: native }, outcome(() => oracle(entry.answer)));
        } catch {
          pass = false;
        }
        results.push({ name: entry.name, pass });
      }
    } finally {
      await runCauseEffect(relay.close());
    }
  } finally {
    await rm(root, { recursive: true, force: true });
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MCP_STDIO_RELAY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `mcp stdio relay library not found at ${libraryPath}`);

  await compareAll();
  assert.strictEqual(results.length, CASES.length);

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
