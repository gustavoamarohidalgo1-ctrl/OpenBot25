import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { HERMES_ACP_FLAVOR } from "../src/backend/acp-flavor";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/hermes-state-parity-e2e");
const FAKE = join(OUT, "fake-hermes.mjs");
const DEADLINE_MS = 25_000;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_HERMES_LOG;",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "if (process.argv.includes('discard')) {",
  "  log({ dir: 'discard', sessionId: process.argv[process.argv.indexOf('discard') + 1] ?? null });",
  "  process.exit(0);",
  "}",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "let lostUsed = false;",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn' } }); }",
  "function lostError(id, message) { send({ jsonrpc: '2.0', id, error: { code: -32602, message, data: {} } }); }",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) return;",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method });",
  "  const sessionId = params.sessionId || 'sess-hermes';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {}, resume: {} } }, authMethods: [], agentInfo: { name: 'fake-hermes', version: '99.0.0' } } });",
  "  else if (message.method === 'session/new' || message.method === 'session/load' || message.method === 'session/resume')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-hermes', configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/set_config_option')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('lost-twice')) lostError(message.id, 'unknown_execution (nothing was submitted)');",
  "    else if (text.includes('lost-only')) lostError(message.id, 'unknown_execution happened');",
  "    else if (text.includes('lost-me') && !lostUsed) { lostUsed = true; lostError(message.id, 'unknown_execution (nothing was submitted)'); }",
  "    else if (text.includes('lost-me')) { chunk(sessionId, 'recovered'); done(message.id); }",
  "    else { chunk(sessionId, 'hola'); done(message.id); }",
  "  } else if (message.method === 'session/close')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.id !== undefined && message.id !== null)",
  "    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'method not found' } });",
  "});",
  "",
].join("\n");

interface Scenario {
  label: string;
  notifications: string[];
  completedStatuses: string[];
  discards: string[];
}

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
}

async function runScenario(
  label: string,
  makeClient: (logPath: string) => AgentClient,
  logPath: string,
): Promise<Scenario> {
  const notifications: string[] = [];
  const completedStatuses: string[] = [];
  const client = makeClient(logPath);
  client.on("notification", (notification) => {
    const params = isRecord(notification.params) ? notification.params : {};
    if (notification.method === "turn/completed") {
      completedStatuses.push(getString(getRecord(params, "turn"), "status") ?? "");
    }
    if (notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      notifications.push(`item:${getString(item, "type") ?? "?"}:${getString(item, "text") ?? ""}`);
    } else if (notification.method === "error") {
      notifications.push(
        `error:${getString(params, "message") ?? getString(getRecord(params, "error"), "message") ?? ""}`,
      );
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    const turn = (turnId: string, text: string) =>
      request("turn/start", { threadId, clientTurnId: turnId, input: [{ type: "text", text }] });
    const waitCompleted = (count: number) => waitFor(() => completedStatuses.length >= count, `${label} turn ${count}`);
    await turn("turn-lost", "lost-me");
    await waitCompleted(1);
    await turn("turn-only", "lost-only");
    await waitCompleted(2);
    await turn("turn-twice", "lost-twice");
    await waitCompleted(3);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const discards = logLines
      .map((line) => JSON.parse(line))
      .filter((entry) => isRecord(entry) && entry.dir === "discard")
      .map((entry) => (isString(entry.sessionId) ? entry.sessionId : "?"));
    return { label, notifications, completedStatuses, discards };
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
  const cli = { executable: FAKE, version: "99.0.0", source: "system" as const };
  const makeOptions = (logPath: string) => ({
    provider: "hermes" as const,
    flavor: HERMES_ACP_FLAVOR,
    argv: ["acp"],
    env: { FAKE_HERMES_LOG: logPath },
    label: "Hermes",
    signInMessage: "Sign in to Hermes.",
  });
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustLog));
  const rust = await runScenario("rust", () => rustClient, rustLog);
  await assertRecordedAnswer("hermes", rust);
  assert.deepEqual(rust.completedStatuses, ["completed", "failed", "failed"]);
  assert.equal(rust.discards.length, 3);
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
