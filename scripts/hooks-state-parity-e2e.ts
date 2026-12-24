import assert from "node:assert/strict";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { HERMES_ACP_FLAVOR } from "../src/backend/acp-flavor";
import { acpSessionSteers, steerAcpSession } from "../src/backend/acp-session-steering";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";
import { providerCall, providerFailure } from "../src/backend/provider-client-effects";
import { assertRecordedAnswer } from "./acp-recorded-answers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/hooks-state-parity-e2e");
const FAKE = join(OUT, "fake-hooks.mjs");
const DEADLINE_MS = 25_000;

const CONFIG_OPTIONS = [
  {
    id: "model",
    type: "select",
    category: "model",
    currentValue: "fake-1",
    options: [{ value: "fake-1", name: "Fake 1" }],
  },
];

const FAKE_SOURCE = [
  "#!/usr/bin/env node",
  "import { appendFileSync } from 'node:fs';",
  "import { createInterface } from 'node:readline';",
  "const LOG = process.env.FAKE_HOOKS_LOG;",
  "const HERMES_AUTH = process.env.FAKE_HERMES_AUTH === '1';",
  "const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');",
  "const log = (entry) => { if (LOG) appendFileSync(LOG, JSON.stringify(entry) + '\\n'); };",
  "function update(sessionId, update) { send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }); }",
  "function chunk(sessionId, text) { update(sessionId, { sessionUpdate: 'agent_message_chunk', messageId: 'a1', content: { type: 'text', text } }); }",
  "function done(id) { send({ jsonrpc: '2.0', id, result: { stopReason: 'end_turn' } }); }",
  "let steeringResolve = () => {};",
  "const steeringPromise = new Promise((resolve) => { steeringResolve = resolve; });",
  "const lines = createInterface({ input: process.stdin });",
  "lines.on('line', async (line) => {",
  "  if (!line.trim()) return;",
  "  const message = JSON.parse(line);",
  "  if (message.method === undefined) return;",
  "  const params = message.params ?? {};",
  "  log({ dir: 'request', method: message.method, params });",
  "  const sessionId = params.sessionId || 'sess-hooks';",
  "  if (message.method === 'initialize')",
  "    send({ jsonrpc: '2.0', id: message.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { close: {} } }, authMethods: HERMES_AUTH ? [{ id: 'hermes-setup', name: 'Hermes setup' }] : [{ id: 'key-auth', name: 'Key' }], _meta: { steering: { supported: true } }, agentInfo: { name: 'fake-hooks', version: '0.0.0' } } });",
  "  else if (message.method === 'authenticate')",
  "    send({ jsonrpc: '2.0', id: message.id, result: {} });",
  "  else if (message.method === '_session/steering') {",
  "    steeringResolve(params);",
  "    send({ jsonrpc: '2.0', id: message.id, result: { outcome: 'accepted' } });",
  "  }",
  "  else if (message.method === 'session/new' || message.method === 'session/load' || message.method === 'session/resume')",
  `    send({ jsonrpc: '2.0', id: message.id, result: { sessionId: 'sess-hooks', configOptions: ${JSON.stringify(CONFIG_OPTIONS)} } });`,
  "  else if (message.method === 'session/set_config_option')",
  `    send({ jsonrpc: '2.0', id: message.id, result: { configOptions: ${JSON.stringify(CONFIG_OPTIONS)} } });`,
  "  else if (message.method === 'session/prompt') {",
  "    const text = (params.prompt ?? []).map((part) => part.text ?? '').join('');",
  "    if (text.includes('steer-me')) {",
  "      chunk(sessionId, 'before');",
  "      log({ dir: 'event', name: 'before-sent' });",
  "      await steeringPromise;",
  "      chunk(sessionId, 'after-steer');",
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
  account: unknown;
  ratePrimaryUsed: unknown;
  steersTurns: unknown;
  modelsCount: number;
  notifications: string[];
  completedStatuses: string[];
  authMethods: string[];
  steering: string[];
}

async function waitFor(predicate: () => boolean | Promise<boolean>, label: string): Promise<void> {
  const deadline = Date.now() + DEADLINE_MS;
  while (!(await predicate())) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 10));
  }
}

async function runScenario(label: string, client: AgentClient, logPath: string): Promise<Scenario> {
  const notifications: string[] = [];
  const completedStatuses: string[] = [];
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
    } else if (notification.method === "turn/started" || notification.method === "turn/completed") {
      notifications.push(`${notification.method}:${getString(getRecord(params, "turn"), "status") ?? ""}`);
    } else if (notification.method === "error") {
      notifications.push(`error:${getString(params, "message") ?? ""}`);
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const accountResponse = await request("account/read", {});
    const rateResponse = await request("account/rateLimits/read", { model: "fake-1" });
    const modelsResponse = await request("model/list", {});
    const started = await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread`);
    await request("turn/start", {
      threadId,
      clientTurnId: "turn-steer",
      input: [{ type: "text", text: "steer-me" }],
    });
    await waitFor(async () => (await readFile(logPath, "utf8")).includes("before-sent"), `${label} before chunk`);
    await request("turn/steer", {
      threadId,
      expectedTurnId: "turn-steer",
      clientUserMessageId: "msg-steer-1",
      input: [{ type: "text", text: "hurry" }],
    });
    await waitFor(() => completedStatuses.length >= 1, `${label} turn completion`);
    const logLines = (await readFile(logPath, "utf8")).trim().split("\n").filter(Boolean);
    const entries = logLines.map((line) => JSON.parse(line));
    const authMethods = entries
      .filter((entry) => isRecord(entry) && entry.dir === "request" && entry.method === "authenticate")
      .map((entry) => getString(isRecord(entry.params) ? entry.params : {}, "methodId") ?? "");
    const steering = entries
      .filter((entry) => isRecord(entry) && entry.dir === "request" && entry.method === "_session/steering")
      .map((entry) => {
        const params = isRecord(entry.params) ? entry.params : {};
        const prompt = getArray(params, "prompt")
          .map((part) => (isRecord(part) ? (getString(part, "text") ?? "") : ""))
          .join("");
        return `${getString(params, "sessionId") ?? ""}:${prompt}`;
      });
    return {
      label,
      account: getRecord(accountResponse, "account"),
      ratePrimaryUsed: getRecord(getRecord(rateResponse, "rateLimits"), "primary")?.usedPercent ?? null,
      steersTurns: modelsResponse.steersTurns ?? null,
      modelsCount: getArray(modelsResponse, "data").length,
      notifications,
      completedStatuses,
      authMethods,
      steering,
    };
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
}

async function runHermesAuthScenario(makeClient: () => AgentClient): Promise<boolean> {
  const client = makeClient();
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    await request("thread/start", { cwd: OUT, model: "default", dynamicTools: [] });
    return false;
  } catch {
    return true;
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
    flavor: {},
    argv: ["acp"],
    env: { FAKE_HOOKS_LOG: logPath },
    label: "FakeHooks",
    signInMessage: "Sign in to FakeHooks.",
    authenticate: (
      connection: { authenticate: (params: { methodId: string }) => Promise<unknown> },
      initialization: { authMethods?: Array<{ id: string }> },
    ) =>
      initialization.authMethods?.some((method) => method.id === "key-auth")
        ? providerCall(() => connection.authenticate({ methodId: "key-auth" })).pipe(Effect.asVoid)
        : Effect.void,
    readAccount: () => Effect.succeed({ email: "dev@example.com", planType: "pro" }),
    readRateLimits: (_connection: unknown, model: string | null) =>
      Effect.succeed({
        rateLimits: {
          limitId: "fake",
          primary: {
            usedPercent: model === "fake-1" ? 10 : 5,
            windowDurationMins: 60,
            resetsAt: 1_700_000_100,
          },
          secondary: null,
        },
        rateLimitsByLimitId: null,
      }),
    steer: steerAcpSession,
    steers: acpSessionSteers,
  });
  const rustClient = createAcpAgentClient(cli, 30_000, makeOptions(rustLog));
  const rust = await runScenario("rust", rustClient, rustLog);
  await assertRecordedAnswer("hooks", rust);
  assert.deepEqual(rust.account, { type: "opencode", email: "dev@example.com", planType: "pro" });
  assert.equal(rust.ratePrimaryUsed, 10);
  assert.equal(rust.steersTurns, true);
  assert.deepEqual(rust.authMethods, ["key-auth"]);
  assert.deepEqual(rust.steering, ["sess-hooks:hurry"]);
  const requireHermes = (_connection: unknown, initialization: { authMethods?: Array<{ id: string }> }) => {
    const methods = initialization.authMethods ?? [];
    return methods.length > 0 && methods.every((method) => method.id === "hermes-setup")
      ? Effect.fail(providerFailure(RequestError.authRequired()))
      : Effect.void;
  };
  const hermesOptions = (logPath: string) => ({
    provider: "hermes" as const,
    flavor: HERMES_ACP_FLAVOR,
    argv: ["acp"],
    env: { FAKE_HOOKS_LOG: logPath, FAKE_HERMES_AUTH: "1" },
    label: "Hermes",
    signInMessage: "Sign in to Hermes.",
    authenticate: requireHermes,
  });
  const hermesRustClient = createAcpAgentClient(cli, 30_000, hermesOptions(join(OUT, "hermes-rust-log.jsonl")));
  const hermesRustFailed = await runHermesAuthScenario(() => hermesRustClient);
  assert.equal(hermesRustFailed, true);
  const report = { ok: true, rust, hermesThreadFailed: hermesRustFailed };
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
