import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, isAbsolute, join, resolve } from "node:path";
import { Effect } from "effect";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { ProviderClientOperationError } from "../src/backend/provider-client-effects";
import { providerFailure } from "../src/backend/provider-client-effects";
import { requireProviderDriver } from "../src/backend/provider-drivers";
import { createCustomAgentChanges } from "../src/main/custom-agent-changes";
import { CustomAgentStore } from "../src/main/custom-agent-store";
import { stopClients, xorCipher } from "./provider-fakes/host";

function loginShellCommand(environment: NodeJS.ProcessEnv = process.env): { command: string; args: string[] } {
  const preferred = environment.SHELL?.trim() ?? "";
  if (isAbsolute(preferred) && ["bash", "zsh"].includes(basename(preferred))) {
    return { command: preferred, args: ["-ilc"] };
  }
  return { command: process.platform === "darwin" ? "/bin/zsh" : "/bin/bash", args: ["-ilc"] };
}
const LOGIN_SHELL_MAX_OUTPUT_BYTES = 64 * 1024;
const LOGIN_SHELL_TIMEOUT_MS = 5_000;

function runInLoginShell(
  script: string,
  shell = loginShellCommand(),
): Effect.Effect<string, ProviderClientOperationError> {
  return Effect.callback<string, ProviderClientOperationError>((resume) => {
    const resolve = (value: string) => resume(Effect.succeed(value));
    const reject = (cause: unknown) => resume(Effect.fail(providerFailure(cause)));
    let finished = false;
    const child = spawn(shell.command, [...shell.args, script], {
      detached: true,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const chunks: Buffer[] = [];
    let size = 0;
    let failure: Error | null = null;
    const stop = (error: Error) => {
      if (failure) return;
      failure = error;
      child.stdout.destroy();
      child.stderr.destroy();
      try {
        if (child.pid !== undefined) process.kill(-child.pid, "SIGKILL");
      } catch {}
    };
    const timer = setTimeout(
      () => stop(new Error(`The login shell did not finish in ${LOGIN_SHELL_TIMEOUT_MS / 1000} seconds.`)),
      LOGIN_SHELL_TIMEOUT_MS,
    );
    child.stdout.on("data", (chunk: Buffer) => {
      size += chunk.length;
      if (size > LOGIN_SHELL_MAX_OUTPUT_BYTES) stop(new Error("The login shell printed too much output."));
      else chunks.push(chunk);
    });
    child.stderr.resume();
    child.once("error", (error) => {
      finished = true;
      clearTimeout(timer);
      reject(error);
    });
    child.once("close", (code, signal) => {
      finished = true;
      clearTimeout(timer);
      if (failure) reject(failure);
      else if (code !== 0) reject(new Error(`The login shell exited with ${signal ?? `code ${code}`}.`));
      else resolve(Buffer.concat(chunks).toString("utf8"));
    });
    return Effect.sync(() => {
      clearTimeout(timer);
      if (!finished) stop(new Error("Login shell interrupted."));
    });
  });
}

const INTERPRETER = "openbot-login-path-node";

const FAKE_AGENT = `#!/usr/bin/env ${INTERPRETER}
const NL = String.fromCharCode(10);
let buffer = "";
const write = (message) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + NL);
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  buffer += chunk;
  let index;
  while ((index = buffer.indexOf(NL)) >= 0) {
    const line = buffer.slice(0, index);
    buffer = buffer.slice(index + 1);
    if (line.trim()) handle(JSON.parse(line));
  }
});
function handle(message) {
  if (message.id === undefined) return;
  if (message.method === "initialize") {
    write({ id: message.id, result: { protocolVersion: 1, agentInfo: { name: "fake", version: "1.0.0" }, agentCapabilities: {} } });
    return;
  }
  if (message.method === "session/new") {
    write({ id: message.id, result: { sessionId: "s-1", models: { availableModels: [{ modelId: "fast", name: "Fast" }], currentModelId: "fast" } } });
    return;
  }
  write({ id: message.id, result: {} });
}
setInterval(() => {}, 1000);
`;

const OUT = resolve(import.meta.dirname, "../.openbot-build/custom-acp-agent-login-path-e2e");
const report: { passed: boolean; check?: unknown; models?: unknown; error?: string } = { passed: false };

const root = await mkdtemp(join(tmpdir(), "openbot-login-path-e2e-"));
const clients: AgentClient[] = [];
let passed = false;

try {
  const home = join(root, "home");
  const tools = join(home, "tools");
  await mkdir(tools, { recursive: true });
  await symlink(process.execPath, join(tools, INTERPRETER));
  const profile = `export PATH="${tools}:$PATH"\n`;
  for (const name of [".zprofile", ".zshrc", ".bash_profile", ".profile"]) await writeFile(join(home, name), profile);
  process.env.HOME = home;
  delete process.env.ZDOTDIR;
  if (process.platform !== "darwin") process.env.SHELL = "/bin/bash";

  process.env.PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
  if (process.env.LOGIN_PATH_CONTROL) process.env.PATH = `${tools}:${process.env.PATH}`;

  const found = await runCauseEffect(runInLoginShell(`command -v ${INTERPRETER}`));
  assert.ok(found.trim().endsWith(`/tools/${INTERPRETER}`), "Precondition: the login shell finds the interpreter.");

  const executable = join(root, "fake-acp-agent");
  await writeFile(executable, FAKE_AGENT);
  await chmod(executable, 0o755);
  const store = new CustomAgentStore({ path: join(root, "custom-agents.json"), cipher: xorCipher });
  await runCauseEffect(store.load());
  await runCauseEffect(
    store.save({ id: "alpha", name: "Alpha", command: executable, args: [], env: [], usagePrompt: null }),
  );

  const unused = () => Effect.die(new Error("Check agent changes no agent."));
  const changes = createCustomAgentChanges({
    service: {
      saveCustomAgent: unused,
      removeCustomAgent: unused,
      reloadCustomAgents: unused,
      customAgentUsage: unused,
    },
    customAgents: store,
  });
  const check = await runCauseEffect(changes.check({ command: executable, args: [], env: [] }));
  report.check = check;
  assert.equal(check.agentName, "fake", "Check agent starts the agent.");

  const driver = requireProviderDriver("acp");
  const context = {
    apiKey: () => null,
    customProviders: () => [],
    mcpServers: () => [],
    customAgents: () => store.configs(),
  };
  const cli = await runCauseEffect(driver.resolveCli());
  const client = driver.createClient(cli, 20_000, context, undefined);
  clients.push(client);
  client.start();
  const models = await runCauseEffect(client.request("model/list", {}, (value) => value));
  const text = JSON.stringify(models);
  report.models = models;
  assert.ok(text.includes('"alpha/fast"'), "The agent lists its model.");
  passed = true;
} catch (error) {
  report.error = error instanceof Error ? error.message : String(error);
} finally {
  await stopClients(clients);
  await rm(root, { recursive: true, force: true });
}

report.passed = passed;
await mkdir(OUT, { recursive: true });
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
process.exit(passed ? 0 : 1);
