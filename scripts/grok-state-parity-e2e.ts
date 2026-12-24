import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { createGrokAgentClient } from "../src/backend/grok-client";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/grok-state-parity-e2e");
const FAKE = join(OUT, "fake-grok.mjs");
const FAKE_MCP = join(OUT, "fake-mcp.mjs");
const DEADLINE_MS = 30_000;

const CONFIG_OPTIONS = [
  {
    id: "model",
    type: "select",
    category: "model",
    currentValue: "fake/model-1",
    options: [{ value: "fake/model-1", name: "Fake 1" }],
  },
  {
    id: "effort",
    type: "select",
    category: "thought_level",
    currentValue: "medium",
    options: [
      { value: "low", name: "Low" },
      { value: "medium", name: "Medium" },
    ],
  },
  {
    id: "verbosity",
    type: "select",
    category: "output",
    name: "Verbosity",
    currentValue: "low",
    options: [
      { value: "low", name: "Low" },
      { value: "high", name: "High" },
    ],
  },
];

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_GROK_LOG;",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  `let configOptions = ${JSON.stringify(CONFIG_OPTIONS)};`,
  "let pendingPrompt = null;",
  "let pendingCancel = null;",
  "const waiters = new Map();",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function waitResponse(id) { return new Promise((resolve) => waiters.set(id, resolve)); }",
  "function promptResult(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn', usage: { inputTokens: 3, outputTokens: 1 } } }); }",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', async (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) {",
  "    log({ dir: 'response', id: message.id ?? null, result: message.result ?? null });",
  "    const resolve = waiters.get(message.id);",
  "    if (resolve) { waiters.delete(message.id); resolve(message.result); }",
  "    return;",
  "  }",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method, id: message.id ?? null, params });",
  "  const sessionId = params.sessionId || 'sess-grok';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {} } }, authMethods: [{ id: 'cached_token', name: 'Cached' }], agentInfo: { name: 'fake-grok', version: '0.0.0' } } });",
  "  else if (message.method === 'authenticate') send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.method === 'session/new' || message.method === 'session/load')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-grok', configOptions } });",
  "  else if (message.method === 'session/set_config_option') {",
  "    configOptions = configOptions.map((option) => option.id === params.configId ? { ...option, currentValue: params.value } : option);",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions } });",
  "  } else if (message.method === '_x.ai/auth/info')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { email: 'grok@example.com' } });",
  "  else if (message.method === '_x.ai/billing')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { config: { currentPeriod: { start: '2026-12-01T00:00:00Z', end: '2027-01-01T00:00:00Z', type: 'monthly' }, monthlyLimit: { val: 1000 }, used: { val: 250 }, creditUsagePercent: 25 } } });",
  "  else if (message.method === '_x.ai/interject') {",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "    chunk(sessionId, 'steered');",
  "    if (pendingPrompt) { const pending = pendingPrompt; pendingPrompt = null; promptResult(pending); }",
  "  } else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('ask-hold')) {",
  "      send({ jsonrpc: '2.0', id: 77, method: '_x.ai/ask_user_question', params: { sessionId, questions: [{ question: 'Hold?', header: 'Confirm', options: [{ label: 'Yes' }, { label: 'No' }] }] } });",
  "      setTimeout(() => promptResult(message.id), 300);",
  "      await waitResponse(77);",
  "    } else if (text.includes('ask-me')) {",
  "      send({ jsonrpc: '2.0', id: 77, method: '_x.ai/ask_user_question', params: { sessionId, questions: [{ question: 'Continue?', header: 'Confirm', options: [{ label: 'Yes' }, { label: 'No' }] }] } });",
  "      await waitResponse(77);",
  "      chunk(sessionId, 'after-ask');",
  "      promptResult(message.id);",
  "    } else if (text.includes('plan-me')) {",
  "      send({ jsonrpc: '2.0', id: 78, method: '_x.ai/exit_plan_mode', params: { sessionId, planContent: 'Step 1' } });",
  "      await waitResponse(78);",
  "      chunk(sessionId, 'planned');",
  "      promptResult(message.id);",
  "    } else if (text.includes('elicit-me')) {",
  "      send({ jsonrpc: '2.0', id: 79, method: '_x.ai/mcp/elicit', params: { sessionId, serverName: 'srv', message: 'Need input' } });",
  "      await waitResponse(79);",
  "      chunk(sessionId, 'elicited');",
  "      promptResult(message.id);",
  "    } else if (text.includes('media-me')) {",
  "      send({ jsonrpc: '2.0', method: '_x.ai/session_notification', params: { sessionId, update: { sessionUpdate: 'retry_state', type: 'retrying', error_type: 'http', attempt: 1, max_retries: 3 } } });",
  "      send({ jsonrpc: '2.0', method: '_x.ai/session_notification', params: { sessionId, update: { sessionUpdate: 'auto_compact_started' } } });",
  "      update(sessionId, { sessionUpdate: 'tool_call', toolCallId: 'mg1', title: 'image_gen', kind: 'other', status: 'completed', rawInput: { prompt: 'a cat', aspect_ratio: '1:1' }, rawOutput: { type: 'ImageGen', path: '/tmp/cat.png' } });",
  "      send({ jsonrpc: '2.0', method: '_x.ai/session_notification', params: { sessionId, update: { sessionUpdate: 'auto_compact_completed' } } });",
  "      chunk(sessionId, 'made');",
  "      promptResult(message.id);",
  "    } else if (text.includes('steer-me')) {",
  "      pendingPrompt = message.id;",
  "      chunk(sessionId, 'before-steer');",
  "    } else if (text.includes('cancel-me')) {",
  "      pendingCancel = message.id;",
  "      chunk(sessionId, 'before-cancel');",
  "    } else if (text.includes('empty-me')) {",
  "      promptResult(message.id);",
  "    } else {",
  "      chunk(sessionId, 'hola');",
  "      promptResult(message.id);",
  "    }",
  "  } else if (message.method === 'session/cancel') {",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "    if (pendingCancel) { const pending = pendingCancel; pendingCancel = null; send({ jsonrpc: '2.0', id: pending, result: { stopReason: 'cancelled' } }); }",
  "  } else if (message.method === 'session/close')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.id !== undefined && message.id !== null)",
  "    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'method not found' } });",
  "});",
  "",
].join("\n");

const FAKE_MCP_SOURCE = [
  "#!/usr/bin/env node",
  "import { createInterface } from 'node:readline';",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  try {",
  "    const message = JSON.parse(line);",
  "    if (message.method === 'initialize' && message.id !== undefined)",
  "      process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'fake-mcp', version: '0' } } }) + '\\n');",
  "    else if (message.method === 'tools/list' && message.id !== undefined)",
  "      process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: message.id, result: { tools: [] } }) + '\\n');",
  "    else if (message.id !== undefined)",
  "      process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: message.id, result: {} }) + '\\n');",
  "  } catch {}",
  "});",
  "",
].join("\n");

interface Scenario {
  label: string;
  notices: string[];
  modelsCount: number;
  account: unknown;
  rateLimits: unknown;
  settingsCount: number;
  settingsAfterSet: string;
  notifications: string[];
  askQuestion: unknown;
  planQuestion: unknown;
  completedStatuses: string[];
  logSummary: string[];
}

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
}

async function waitLogContains(logPath: string, needle: string, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (Date.now() < deadline) {
    try {
      const content = await readFile(logPath, "utf8");
      if (content.includes(needle)) return;
    } catch {}
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
  throw new Error(`Timed out waiting for ${label}.`);
}

function itemText(item: unknown): string {
  if (!isRecord(item)) return "";
  if (typeof item.text === "string") return item.text;
  if (Array.isArray(item.content)) {
    return item.content.map((part) => (isRecord(part) && typeof part.text === "string" ? part.text : "")).join("");
  }
  return "";
}

function stableStringify(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => stableStringify(entry)).join(",")}]`;
  if (isRecord(value))
    return `{${Object.keys(value)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${stableStringify(value[key])}`)
      .join(",")}}`;
  return JSON.stringify(value) ?? "null";
}

async function runScenario(
  label: string,
  makeClient: (logPath: string) => AgentClient,
  logPath: string,
): Promise<Scenario> {
  const notifications: string[] = [];
  const notices: string[] = [];
  const completedStatuses: string[] = [];
  let askQuestion: unknown = null;
  let planQuestion: unknown = null;
  const client = makeClient(logPath);
  client.on("notification", (notification) => {
    const params = isRecord(notification.params) ? notification.params : {};
    if (notification.method === "turn/completed") {
      completedStatuses.push(getString(getRecord(params, "turn"), "status") ?? "");
    }
    if (notification.method === "item/started" || notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      notifications.push(
        `${notification.method}:${getString(item, "type") ?? "?"}:${itemText(item)}:${getString(item, "tool") ?? item.saved_path ?? ""}:${getString(item, "status") ?? ""}`,
      );
    } else if (notification.method === "item/agentMessage/delta") {
      notifications.push(`delta:${isString(params.delta) ? params.delta : ""}`);
    } else if (notification.method === "error") {
      notifications.push(
        `error:${getString(params, "message") ?? getString(getRecord(params, "error"), "message") ?? ""}:${getString(params, "causeCode") ?? ""}`,
      );
    } else if (notification.method === "openbot/sessionSettings/updated") {
      const options = getArray(params, "options").filter(isRecord);
      const verbosity = options.find((option) => option.id === "verbosity");
      notifications.push(
        `settings:${options.length}:${isString(verbosity?.currentValue) ? verbosity.currentValue : ""}`,
      );
    } else if (notification.method === "openbot/context-compaction") {
      notices.push(`compaction:${getString(params, "status") ?? ""}`);
    } else if (notification.method === "openbot/turn-progress") {
      notices.push(`progress:${getString(params, "detail") ?? ""}`);
    } else if (notification.method === "openbot/usage") {
      notifications.push("usage");
    } else if (notification.method === "thread/tokenUsage/updated") {
      notifications.push("tokenUsage");
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    }
  });
  client.on("request", (request) => {
    const params = isRecord(request.params) ? request.params : {};
    if (request.method === "item/tool/requestUserInput") {
      const questions = getArray(params, "questions").filter(isRecord);
      const first = questions[0] ?? {};
      const questionText = getString(first, "question") ?? "";
      const options = getArray(first, "options")
        .filter(isRecord)
        .map((option) => getString(option, "label") ?? "");
      const sourceMethod = getString(params, "sourceMethod") ?? "";
      if (sourceMethod.includes("exit_plan_mode")) planQuestion = { question: questionText, options };
      else askQuestion = { question: questionText, options };
      const answer = options[0] ?? "";
      const questionId = getString(first, "id") ?? "question-0";
      const respond = () => client.respond(request.id, { answers: { [questionId]: { answers: [answer] } } });
      if (questionText.includes("Hold?")) setTimeout(respond, 800);
      else respond();
    } else if (request.method === "mcpServer/elicitation/request") {
      client.respond(request.id, { action: "accept", content: { code: "1234" } });
    } else if (request.method === "item/permissions/requestApproval" || request.method.includes("requestApproval")) {
      client.respond(request.id, { decision: "accept" });
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const account = await request("account/read", {});
    const rateLimits = await request("account/rateLimits/read", {});
    const models = await request("model/list", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    let settingsCount = -1;
    let settingsAfterSet = "";
    if (client.readSessionSettings) {
      const snapshot = await runCauseEffect(client.readSessionSettings(threadId));
      settingsCount = snapshot.options.length;
    }
    if (client.setSessionSetting) {
      const snapshot = await runCauseEffect(client.setSessionSetting(threadId, "verbosity", "high"));
      settingsAfterSet = String(snapshot.options.find((option) => option.id === "verbosity")?.currentValue ?? "");
    }
    const turn = (turnId: string, text: string) =>
      request("turn/start", { threadId, clientTurnId: turnId, input: [{ type: "text", text }] });
    const waitCompleted = (count: number) => waitFor(() => completedStatuses.length >= count, `${label} turn ${count}`);
    await turn("turn-ask", "ask-me");
    await waitCompleted(1);
    await turn("turn-plan", "plan-me");
    await waitCompleted(2);
    await turn("turn-elicit", "elicit-me");
    await waitCompleted(3);
    await turn("turn-media", "media-me");
    await waitCompleted(4);
    await turn("turn-steer", "steer-me");
    await waitLogContains(logPath, "steer-me", `${label} steer prompt`);
    await request("turn/steer", {
      threadId,
      expectedTurnId: "turn-steer",
      clientUserMessageId: "msg-steer-1",
      input: [{ type: "text", text: "more" }],
    });
    await waitCompleted(5);
    await turn("turn-hold", "ask-hold");
    await waitLogContains(logPath, "ask-hold", `${label} hold prompt`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 500));
    assert.equal(completedStatuses.length, 5, `${label} hold turn waits for the answer`);
    await waitCompleted(6);
    await turn("turn-empty", "empty-me");
    await waitCompleted(7);
    await turn("turn-cancel", "cancel-me");
    await waitLogContains(logPath, "cancel-me", `${label} cancel prompt`);
    await request("turn/interrupt", { threadId, turnId: "turn-cancel" });
    await waitCompleted(8);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const logSummary: string[] = [];
    for (const line of logLines) {
      const parsed = JSON.parse(line);
      const entry = isRecord(parsed) ? parsed : {};
      if (entry.dir === "response" && (entry.id === 77 || entry.id === 78 || entry.id === 79)) {
        logSummary.push(`reply-${String(entry.id)}:${stableStringify(entry.result ?? null)}`);
        continue;
      }
      if (entry.dir !== "request" || !isString(entry.method)) continue;
      const params = isRecord(entry.params) ? entry.params : {};
      if (entry.method === "authenticate") logSummary.push(`auth:${getString(params, "methodId") ?? ""}`);
      else if (entry.method === "session/new") {
        const servers = getArray(params, "mcpServers")
          .filter(isRecord)
          .map((server) => ({
            name: getString(server, "name") ?? "",
            type: getString(server, "type") ?? "stdio",
            http: isString(server.url) && server.url.startsWith("http"),
            auth:
              Array.isArray(server.headers) && server.headers.some((h) => isRecord(h) && h.name === "Authorization"),
          }));
        logSummary.push(`new:${JSON.stringify(servers)}`);
      } else if (entry.method === "_x.ai/auth/info") logSummary.push("account-info");
      else if (entry.method === "_x.ai/billing") logSummary.push("billing");
      else if (entry.method === "_x.ai/interject")
        logSummary.push(`interject:${getString(params, "text") ?? ""}:${getString(params, "interjectionId") ?? ""}`);
      else if (entry.method === "session/set_config_option")
        logSummary.push(`set:${getString(params, "configId") ?? ""}=${String(params.value ?? "")}`);
    }
    const filteredLog = logSummary.filter((entry) => entry !== "new:[]" && !entry.startsWith("set:model="));
    return {
      label,
      notices: [...notices].sort(),
      modelsCount: getArray(models, "data").length,
      account: getRecord(account, "account"),
      rateLimits: getRecord(rateLimits, "rateLimits"),
      settingsCount,
      settingsAfterSet,
      notifications,
      askQuestion,
      planQuestion,
      completedStatuses,
      logSummary: filteredLog,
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
  await writeFile(FAKE_MCP, FAKE_MCP_SOURCE);
  await chmod(FAKE_MCP, 0o755);
  const rustLog = join(OUT, "rust-log.jsonl");
  await writeFile(rustLog, "");
  const cli = { executable: FAKE, version: "0.0.0-e2e", source: "system" as const };
  const makeArgs = (logPath: string) =>
    [
      cli,
      30_000,
      false,
      () => [
        {
          id: "fake-srv",
          name: "fake-srv",
          transport: "stdio" as const,
          enabled: true,
          command: FAKE_MCP,
          args: [],
          env: [],
          envPassthrough: [],
          workingDirectory: "",
          url: "",
          headers: [],
        },
      ],
      undefined,
      undefined,
      undefined,
      undefined,
      () => ({ FAKE_GROK_LOG: logPath }),
    ] as const;
  const rust = await runScenario("rust", (logPath) => createGrokAgentClient(...makeArgs(logPath)), rustLog);
  await assertRecordedAnswer("grok", rust);
  const report = { ok: true, rust };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, notifications: rust.notifications })}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
