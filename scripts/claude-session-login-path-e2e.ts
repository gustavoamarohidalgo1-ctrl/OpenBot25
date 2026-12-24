import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, isAbsolute, join, resolve } from "node:path";
import { Effect } from "effect";
import type { AgentClient } from "../src/backend/agent-client";
import { createClaudeAgentClient } from "../src/backend/claude-daemon-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { ProviderClientOperationError } from "../src/backend/provider-client-effects";
import { providerFailure } from "../src/backend/provider-client-effects";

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

const OUT = resolve(import.meta.dirname, "../.openbot-build/claude-session-login-path-e2e");
const report: { passed: boolean; sessionPath?: string; error?: string } = { passed: false };

const root = await mkdtemp(join(tmpdir(), "openbot-claude-login-path-e2e-"));
let client: AgentClient | null = null;
let passed = false;

try {
  const home = join(root, "home");
  const tools = join(home, "tools");
  await mkdir(tools, { recursive: true });
  const profile = `export PATH="${tools}:$PATH"\n`;
  for (const name of [".zprofile", ".zshrc", ".bash_profile", ".profile"]) await writeFile(join(home, name), profile);
  process.env.HOME = home;
  delete process.env.ZDOTDIR;
  if (process.platform !== "darwin") process.env.SHELL = "/bin/bash";

  process.env.PATH = "/usr/bin:/bin:/usr/sbin:/sbin";

  const shellPath = await runCauseEffect(runInLoginShell('printf %s "$PATH"'));
  assert.ok(shellPath.includes(tools), "Precondition: the login shell puts the tool folder on PATH.");

  const recorded = join(root, "session-path.txt");
  const executable = join(root, "claude");
  await writeFile(
    executable,
    `#!/bin/sh\nprintf %s "$PATH" > "${recorded}.tmp"\nmv "${recorded}.tmp" "${recorded}"\nexec cat > /dev/null\n`,
  );
  await chmod(executable, 0o755);
  const workspace = join(root, "workspace");
  await mkdir(workspace);

  client = createClaudeAgentClient({ executable, version: "2.1.302", source: "system" });
  client.start();
  await runCauseEffect(client.request("thread/start", { cwd: workspace, persistSession: false }, (value) => value));

  const sessionPath = await new Promise<string>((done, fail) => {
    let expired = false;
    const deadline = setTimeout(() => {
      expired = true;
      fail(new Error("The Claude process did not start."));
    }, 10_000);
    const poll = () =>
      readFile(recorded, "utf8").then(
        (text) => {
          clearTimeout(deadline);
          done(text);
        },
        () => {
          if (!expired) setTimeout(poll, 50);
        },
      );
    poll();
  });
  report.sessionPath = sessionPath;
  assert.ok(sessionPath.split(":").includes(tools), "The Claude session starts with the login-shell folder.");
  passed = true;
} catch (error) {
  report.error = error instanceof Error ? error.message : String(error);
} finally {
  if (client) await runCauseEffect(client.stop()).catch(() => undefined);
  await rm(root, { recursive: true, force: true });
}

report.passed = passed;
await mkdir(OUT, { recursive: true });
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
process.exit(passed ? 0 : 1);
