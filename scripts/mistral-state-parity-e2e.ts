import assert from "node:assert/strict";
import { chmod, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { MISTRAL_ACP_FLAVOR } from "../src/backend/acp-flavor";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mistral-state-parity-e2e");
const FAKE = join(OUT, "fake-mistral.mjs");
const DEADLINE_MS = 25_000;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync, existsSync, writeFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_MISTRAL_LOG;",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "log({ dir: 'spawn', pid: process.pid });",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn' } }); }",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) return;",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method });",
  "  const sessionId = params.sessionId || ('sess-' + process.pid);",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {}, resume: {} } }, authMethods: [], agentInfo: { name: 'fake-mistral', version: '1.0.0' } } });",
  "  else if (message.method === 'session/new')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-' + process.pid, configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/load' || message.method === 'session/resume')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: params.sessionId, configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/set_config_option')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('die-me')) {",
  "      chunk(sessionId, 'before-die');",
  "      done(message.id);",
  "      setTimeout(() => process.exit(3), 50);",
  "    } else if (text.includes('alpha')) { chunk(sessionId, 'alpha-reply'); done(message.id); }",
  "    else if (text.includes('beta')) { chunk(sessionId, 'beta-reply'); done(message.id); }",
  "    else if (text.includes('back')) { chunk(sessionId, 'back-again'); done(message.id); }",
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
  spawnCountAtLeastTwo: boolean;
  logTail: string[];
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
      notifications.push("error");
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const startedA = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadA = getString(getRecord(startedA, "thread"), "id") ?? "";
    const startedB = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadB = getString(getRecord(startedB, "thread"), "id") ?? "";
    assert.ok(threadA && threadB && threadA !== threadB, `${label} distinct threads`);
    const turn = (threadId: string, text: string) =>
      request("turn/start", { threadId, input: [{ type: "text", text }] });
    const waitCompleted = (count: number) => waitFor(() => completedStatuses.length >= count, `${label} turn ${count}`);
    await turn(threadA, "alpha");
    await waitCompleted(1);
    await turn(threadB, "beta");
    await waitCompleted(2);
    await turn(threadA, "alpha-two");
    await waitCompleted(3);
    if (client.releaseThread) await runCauseEffect(client.releaseThread(threadA));
    await turn(threadB, "beta-two");
    await waitCompleted(4);
    await request("thread/resume", { threadId: threadA, cwd: OUT, model: "default", dynamicTools: [] });
    await turn(threadA, "die-me");
    await waitCompleted(5);
    await turn(threadA, "back");
    await waitCompleted(6);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const entries = logLines.map((line) => JSON.parse(line)).filter((entry) => isRecord(entry));
    const spawnCount = entries.filter((entry) => entry.dir === "spawn").length;
    const methods = entries
      .filter((entry) => entry.dir === "request")
      .map((entry) => (isString(entry.method) ? entry.method : "?"));
    const normalizedNotifications: string[] = [];
    for (const entry of notifications) {
      const normalized =
        entry.includes("before-die") || entry.includes("back-again")
          ? entry.replace(/before-die|back-again/u, "merged")
          : entry;
      if (normalizedNotifications[normalizedNotifications.length - 1] !== normalized)
        normalizedNotifications.push(normalized);
    }
    return {
      label,
      notifications: normalizedNotifications,
      completedStatuses,
      spawnCountAtLeastTwo: spawnCount >= 2,
      logTail: methods.filter((method) => method === "session/prompt"),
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
  await rm(join(OUT, "die-flag-rust.txt"), { force: true });
  await writeFile(rustLog, "");
  const cli = { executable: FAKE, version: "1.0.0", source: "system" as const };
  const makeOptions = (logPath: string, label: string) => ({
    provider: "mistral" as const,
    flavor: MISTRAL_ACP_FLAVOR,
    argv: ["acp"],
    env: { FAKE_MISTRAL_LOG: logPath, FAKE_DIE_FLAG: join(OUT, `die-flag-${label}.txt`) },
    label: "Mistral",
    signInMessage: "Sign in to Mistral.",
  });
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustLog, "rust"));
  const rust = await runScenario("rust", () => rustClient, rustLog);
  await assertRecordedAnswer("mistral", rust);
  assert.deepEqual(rust.completedStatuses, [
    "completed",
    "completed",
    "completed",
    "completed",
    "completed",
    "completed",
  ]);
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
