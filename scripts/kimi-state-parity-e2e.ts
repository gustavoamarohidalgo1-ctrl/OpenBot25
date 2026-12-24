import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { KIMI_ACP_FLAVOR } from "../src/backend/acp-flavor";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/kimi-state-parity-e2e");
const FAKE = join(OUT, "fake-kimi.mjs");
const DEADLINE_MS = 25_000;

const CONFIG_OPTIONS = [
  {
    id: "model",
    type: "select",
    category: "model",
    currentValue: "fake-1",
    options: [
      { value: "fake-1", name: "Fake 1" },
      { value: "lasting-model", name: "Lasting" },
    ],
  },
];

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_KIMI_LOG;",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "let staleOnceUsed = false;",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn' } }); }",
  "function staleError(id) { send({ jsonrpc: '2.0', id, error: { code: -32600, message: 'stale session', data: { code: 'session.stale' } } }); }",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) return;",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method });",
  "  const sessionId = params.sessionId || 'sess-kimi';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {}, resume: {} } }, authMethods: [], agentInfo: { name: 'fake-kimi', version: '0.0.0' } } });",
  "  else if (message.method === 'session/new' || message.method === 'session/load' || message.method === 'session/resume')",
  `    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-kimi', configOptions: ${JSON.stringify(CONFIG_OPTIONS)} } });`,
  "  else if (message.method === 'session/set_config_option')",
  `    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: ${JSON.stringify(CONFIG_OPTIONS)} } });`,
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('empty-check')) { done(message.id); }",
  "    else if (text.includes('stale-twice')) staleError(message.id);",
  "    else if (text.includes('stale-me') && !staleOnceUsed) { staleOnceUsed = true; staleError(message.id); }",
  "    else if (text.includes('stale-me')) { chunk(sessionId, 'recovered'); done(message.id); }",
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
  rateLimits: unknown;
  notifications: string[];
  completedStatuses: string[];
  logMethods: string[];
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
    if (notification.method === "item/started" || notification.method === "item/completed") {
      const item = isRecord(params.item) ? params.item : {};
      notifications.push(
        `${notification.method}:${getString(item, "type") ?? "?"}:${getString(item, "text") ?? ""}:${getString(item, "status") ?? ""}`,
      );
    } else if (notification.method === "item/agentMessage/delta") {
      notifications.push(`delta:${isString(params.delta) ? params.delta : ""}`);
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
    const rateLimits = await request("account/rateLimits/read", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    const turn = (turnId: string, text: string) =>
      request("turn/start", { threadId, clientTurnId: turnId, input: [{ type: "text", text }] });
    const waitCompleted = (count: number) => waitFor(() => completedStatuses.length >= count, `${label} turn ${count}`);
    await turn("turn-stale", "stale-me");
    await waitCompleted(1);
    await turn("turn-twice", "stale-twice");
    await waitCompleted(2);
    await turn("turn-empty", "empty-check");
    await waitCompleted(3);
    await turn("turn-after", "hola");
    await waitCompleted(4);
    await request("turn/start", {
      threadId,
      clientTurnId: "turn-lasting",
      model: "lasting-model",
      input: [{ type: "text", text: "empty-check" }],
    });
    await waitCompleted(5);
    client.start();
    await request("thread/resume", { threadId, cwd: OUT, model: "default", dynamicTools: [] });
    await turn("turn-back", "hola");
    await waitCompleted(6);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const rawMethods = logLines
      .map((line) => JSON.parse(line))
      .filter((entry) => isRecord(entry) && entry.dir === "request")
      .map((entry) => (isString(entry.method) ? entry.method : "?"));
    const logMethods: string[] = [];
    let restartAt = -1;
    let initializeCount = 0;
    for (const method of rawMethods) {
      if (method === "initialize") {
        initializeCount += 1;
        if (initializeCount === 2) restartAt = logMethods.length;
        continue;
      }
      if (method === "session/new" || method === "session/set_config_option") continue;
      logMethods.push(method);
    }
    const firstPromptIndex = logMethods.indexOf("session/prompt");
    const trimmedMethods = firstPromptIndex >= 0 ? logMethods.slice(firstPromptIndex) : logMethods;
    const restartTrimmed = restartAt >= 0 && firstPromptIndex >= 0 ? restartAt - firstPromptIndex : -1;
    const normalizedMethods = trimmedMethods.filter(
      (method, index) => !(method === "session/close" && restartTrimmed >= 0 && index >= restartTrimmed),
    );
    return {
      label,
      rateLimits: getRecord(rateLimits, "rateLimits"),
      notifications,
      completedStatuses,
      logMethods: normalizedMethods,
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
  const makeOptions = (logPath: string) => ({
    provider: "kimi" as const,
    flavor: KIMI_ACP_FLAVOR,
    argv: ["acp"],
    env: { FAKE_KIMI_LOG: logPath },
    label: "Kimi",
    signInMessage: "Sign in to Kimi.",
    readRateLimits: () =>
      Effect.succeed({
        rateLimits: {
          limitId: "kimi",
          primary: null,
          secondary: { usedPercent: 33, windowDurationMins: 43_200, resetsAt: 1_700_000_100 },
        },
        rateLimitsByLimitId: null,
      }),
    savedSignInCheck: {
      refusedAfterEmptyAnswer: (model: string | null) =>
        Effect.succeed(
          model?.includes("lasting") ? ("lasting" as const) : model?.includes("fake") ? ("turn" as const) : null,
        ),
      refusedAtStart: () => Effect.succeed(false),
    },
  });
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustLog));
  const rust = await runScenario("rust", () => rustClient, rustLog);
  await assertRecordedAnswer("kimi", rust);
  assert.deepEqual(rust.completedStatuses, ["completed", "failed", "failed", "completed", "failed", "completed"]);
  const refusedOptions = (logPath: string) => ({
    ...makeOptions(logPath),
    savedSignInCheck: {
      refusedAfterEmptyAnswer: () => Effect.succeed(null),
      refusedAtStart: () => Effect.succeed(true),
    },
  });
  const refusedClient = createAcpAgentClient(cli, 30_000, refusedOptions(rustLog));
  try {
    refusedClient.start();
    const requestRefused = (method: string, params: unknown) =>
      runCauseEffect(refusedClient.request(method, params, decodeRecordResponse));
    await requestRefused("initialize", {});
    assert.equal(getRecord(await requestRefused("account/read", {}), "account"), null);
    assert.equal(getArray(await requestRefused("model/list", {}), "data").length, 0);
  } finally {
    await runCauseEffect(refusedClient.stop()).catch(() => undefined);
  }
  const report = { ok: true, rust };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, notifications: rust.notifications })}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? (cause.stack ?? cause.message) : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
