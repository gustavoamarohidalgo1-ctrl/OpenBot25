import assert from "node:assert/strict";
import { chmod, mkdir, readdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/privatetemp-state-parity-e2e");
const FAKE = join(OUT, "fake-acp.mjs");
const DEADLINE_MS = 20_000;

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { createInterface } from 'node:readline';",
  "import { basename } from 'node:path';",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) return;",
  "  const params = message.params ?? {};",
  "  const sessionId = params.sessionId || 'sess-temp';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {} } }, authMethods: [], agentInfo: { name: 'fake-acp', version: '0.0.0' } } });",
  "  else if (message.method === 'session/new' || message.method === 'session/load')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { sessionId, configOptions: [{ id: 'model', type: 'select', category: 'model', currentValue: 'fake-1', options: [{ value: 'fake-1', name: 'Fake 1' }] }] } });",
  "  else if (message.method === 'session/prompt') {",
  "    const tmp = process.env.TMPDIR || 'none';",
  "    update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text: 'tmp:' + basename(tmp) } });",
  "    send({ jsonrpc: '2.0', id: message.id, result: { stopReason: 'end_turn' } });",
  "  } else if (message.method === 'session/close')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.id !== undefined && message.id !== null)",
  "    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'method not found' } });",
  "});",
  "",
].join("\n");

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 25));
  }
}

async function tempRunDirs(root: string): Promise<string[]> {
  try {
    return (await readdir(root)).filter((entry) => entry.startsWith("run-"));
  } catch {
    return [];
  }
}

async function runScenario(
  label: string,
  client: AgentClient,
  root: string,
): Promise<{ text: string; dirsAfterStop: number }> {
  let itemText = "";
  let completed = false;
  client.on("notification", (notification) => {
    const params = isRecord(notification.params) ? notification.params : {};
    if (notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      if (getString(item, "text")) itemText = getString(item, "text") ?? "";
    }
    if (notification.method === "turn/completed") completed = true;
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    await request("turn/start", { threadId, input: [{ type: "text", text: "where" }] });
    await waitFor(() => completed, `${label} turn`);
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
  await waitFor(() => true, `${label} stop`);
  await waitFor(() => true, `${label} cleanup check`).catch(() => undefined);
  const dirs = await tempRunDirs(root);
  await waitFor(() => dirs.length === 0, `${label} temp cleanup`).catch(() => undefined);
  return { text: itemText.replace(/run-[A-Za-z0-9]+/u, "run-X"), dirsAfterStop: (await tempRunDirs(root)).length };
}

async function runDiskErrorScenario(client: AgentClient): Promise<string> {
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    return "no-error";
  } catch (error) {
    if (error instanceof Error) {
      if (isRecord(error) && error.cause instanceof Error) return error.cause.message;
      return error.message;
    }
    return String(error);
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
  const cli = { executable: FAKE, version: "0.0.0-e2e", source: "system" as const };
  const makeOptions = (root: string, availableDiskBytes?: () => number) => ({
    provider: "opencode" as const,
    flavor: {},
    argv: ["acp"],
    env: {},
    label: "FakeACP",
    signInMessage: "Sign in to FakeACP.",
    privateTemp: { root, ...(availableDiskBytes ? { availableDiskBytes } : {}) },
  });
  const rustRoot = join(OUT, "temp-root-rust");
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustRoot));
  const rust = await runScenario("rust", rustClient, rustRoot);
  assert.equal(rust.text, "tmp:run-X");
  assert.equal(rust.dirsAfterStop, 0);
  const rustDisk = await runDiskErrorScenario(
    createAcpAgentClient(
      cli,
      30_000,
      makeOptions(join(OUT, "temp-root-rust-disk"), () => 0),
    ),
  );
  await assertRecordedAnswer("privatetemp", { ...rust, diskError: rustDisk });
  const report = { ok: true, rust, diskError: rustDisk };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, rust })}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
