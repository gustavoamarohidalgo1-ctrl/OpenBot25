import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { GROK_ACP_FLAVOR } from "../src/backend/acp-flavor";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/profile-state-parity-e2e");
const FAKE = join(OUT, "fake-acp.mjs");
const DEADLINE_MS = 25_000;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_PROFILE_LOG;",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn' } }); }",
  "const waiters = new Map();",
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
  "  const sessionId = params.sessionId || 'sess-profile';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {} } }, authMethods: [], agentInfo: { name: 'fake-acp', version: '0.0.0' } } });",
  "  else if (message.method === 'session/new' || message.method === 'session/load')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-profile', configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/set_config_option')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('deny-me')) {",
  "      send({ jsonrpc: '2.0', id: 77, method: 'session/request_permission', params: { sessionId, toolCall: { toolCallId: 'tc1', title: 'Run ls', kind: 'execute', rawInput: { command: 'ls' } }, options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }] } });",
  "      await new Promise((resolve) => waiters.set(77, resolve));",
  "      chunk(sessionId, 'after-deny');",
  "      done(message.id);",
  "    } else if (text.includes('media-me')) {",
  "      send({ jsonrpc: '2.0', id: 78, method: 'session/request_permission', params: { sessionId, toolCall: { toolCallId: 'mg1', title: 'image_gen', kind: 'other', rawInput: { prompt: 'a cat', aspect_ratio: '1:1' } }, options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }] } });",
  "      await new Promise((resolve) => waiters.set(78, resolve));",
  "      update(sessionId, { sessionUpdate: 'tool_call', toolCallId: 'mg1', title: 'image_gen', kind: 'other', status: 'completed', rawInput: { prompt: 'a cat', aspect_ratio: '1:1' }, rawOutput: { type: 'ImageGen', path: '/tmp/cat.png' } });",
  "      chunk(sessionId, 'made');",
  "      done(message.id);",
  "    } else {",
  "      chunk(sessionId, 'hola');",
  "      done(message.id);",
  "    }",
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
  completedTurns: string[];
  permissionOutcomes: string[];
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
  const completedTurns: string[] = [];
  const client = makeClient(logPath);
  client.on("notification", (notification) => {
    const params = isRecord(notification.params) ? notification.params : {};
    if (notification.method === "turn/completed") {
      const turn = getRecord(params, "turn") ?? {};
      completedTurns.push(`${getString(turn, "status") ?? ""}:${turn.refusedTool === true ? "refused" : ""}`);
    }
    if (notification.method === "item/started" || notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      notifications.push(
        `${notification.method}:${getString(item, "type") ?? "?"}:${getString(item, "text") ?? ""}:${getString(item, "status") ?? ""}:${getString(item, "saved_path") ?? ""}`,
      );
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    }
  });
  client.on("request", () => {
    throw new Error("profile client must not ask the user");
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
    const waitCompleted = (count: number) => waitFor(() => completedTurns.length >= count, `${label} turn ${count}`);
    await turn("turn-deny", "deny-me");
    await waitCompleted(1);
    await turn("turn-media", "media-me");
    await waitCompleted(2);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const permissionOutcomes = logLines
      .map((line) => JSON.parse(line))
      .filter((entry) => isRecord(entry) && entry.dir === "response" && (entry.id === 77 || entry.id === 78))
      .map((entry) => {
        const result = isRecord(entry.result) ? entry.result : {};
        const outcome = isRecord(result.outcome) ? result.outcome : {};
        return `${String(entry.id)}:${getString(outcome, "outcome") ?? ""}:${getString(outcome, "optionId") ?? ""}`;
      });
    return { label, notifications, completedTurns, permissionOutcomes };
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
  const makeOptions = (logPath: string) => ({
    provider: "opencode" as const,
    flavor: { mediaTools: GROK_ACP_FLAVOR.mediaTools },
    argv: ["acp"],
    env: { FAKE_PROFILE_LOG: logPath },
    label: "FakeACP",
    signInMessage: "Sign in to FakeACP.",
    profileGeneration: true,
    mediaGeneration: true,
  });
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustLog));
  const rust = await runScenario("rust", () => rustClient, rustLog);
  await assertRecordedAnswer("profile", rust);
  assert.deepEqual(rust.completedTurns, ["completed:refused", "completed:"]);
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
