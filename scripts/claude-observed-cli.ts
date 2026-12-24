import { spawn } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import type { SDKMessage } from "@anthropic-ai/claude-agent-sdk";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { ClaudeCliInfo } from "../src/backend/cli";

export interface ClaudeLaunch {
  arguments: string[];
  environment: Record<string, string | null>;
  initialize: DynamicRecord;
}

const OBSERVED_TYPES = new Set<unknown>(["assistant", "user", "system", "result", "rate_limit_event"]);

export const launchArgument = (launch: ClaudeLaunch, name: string): string | undefined =>
  launch.arguments.find((argument) => argument.startsWith(`${name}=`))?.slice(name.length + 1);

export function withLaunchArgument(launch: ClaudeLaunch, name: string, value: string | undefined): ClaudeLaunch {
  const others = launch.arguments.filter((argument) => !argument.startsWith(`${name}=`));
  return { ...launch, arguments: value === undefined ? others : [...others, `${name}=${value}`] };
}

export const withInitializeField = (launch: ClaudeLaunch, name: string, value: unknown): DynamicRecord => ({
  ...launch.initialize,
  request: { ...(isDynamicRecord(launch.initialize.request) ? launch.initialize.request : {}), [name]: value },
});

export function launchRecord(launch: ClaudeLaunch, name: string): DynamicRecord {
  const value: unknown = JSON.parse(launchArgument(launch, name) ?? "{}");
  return isDynamicRecord(value) ? value : {};
}

const folders: string[] = [];
process.once("exit", () => {
  for (const folder of folders) rmSync(folder, { recursive: true, force: true });
});

async function bodyOf(request: IncomingMessage): Promise<string> {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(Buffer.from(chunk));
  return Buffer.concat(chunks).toString("utf8");
}

export async function observedClaude(
  cli: ClaudeCliInfo,
  onMessage: (message: SDKMessage) => void,
  changeLaunch: (launch: ClaudeLaunch) => ClaudeLaunch = (launch) => launch,
): Promise<ClaudeCliInfo> {
  const server = createServer(async (request, response) => {
    const body = JSON.parse(await bodyOf(request));
    if (request.url === "/launch") return response.end(JSON.stringify(changeLaunch(body)));
    onMessage(body);
    response.end();
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  server.unref();
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("The observer has no port.");
  const folder = mkdtempSync(join(tmpdir(), "openbot-observed-claude-"));
  folders.push(folder);
  const executable = join(folder, "claude");
  const command = [process.execPath, fileURLToPath(import.meta.url), `http://127.0.0.1:${address.port}`, cli.executable];
  const quoted = command.map((part) => `'${part.replaceAll("'", "'\\''")}'`).join(" ");
  writeFileSync(executable, `#!/bin/sh\nexec ${quoted} "$@"\n`);
  chmodSync(executable, 0o755);
  return { ...cli, executable };
}

async function runObserved(observer: string, executable: string, given: string[]): Promise<number> {
  const post = (path: string, body: string) => fetch(`${observer}${path}`, { method: "POST", body });
  if (!given.some((argument) => argument.startsWith("--input-format"))) {
    const plain = spawn(executable, given, { stdio: "inherit" });
    return new Promise((done) => plain.once("exit", (code) => done(code ?? 1)));
  }
  const input = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
  const first = await input.next();
  if (first.done) return 0;
  const requested: ClaudeLaunch = { arguments: given, environment: {}, initialize: JSON.parse(first.value) };
  const launch: ClaudeLaunch = await (await post("/launch", JSON.stringify(requested))).json();
  const environment: NodeJS.ProcessEnv = { ...process.env };
  for (const [name, value] of Object.entries(launch.environment)) {
    if (value === null) delete environment[name];
    else environment[name] = value;
  }
  const child = spawn(executable, launch.arguments, { env: environment, stdio: ["pipe", "pipe", "inherit"] });
  const exited = new Promise<number>((done) => child.once("exit", (code) => done(code ?? 1)));
  process.once("SIGTERM", () => child.kill("SIGTERM"));
  child.stdin.write(`${JSON.stringify(launch.initialize)}\n`);
  void (async () => {
    for (let next = await input.next(); !next.done; next = await input.next()) child.stdin.write(`${next.value}\n`);
    child.stdin.end();
  })();
  for await (const line of createInterface({ input: child.stdout })) {
    if (OBSERVED_TYPES.has(JSON.parse(line).type)) await post("/message", line);
    process.stdout.write(`${line}\n`);
  }
  return exited;
}

if (import.meta.main) {
  const [observer = "", executable = "", ...given] = process.argv.slice(2);
  process.exit(await runObserved(observer, executable, given));
}
