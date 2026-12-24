import assert from "node:assert/strict";
import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { COPILOT_ACP_FLAVOR } from "../src/backend/acp-flavor";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/copilot-state-parity-e2e");
const FAKE = join(OUT, "fake-copilot.mjs");
const DEADLINE_MS = 25_000;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_COPILOT_LOG;",
  "const MODE = process.env.FAKE_COPILOT_MODE || 'normal';",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text, messageId = 'a1') { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId, content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn', usage: { inputTokens: 3, outputTokens: 1 } } }); }",
  "function copilotEvent(sessionId, type, data) { send({ jsonrpc: '2.0', method: 'github.com/copilot/sessionEvent', params: { sessionId, type, data } }); }",
  "function configOptions() {",
  "  return [",
  "    { id: 'model', type: 'select', category: 'model', name: 'Model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }, { value: 'fake-2', name: 'Fake 2' }] },",
  "    { id: 'effort', type: 'select', category: 'thought_level', name: 'Effort', currentValue: 'medium', options: [{ value: 'low', name: 'Low' }, { value: 'medium', name: 'Medium' }] },",
  "  ];",
  "}",
  "let counter = 0;",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) { log({ dir: 'response', id: message.id ?? null }); return; }",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method, id: message.id ?? null, params });",
  "  const sessionId = params.sessionId || 'sess-copilot-0';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {} } }, authMethods: [], agentInfo: { name: 'fake-copilot', version: '0.0.0' } } });",
  "  else if (message.method === 'session/new') {",
  "    if (MODE === 'refused')",
  "      send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: 'internal error', data: { message: 'not authorized to use this Copilot feature' } } });",
  "    else {",
  "      counter += 1;",
  "      send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-copilot-' + counter, configOptions: configOptions() } });",
  "    }",
  "  }",
  "  else if (message.method === 'session/load' || message.method === 'session/resume') {",
  "    if (params.sessionId === 'sess-lost')",
  "      send({ jsonrpc: '2.0', id: message.id, error: { code: -32002, message: 'not found', data: { sessionId: 'sess-lost' } } });",
  "    else send({ jsonrpc: '2.0', id: message.id, result: { sessionId: params.sessionId, configOptions: configOptions() } });",
  "  }",
  "  else if (message.method === 'session/set_config_option')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: configOptions() } });",
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('plan-chunk-me')) {",
  "      chunk(sessionId, 'Add a payment method to continue');",
  "      done(message.id);",
  "    } else if (text.includes('quota-error-me')) {",
  "      send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: 'Error: You have exceeded your monthly quota for this client', data: {} } });",
  "    } else if (text.includes('incomplete-me')) {",
  "      send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: 'missing_finish_reason: stream ended', data: {} } });",
  "    } else if (text.includes('thinking-me')) {",
  "      send({ jsonrpc: '2.0', id: message.id, error: { code: -32603, message: '\"thinking.type.enabled\" is not supported for this model', data: {} } });",
  "    } else if (text.includes('session-error-me')) {",
  "      copilotEvent(sessionId, 'session.error', { message: 'boom happened' });",
  "      chunk(sessionId, 'Error: boom happened');",
  "      chunk(sessionId, 'after', 'a2');",
  "      done(message.id);",
  "    } else if (text.includes('session-error-end-me')) {",
  "      copilotEvent(sessionId, 'session.error', { message: 'boom ended' });",
  "      chunk(sessionId, 'Error: boom ended');",
  "      done(message.id);",
  "    } else if (text.includes('session-info-me')) {",
  "      copilotEvent(sessionId, 'session.info', { infoType: 'model_retry', message: 'retrying the model' });",
  "      chunk(sessionId, 'Info: retrying the model');",
  "      chunk(sessionId, 'recovered', 'a2');",
  "      done(message.id);",
  "    } else {",
  "      chunk(sessionId, 'hola');",
  "      done(message.id);",
  "    }",
  "  } else if (message.method === 'session/close' || message.method === 'session/cancel' || message.method === 'authenticate')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.id !== undefined && message.id !== null)",
  "    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'method not found' } });",
  "});",
  "",
].join("\n");

interface Scenario {
  label: string;
  modelsCount: number;
  notifications: string[];
  completedStatuses: string[];
  resumeError: string;
  readLost: string;
  compactsItself: boolean | null;
  initializeRefused: string;
}

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
}

function errorText(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  const parts: string[] = [];
  let current: unknown = error;
  for (let depth = 0; depth < 2 && current instanceof Error; depth += 1) {
    const code = "code" in current && typeof current.code === "number" ? `:${current.code}` : "";
    parts.push(`${current.name}:${current.message}${code}`);
    current = current.cause;
  }
  return parts.join(" <- ");
}

async function capture(promise: Promise<unknown>): Promise<string> {
  try {
    const value = await promise;
    const record = isRecord(value) ? value : {};
    const thread = getRecord(record, "thread");
    return `ok:${thread ? (getString(thread, "id") ?? "") : ""}`;
  } catch (error) {
    return errorText(error);
  }
}

async function runInitializeMode(
  makeClient: (logPath: string, mode: string) => AgentClient,
  mode: string,
  logPath: string,
): Promise<string> {
  const client = makeClient(logPath, mode);
  try {
    client.start();
    return await capture(runCauseEffect(client.request("initialize", {}, decodeRecordResponse)));
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
}

async function runScenario(
  label: string,
  makeClient: (logPath: string, mode: string) => AgentClient,
  logPath: string,
): Promise<Scenario> {
  const notifications: string[] = [];
  const completedStatuses: string[] = [];
  const client = makeClient(logPath, "normal");
  client.on("notification", (notification) => {
    const params = isRecord(notification.params) ? notification.params : {};
    if (notification.method === "turn/completed") {
      completedStatuses.push(getString(getRecord(params, "turn"), "status") ?? "");
    }
    if (notification.method === "item/started" || notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      notifications.push(
        `${notification.method}:${getString(item, "type") ?? "?"}:${getString(item, "text") ?? ""}:${getString(item, "name") ?? getString(item, "tool") ?? ""}:${getString(item, "status") ?? ""}`,
      );
    } else if (notification.method === "item/agentMessage/delta") {
      notifications.push(`delta:${isString(params.delta) ? params.delta : ""}`);
    } else if (notification.method === "openbot/turn-progress") {
      notifications.push(`progress:${getString(params, "detail") ?? ""}`);
    } else if (notification.method === "openbot/usage") {
      notifications.push("usage");
    } else if (notification.method === "thread/tokenUsage/updated") {
      notifications.push("tokenUsage");
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    } else if (notification.method === "error") {
      notifications.push(`error:${getString(params, "message") ?? ""}:${getString(params, "causeCode") ?? ""}`);
    }
  });
  client.on("request", (request) => {
    client.respond(request.id, { decision: "accept", outcome: { outcome: "selected", optionId: "allow_once" } });
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const models = await request("model/list", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    const compactsItself = client.compactsItself ? client.compactsItself(threadId) : null;
    const turn = (turnId: string, text: string) =>
      request("turn/start", { threadId, clientTurnId: turnId, input: [{ type: "text", text }] });
    const waitCompleted = (count: number) => waitFor(() => completedStatuses.length >= count, `${label} turn ${count}`);
    await turn("turn-plain", "plain-me");
    await waitCompleted(1);
    await turn("turn-plan-chunk", "plan-chunk-me");
    await waitCompleted(2);
    await turn("turn-quota", "quota-error-me");
    await waitCompleted(3);
    await turn("turn-incomplete", "incomplete-me");
    await waitCompleted(4);
    await turn("turn-thinking", "thinking-me");
    await waitCompleted(5);
    await turn("turn-session-error", "session-error-me");
    await waitCompleted(6);
    await turn("turn-session-info", "session-info-me");
    await waitCompleted(7);
    await turn("turn-session-error-end", "session-error-end-me");
    await waitCompleted(8);
    const resumeError = await capture(
      request("thread/resume", { threadId: "sess-lost", cwd: OUT, model: "default", dynamicTools: [] }),
    );
    const readLost = await capture(request("thread/read", { threadId: "sess-lost", cwd: OUT }));
    return {
      label,
      modelsCount: getArray(models, "data").length,
      notifications,
      completedStatuses,
      resumeError,
      readLost,
      compactsItself,
      initializeRefused: "",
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
  const cli = { executable: FAKE, version: "0.0.0", source: "system" as const };
  const makeOptions = (logPath: string, mode: string) => ({
    provider: "copilot" as const,
    flavor: COPILOT_ACP_FLAVOR,
    argv: ["--acp", "--no-auto-update"],
    env: { FAKE_COPILOT_LOG: logPath, FAKE_COPILOT_MODE: mode },
    label: "Muse",
    signInMessage: sourceText("error.provider.copilotSignIn"),
  });
  const makeRust = (logPath: string, mode: string) => createAcpAgentClient(cli, 30_000, makeOptions(logPath, mode));
  const rust = await runScenario("rust", makeRust, rustLog);
  rust.initializeRefused = await runInitializeMode(makeRust, "refused", join(OUT, "rust-refused.jsonl"));
  await assertRecordedAnswer("copilot", rust);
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
