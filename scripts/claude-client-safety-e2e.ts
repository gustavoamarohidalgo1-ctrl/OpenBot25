import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import { chmod, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { Server } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { type ClaudeClientOptions, createClaudeAgentClient } from "../src/backend/claude-daemon-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse } from "../src/backend/protocol";
import { providerProcessIds } from "../src/backend/provider-processes";

interface ListenMethod {
  apply(server: Server, input: unknown[]): Server;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/claude-client-safety-e2e");
const CLI_HOME = "OPENBOT_SAFETY_CLI_HOME";
const FALLBACK_KEY = "stand-in-fallback-key";
const WAIT_MS = 20_000;
const settle = (ms: number) => new Promise((next) => setTimeout(next, ms));
const record = (value: unknown): DynamicRecord => (isDynamicRecord(value) ? value : {});

function runStandInCli(home: string): void {
  const log = (entry: DynamicRecord) => appendFileSync(join(home, "cli.jsonl"), `${JSON.stringify(entry)}\n`);
  const line = (value: unknown) => `${JSON.stringify(value)}\n`;
  const result = (structured: string) =>
    `{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"s","uuid":"${crypto.randomUUID()}","usage":{},"modelUsage":{}${structured}}\n`;
  if (process.argv[2] === "auth") {
    process.stdout.write(line({ loggedIn: Boolean(process.env.ANTHROPIC_API_KEY) }));
    return;
  }
  process.on("SIGTERM", () => undefined);
  const tool = spawn("/bin/sleep", ["300"], { stdio: "ignore" });
  log({ pids: [process.pid, tool.pid], onKey: process.env.ANTHROPIC_API_KEY === FALLBACK_KEY });
  const flag = "--mcp-config=";
  for (const argument of process.argv.filter((part) => part.startsWith(`${flag}/`)))
    log({ servers: record(JSON.parse(readFileSync(argument.slice(flag.length), "utf8"))).mcpServers });
  const elicitation = { subtype: "elicitation", mcp_server_name: "notes", message: "Need", mode: "form" };
  const prompts: Record<string, () => string> = {
    burst: () =>
      line({ type: "control_request", request_id: "question", request: elicitation }) +
      line({ type: "control_cancel_request", request_id: "question" }),
    deep: () => result(`,"structured_output":${"[".repeat(200)}${"]".repeat(200)}`),
  };
  let exitsOnInterrupt = false;
  createInterface({ input: process.stdin }).on("line", (text) => {
    const message = record(JSON.parse(text));
    const request = record(message.request);
    if (message.type === "control_request") {
      const response = { subtype: "success", request_id: message.request_id, response: {} };
      process.stdout.write(line({ type: "control_response", response }), () => {
        if (request.subtype === "interrupt" && exitsOnInterrupt) process.exit(0);
      });
    } else if (message.type === "control_response") {
      log({ answer: record(message.response).response });
      process.stdout.write(result(""));
    } else if (message.type === "user") {
      const name = Object.keys(prompts).find((prompt) => text.includes(`#${prompt}`));
      exitsOnInterrupt = text.includes("#exitOnStop");
      if (name) process.stdout.write(prompts[name]?.() ?? "");
    }
  });
}

const server = (name: string, workingDirectory: string) => ({
  id: name,
  name,
  enabled: true,
  transport: "stdio" as const,
  command: "/bin/cat",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory,
  url: "",
  headers: [],
});

async function openSession(options: ClaudeClientOptions = {}, executable?: string) {
  const root = await realpath(await mkdtemp(join(tmpdir(), "claude-safety-")));
  const [home, folder, state] = [join(root, "home"), join(root, "workspace"), join(root, "state")];
  for (const path of [home, folder, state]) await mkdir(path, { recursive: true });
  const program = join(home, "claude");
  const script = [process.execPath, "--no-install", import.meta.path].map((part) => `'${part}'`).join(" ");
  await writeFile(program, `#!/bin/sh\nexec ${script} "$@"\n`);
  await chmod(program, 0o755);
  const events: { method: string; params: DynamicRecord }[] = [];
  const client = createClaudeAgentClient(
    { executable: executable ?? program, version: "2.1.332", source: "system" },
    {
      requestTimeoutMs: 20_000,
      stateDirectory: state,
      ...options,
      agentEnvironment: () => ({ [CLI_HOME]: home, CLAUDE_CONFIG_DIR: join(home, ".claude") }),
    },
  );
  client.on("notification", ({ method, params }) => events.push({ method, params: record(params) }));
  client.on("exit", (error) => events.push({ method: "exit", params: { message: error.message } }));
  client.start();
  const call = (method: string, params: DynamicRecord = {}) =>
    runCauseEffect(client.request(method, params, decodeRecordResponse));
  const log = async (): Promise<DynamicRecord[]> =>
    (await readFile(join(home, "cli.jsonl"), "utf8").catch(() => ""))
      .split("\n")
      .filter(Boolean)
      .map((line) => record(JSON.parse(line)));
  const until = async <T>(read: () => Promise<T | undefined> | T | undefined, label: string): Promise<T> => {
    const deadline = Date.now() + WAIT_MS;
    while (Date.now() < deadline) {
      const value = await read();
      if (value !== undefined) return value;
      await settle(10);
    }
    throw new Error(`No ${label}: ${JSON.stringify(events.slice(-4))}`);
  };
  const logged = (name: string) => until(async () => (await log()).find((entry) => name in entry)?.[name], name);
  const start = async () => {
    const { thread } = await call("thread/start", { cwd: folder, dynamicTools: [], agentId: "a1" });
    return String(record(thread).id);
  };
  const prompt = async (threadId: string, text: string) => {
    const { turn } = await call("turn/start", { threadId, input: [{ type: "text", text }] });
    return String(record(turn).id);
  };
  const ended = () =>
    until(() => events.find(({ method }) => method === "turn/completed")?.params.turn, "end of the turn").then(
      (turn) => record(turn).status,
    );
  const close = async () => {
    await runCauseEffect(client.stop());
    await rm(root, { recursive: true, force: true });
  };
  return { folder, client, events, call, until, logged, start, prompt, ended, close };
}

const isAlive = (pid: number) => {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
};
const cliPids = (value: unknown) => (Array.isArray(value) ? value.map(Number) : []);
const daemonPid = () => [...providerProcessIds().keys()].at(-1) ?? assert.fail("The daemon does not run.");
const allEnded = (pids: number[]) => () => (pids.some(isAlive) ? undefined : true);

const checks: Record<string, () => Promise<unknown>> = {
  async fallbackKeyStaysOutOfMcpServers() {
    const keys: unknown[] = [];
    const session = await openSession({
      fallbackApiKey: () => FALLBACK_KEY,
      mcpServers: () => [server("notes", "/usr")],
      launchProcess: ({ command, args, cwd, env }) => {
        keys.push(env.ANTHROPIC_API_KEY ?? null);
        return spawn(command, [...args], { cwd, env, stdio: ["pipe", "pipe", "pipe"] });
      },
    });
    await session.call("account/read");
    await session.start();
    assert.equal(await session.logged("onKey"), true);
    const relay = record(record(await session.logged("servers")).notes);
    assert.ok(isString(relay.url));
    const headers = {
      Authorization: String(record(relay.headers).Authorization),
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
    };
    const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} });
    await fetch(relay.url, { method: "POST", headers, body });
    await session.until(() => keys.length || undefined, "MCP server");
    await session.close();
    assert.deepEqual(keys, [null]);
    return { keys };
  },
  async cancelInTheBurstOfItsQuestion() {
    const session = await openSession();
    await session.prompt(await session.start(), "#burst");
    const status = await session.ended();
    const answer = await session.logged("answer");
    await session.close();
    assert.deepEqual([status, answer], ["completed", { action: "cancel" }]);
    return { status, answer };
  },
  async stopThenCleanExit() {
    const session = await openSession();
    const threadId = await session.start();
    const turnId = await session.prompt(threadId, "#exitOnStop");
    await session.call("turn/interrupt", { threadId, turnId }).catch(() => undefined);
    const status = await session.ended();
    const errors = session.events.filter(({ method }) => method === "error").length;
    await session.close();
    assert.deepEqual([status, errors], ["interrupted", 0]);
    return { status, errors };
  },
  async missingProgram() {
    const session = await openSession({}, "/none/claude");
    await session.prompt(await session.start(), "hello");
    const status = await session.ended();
    const message = String(session.events.find(({ method }) => method === "error")?.params.message);
    await session.close();
    assert.equal(status, "failed");
    assert.match(message, /Failed to spawn Claude Code process/u);
    return { status, message };
  },
  async resultThatIsTooDeep() {
    const session = await openSession();
    await session.prompt(await session.start(), "#deep");
    const status = await session.ended();
    await session.close();
    assert.equal(status, "completed");
    return { status };
  },
  async daemonCrashLeavesNoProcess() {
    const session = await openSession();
    await session.prompt(await session.start(), "hang");
    const pids = cliPids(await session.logged("pids"));
    assert.deepEqual(pids.map(isAlive), [true, true]);
    process.kill(daemonPid(), "SIGKILL");
    await session.until(() => session.events.find(({ method }) => method === "exit"), "exit event");
    await session.until(allEnded(pids), "end of the CLI and its tool");
    await session.close();
    return { ended: pids.length };
  },
  async stopWithAFrozenDaemon() {
    const session = await openSession();
    await session.prompt(await session.start(), "hang");
    const pids = cliPids(await session.logged("pids"));
    process.kill(daemonPid(), "SIGSTOP");
    const began = Date.now();
    await session.close();
    const seconds = Math.round((Date.now() - began) / 1_000);
    await session.until(allEnded(pids), "end of the CLI and its tool");
    assert.ok(seconds < 10);
    return { seconds, ended: pids.length };
  },
  async stopWhileAThreadOpens() {
    const listening = new Set<Server>();
    const listen = Server.prototype.listen;
    const listenMethod: ListenMethod = listen;
    Server.prototype.listen = function (this: Server, ...input: unknown[]) {
      listening.add(this);
      this.once("close", () => listening.delete(this));
      return listenMethod.apply(this, input);
    };
    const servers = ["one", "two", "three"].map((name) => server(name, "/usr"));
    const refused: boolean[] = [];
    for (const wait of [0, 5, 15, 60]) {
      const session = await openSession({ mcpServers: () => servers });
      const starting = session.start().then(
        () => false,
        () => true,
      );
      await settle(wait);
      await session.close();
      refused.push(await starting);
      await session.until(() => (listening.size ? undefined : true), "end of the MCP relays");
      await settle(100);
      assert.equal(listening.size, 0);
    }
    Server.prototype.listen = listen;
    assert.equal(refused[0], true);
    return { rounds: refused.length, refusedAtOnce: refused[0] };
  },
};

const cliHome = process.env[CLI_HOME];
if (cliHome) runStandInCli(cliHome);
else {
  let results: DynamicRecord = {};
  let ok = true;
  for (const [name, check] of Object.entries(checks)) {
    const outcome = await check().catch((error: unknown) => {
      ok = false;
      return { failure: String(error).slice(0, 900) };
    });
    results = { ...results, [name]: outcome };
  }
  await mkdir(OUT, { recursive: true });
  await writeFile(join(OUT, "report.json"), `${JSON.stringify({ ok, results }, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok, results })}\n`);
  process.exit(ok ? 0 : 1);
}
