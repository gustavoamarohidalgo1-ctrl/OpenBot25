import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { DynamicToolNamespace } from "../src/backend/local-mcp-bridge";
import {
  decodeRecordResponse,
  getArray,
  getRecord,
  getString,
  isRecord,
  type ThreadItem,
} from "../src/backend/protocol";
import type {
  ProviderHistoryConsumer,
  ProviderHistoryFragment,
  ProviderHistoryRequest,
} from "../src/backend/provider-history";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/acp-state-parity-e2e");
const FAKE = join(OUT, "fake-acp.mjs");
const DEADLINE_MS = 20_000;
const namespace: DynamicToolNamespace = {
  type: "namespace",
  name: "openbot",
  tools: [{ type: "function", name: "whoami", inputSchema: { type: "object", properties: {} } }],
};

const CONFIG_OPTIONS = `[ { id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }, { value: 'fake-2', name: 'Fake 2' }] }, { id: 'effort', type: 'select', category: 'thought_level', currentValue: 'medium', options: [{ value: 'low', name: 'Low' }, { value: 'high', name: 'High' }, { value: 'medium', name: 'Medium' }] } ]`;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "import { Client } from '@modelcontextprotocol/sdk/client/index.js';",
  "import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';",
  "const LOG = process.env.FAKE_ACP_LOG;",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "let pendingPrompt = null;",
  "let pendingCancelPrompt = null;",
  "let openbot;",
  "let firstPrompt = true;",
  "async function whoami(sessionId) {",
  "  const url = new URL(openbot.url);",
  "  if (url.protocol !== 'http:' || url.hostname !== '127.0.0.1') return false;",
  "  const headers = Object.fromEntries(openbot.headers.map(({ name, value }) => [name, value]));",
  "  const client = new Client({ name: 'fake-acp', version: '0.0.0' });",
  "  try {",
  "    await client.connect(new StreamableHTTPClientTransport(url, { requestInit: { headers, redirect: 'error' } }));",
  "    const reply = await client.callTool({ name: 'whoami', arguments: {}, _meta: { 'ai.opencode/sessionID': sessionId } });",
  "    return !reply.isError && reply.content[0]?.text === sessionId;",
  "  } finally {",
  "    await client.close();",
  "  }",
  "}",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function replay(sessionId) {",
  "  update(sessionId, { sessionUpdate: 'user_message_chunk', messageId: 'u1', content: { type: 'text', text: 'hola' } });",
  "  update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text: 'ho' } });",
  "  update(sessionId, { sessionUpdate: 'tool_call', toolCallId: 'tc1', title: 'Run ls', kind: 'execute', status: 'completed', rawInput: { command: 'ls' }, rawOutput: { exitCode: 0 }, content: [{ type: 'terminal', content: 'file.txt' }] });",
  "  update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text: 'la' } });",
  "}",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', async (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) {",
  "    log({ dir: 'response', id: message.id ?? null, result: message.result ?? null });",
  "    if (message.id === 77 && pendingPrompt?.checkDenial) {",
  "      send({ jsonrpc: '2.0', id: 78, method: 'session/request_permission', params: { sessionId: pendingPrompt.sessionId, toolCall: { toolCallId: 'tc2', title: 'Run pwd', kind: 'execute', status: 'pending', rawInput: { command: 'pwd' } }, options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }] } });",
  "      return;",
  "    }",
  "    if ((message.id === 77 || message.id === 78) && pendingPrompt) {",
  "      const turn = pendingPrompt;",
  "      pendingPrompt = null;",
  "      update(turn.sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text: 'ho' } });",
  "      update(turn.sessionId, { sessionUpdate: 'tool_call', toolCallId: 'tc1', title: 'Run ls', kind: 'execute', status: 'pending', rawInput: { command: 'ls' } });",
  "      update(turn.sessionId, { sessionUpdate: 'tool_call_update', toolCallId: 'tc1', status: 'completed', rawOutput: { exitCode: 0 }, content: [{ type: 'terminal', content: 'file.txt' }] });",
  "      update(turn.sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text: 'la' } });",
  "      send({ jsonrpc: '2.0', id: turn.id, result: { stopReason: 'end_turn' } });",
  "    }",
  "    return;",
  "  }",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method, id: message.id ?? null });",
  `  const configOptions = ${CONFIG_OPTIONS};`,
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, promptCapabilities: { image: true }, sessionCapabilities: { close: {} } }, authMethods: [], agentInfo: { name: 'fake-acp', version: '0.0.0' } } });",
  "  else if (message.method === 'session/new') {",
  "    openbot = params.mcpServers?.find((server) => server.name === 'openbot') ?? openbot;",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-e2e', configOptions } });",
  "  } else if (message.method === 'session/load') {",
  "    replay(params.sessionId);",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: params.sessionId, configOptions } });",
  "  } else if (message.method === 'session/set_config_option')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions } });",
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('cancel-me')) { pendingCancelPrompt = { id: message.id, sessionId: params.sessionId }; }",
  "    else {",
  "      const checkDenial = firstPrompt;",
  "      if (firstPrompt) {",
  "        firstPrompt = false;",
  "        const matched = await whoami(params.sessionId).catch(() => false);",
  "        log({ dir: 'whoami', matched });",
  "        if (!matched) {",
  "          send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: 'Local whoami failed.' } });",
  "          return;",
  "        }",
  "      }",
  "      pendingPrompt = { id: message.id, sessionId: params.sessionId, checkDenial };",
  "      send({ jsonrpc: '2.0', id: 77, method: 'session/request_permission', params: { sessionId: params.sessionId, toolCall: { toolCallId: 'tc1', title: 'Run ls', kind: 'execute', status: 'pending', rawInput: { command: 'ls' } }, options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }] } });",
  "    }",
  "  } else if (message.method === 'session/cancel') {",
  "    if (pendingCancelPrompt) { const pending = pendingCancelPrompt; pendingCancelPrompt = null; send({ jsonrpc: '2.0', id: pending.id, result: { stopReason: 'cancelled' } }); }",
  "  } else if (message.method === 'session/close')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.id !== undefined)",
  "    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'method not found' } });",
  "});",
  "",
].join("\n");

interface Scenario {
  label: string;
  threadId: string;
  toolCalls: { namespace: string | null; tool: string | null; threadId: string | null }[];
  models: unknown;
  notifications: string[];
  approval: unknown;
  permissionResults: unknown[];
  steerError: string;
  readTurns: unknown;
  history: unknown;
  promptCount: number;
  cancelSeen: boolean;
  stored: unknown;
  fittedSeen: boolean;
}

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
}

function itemText(item: unknown): string {
  if (!isRecord(item)) return "";
  if (typeof item.text === "string") return item.text;
  if (Array.isArray(item.content)) {
    return item.content.map((part) => (isRecord(part) && typeof part.text === "string" ? part.text : "")).join("");
  }
  return "";
}

interface NormalizedItem {
  type: string;
  text: string;
}

function normalizeItems(items: unknown): NormalizedItem[] {
  if (!Array.isArray(items)) return [];
  return items
    .map((item) => ({
      type: isRecord(item) && isString(item.type) ? item.type : "?",
      text: itemText(item),
    }))
    .sort((a, b) => `${a.type}:${a.text}`.localeCompare(`${b.type}:${b.text}`));
}

interface StoredFragment {
  threadId: string;
  turnId: string;
  status?: string;
  items: ThreadItem[];
}

async function runScenario(
  label: string,
  makeClient: (logPath: string, store: StoredFragment[], stats: { fitCalls: number }) => AgentClient,
  logPath: string,
  store: StoredFragment[],
  stats: { fitCalls: number },
): Promise<Scenario> {
  const notifications: string[] = [];
  const toolCalls: Scenario["toolCalls"] = [];
  let approval: unknown = null;
  let completedCount = 0;
  const client = makeClient(logPath, store, stats);
  client.on("notification", (notification) => {
    const params = notification.params;
    if (notification.method === "turn/started" || notification.method === "turn/completed") {
      const turn = isRecord(params) ? getRecord(params, "turn") : {};
      notifications.push(`${notification.method}:${getString(turn, "status") ?? ""}`);
      if (notification.method === "turn/completed") completedCount += 1;
    } else if (notification.method === "item/started" || notification.method === "item/completed") {
      const item = isRecord(params) ? params.item : null;
      notifications.push(
        `${notification.method}:${isRecord(item) && isString(item.type) ? item.type : "?"}:${itemText(item)}`,
      );
    } else if (notification.method === "item/agentMessage/delta") {
      notifications.push(`${notification.method}:${isRecord(params) && isString(params.delta) ? params.delta : ""}`);
    } else if (notification.method === "thread/tokenUsage/updated") {
      notifications.push(notification.method);
    } else if (notification.method === "error") {
      notifications.push(notification.method);
    }
  });
  client.on("request", (request) => {
    if (request.method === "item/tool/call") {
      const params = isRecord(request.params) ? request.params : {};
      const threadId = getString(params, "threadId") ?? null;
      toolCalls.push({
        namespace: getString(params, "namespace") ?? null,
        tool: getString(params, "tool") ?? null,
        threadId,
      });
      client.respond(request.id, { success: true, contentItems: [{ type: "inputText", text: threadId ?? "" }] });
    } else if (request.method === "item/commandExecution/requestApproval") {
      if (isRecord(request.params) && request.params.reason === "Run pwd") {
        client.respond(request.id, { decision: "decline" });
        return;
      }
      approval = {
        command: isRecord(request.params) ? request.params.command : null,
        reason: isRecord(request.params) ? request.params.reason : null,
      };
      client.respond(request.id, { decision: "accept" });
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const started = await request("thread/start", {
      cwd: OUT,
      developerInstructions: "Be brief.",
      dynamicTools: [namespace],
      model: "default",
    });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId);
    const models = await request("model/list", {});
    await request("turn/start", { threadId, input: [{ type: "text", text: "hola" }] });
    await waitFor(() => completedCount >= 1, `${label} first turn`);
    assert.deepEqual(toolCalls, [{ namespace: "openbot", tool: "whoami", threadId }], `${label} tool session`);
    const firstLog = (await readFile(logPath, "utf8")).trim().split("\n");
    assert.ok(firstLog.includes(JSON.stringify({ dir: "whoami", matched: true })), `${label} whoami response`);
    assert.deepEqual(approval, { command: '{"command":"ls"}', reason: "Run ls" }, `${label} command approval`);
    await request("turn/start", {
      threadId,
      input: [
        { type: "localImage", path: join(OUT, "big.png") },
        { type: "text", text: "snap" },
      ],
    });
    await waitFor(() => completedCount >= 2, `${label} snap turn`);
    let steerError = "";
    try {
      await request("turn/steer", { threadId, input: [{ type: "text", text: "more" }] });
    } catch (error) {
      steerError = error instanceof Error ? error.message : String(error);
      if (isRecord(error) && error.cause instanceof Error) steerError = error.cause.message;
    }
    const read = await request("thread/read", { threadId, includeTurns: true, cwd: OUT });
    const threadRecord = getRecord(read, "thread") ?? {};
    const readTurns = (Array.isArray(threadRecord.turns) ? threadRecord.turns : []).map((turn) => {
      const record = isRecord(turn) ? turn : {};
      return { status: typeof record.status === "string" ? record.status : null, items: normalizeItems(record.items) };
    });
    const history: unknown[] = [];
    if (client.readHistory) {
      await runCauseEffect(
        client.readHistory({ threadId, cwd: OUT, items: "full" }, (fragment) =>
          Effect.sync(() => {
            history.push({ status: fragment.status ?? null, items: normalizeItems(fragment.items) });
            return true;
          }),
        ),
      );
    }
    const second = await request("turn/start", {
      threadId,
      input: [{ type: "text", text: "cancel-me" }],
    }).catch((error: unknown) => {
      throw error;
    });
    const secondTurnId = getString(getRecord(second, "turn"), "id") ?? "";
    {
      const deadline = Date.now() + DEADLINE_MS;
      let logged = false;
      while (!logged && Date.now() < deadline) {
        try {
          const content = await readFile(logPath, "utf8");
          logged = content.split("\n").filter((line) => line.includes("session/prompt")).length >= 2;
        } catch {}
        if (!logged) await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
      }
      assert.ok(logged, `${label} second prompt logged`);
    }
    await request("turn/interrupt", { threadId, turnId: secondTurnId });
    await waitFor(() => completedCount >= 3, `${label} cancelled turn`);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const entries = logLines.map((line) => JSON.parse(line)).filter(isRecord);
    const permissionResults = entries.filter((entry) => entry.dir === "response").map((entry) => entry.result);
    assert.deepEqual(
      permissionResults,
      ["allow", "deny", "allow"].map((optionId) => ({ outcome: { outcome: "selected", optionId } })),
      `${label} permission decisions`,
    );
    const methods = entries
      .filter((entry) => entry.dir === "request")
      .map((entry) => (isString(entry.method) ? entry.method : "?"));
    return {
      label,
      threadId,
      toolCalls,
      models: getRecord(models, "data"),
      notifications,
      approval,
      permissionResults,
      steerError,
      readTurns,
      history: [...history].sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b))),
      promptCount: methods.filter((method) => method === "session/prompt").length,
      cancelSeen: methods.includes("session/cancel"),
      stored: store
        .map((fragment) => ({ status: fragment.status ?? null, items: normalizeItems(fragment.items) }))
        .sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b))),
      fittedSeen: stats.fitCalls > 0,
    };
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  if (process.platform === "win32") {
    const report = { ok: true, skipped: "win32 fake executable needs a shell wrapper" };
    await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(report)}\n`);
    return;
  }
  await writeFile(FAKE, FAKE_SOURCE);
  await chmod(FAKE, 0o755);
  const rustLog = join(OUT, "rust-log.jsonl");
  await writeFile(rustLog, "");
  const cli = { executable: FAKE, version: "0.0.0-e2e", source: "system" as const };
  await writeFile(join(OUT, "big.png"), Buffer.alloc(1_100_000, 7));
  const makeOptions = (logPath: string, store: StoredFragment[], stats: { fitCalls: number }) => ({
    provider: "opencode" as const,
    flavor: {},
    argv: ["acp"],
    env: { FAKE_ACP_LOG: logPath },
    label: "FakeACP",
    signInMessage: "Sign in to FakeACP.",
    fitImage: () => {
      stats.fitCalls += 1;
      return {
        dataUrl: `data:image/png;base64,${Buffer.from([9, 9, 9]).toString("base64")}`,
        width: 1,
        height: 1,
        sourceWidth: 1,
        sourceHeight: 1,
      };
    },
    history: {
      read: Effect.fn("FakeHistory.read")(function* (
        request: ProviderHistoryRequest,
        consume: ProviderHistoryConsumer,
      ) {
        for (const fragment of store.filter((entry) => entry.threadId === request.threadId)) {
          const delivered = yield* consume({
            turnId: fragment.turnId,
            ...(fragment.status === undefined ? {} : { status: fragment.status }),
            items: request.items === "none" ? [] : fragment.items,
            complete: true,
          });
          if (!delivered) break;
        }
      }),
      complete: () => Effect.succeed(store.length > 0),
      append: (threadId: string, fragment: ProviderHistoryFragment) =>
        Effect.sync(() => {
          store.push({ threadId, turnId: fragment.turnId, status: fragment.status, items: fragment.items });
        }),
    },
  });
  const rustStore: StoredFragment[] = [];
  const rustStats = { fitCalls: 0 };
  const rust = await runScenario(
    "rust",
    (logPath, store, stats) => createAcpAgentClient(cli, 30_000, makeOptions(logPath, store, stats)),
    rustLog,
    rustStore,
    rustStats,
  );
  await assertRecordedAnswer("acp", rust);
  assert.ok(rust.fittedSeen, "fitted image reaches the fake agent");
  const expectedItems = [
    { type: "agentMessage", text: "ho" },
    { type: "agentMessage", text: "la" },
    { type: "toolCall", text: "" },
    { type: "userMessage", text: "hola" },
  ];
  const storedList = Array.isArray(rust.stored) ? rust.stored.filter(isRecord) : [];
  const holaStored = storedList.find((fragment) =>
    getArray(fragment, "items")
      .filter(isRecord)
      .some((item) => item.type === "agentMessage" && item.text === "ho"),
  );
  assert.deepEqual(
    holaStored ? normalizeItems(getArray(holaStored, "items")) : undefined,
    expectedItems.filter((item) => item.type !== "userMessage"),
  );
  const report = { ok: true, rust };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(
    `${JSON.stringify({ ok: true, notifications: rust.notifications })}\n`,
  );
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
