import { mkdir, mkdtemp, readdir, realpath, rm, stat, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import {
  type AgentClient,
  MissingPiSessionError,
  ProviderTurnActiveError,
  RequestTimeoutError,
} from "../../src/backend/agent-client";
import type { AgentCliInfo } from "../../src/backend/cli";
import { runCauseEffect } from "../../src/backend/effect-boundary";
import type { PiProviderOptions } from "../../src/backend/pi-daemon-client";
import { type AppServerRequest, getRecord, getString } from "../../src/backend/protocol";
import { installFakeAgent, readJsonl } from "./host";
import type { PiPlan } from "./pi-plan";

export type CreatePiClient = (cli: AgentCliInfo, options: PiProviderOptions) => AgentClient;
type Answer = (request: AppServerRequest, client: AgentClient) => void;

export interface PiScenario {
  name: string;
  plan?: PiPlan;
  options?: (session: PiSession) => PiProviderOptions;
  answer?: Answer;
  fastTimers?: boolean;
  missingCli?: boolean;
  run: (session: PiSession) => Promise<void>;
}

const DEADLINE_MS = 20_000;
const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gu;
const SAFE_ANSWER: Answer = (request, client) => client.respondError(request.id, { code: -1, message: "no answer" });

function isAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function errorKind(error: unknown): string {
  if (error instanceof RequestTimeoutError) return "timeout";
  if (error instanceof ProviderTurnActiveError) return "turnActive";
  if (error instanceof MissingPiSessionError) return "missingSession";
  return "error";
}

export class PiSession {
  readonly calls: unknown[] = [];
  readonly events: unknown[] = [];
  readonly diagnostics: unknown[] = [];
  readonly history: unknown[] = [];
  readonly notes: Record<string, unknown> = {};
  readonly questions: AppServerRequest[] = [];
  started = 0;
  completed = 0;
  exits = 0;
  client!: AgentClient;
  threadId = "";
  answer: Answer = SAFE_ANSWER;
  releaseSave: () => void = () => undefined;
  readonly saveReleased = new Promise<void>((resume) => {
    this.releaseSave = resume;
  });

  constructor(readonly dir: string) {}

  attach(client: AgentClient): void {
    this.client = client;
    client.on("notification", ({ method, params }) => {
      this.events.push({ method, params });
      if (method === "turn/started") this.started += 1;
      if (method === "turn/completed") this.completed += 1;
    });
    client.on("request", (request) => {
      const { id: _id, ...content } = request;
      this.events.push({ request: content });
      this.questions.push(request);
      this.answer(request, client);
    });
    client.on("diagnostic", (message, origin) =>
      this.diagnostics.push({ message, duringStop: origin?.duringStop === true }),
    );
    client.once("exit", (error) => {
      this.exits += 1;
      this.events.push({ exit: error.message });
    });
    client.start();
  }

  async request(method: string, params: unknown = {}, timeoutMs?: number): Promise<unknown> {
    try {
      const result = await runCauseEffect(this.client.request(method, params, (value) => value, timeoutMs));
      this.calls.push({ method, result });
      return result;
    } catch (error) {
      this.calls.push({
        method,
        failed: errorKind(error),
        message: error instanceof Error ? error.message : String(error),
      });
      return null;
    }
  }

  async start(params: Record<string, unknown> = {}): Promise<string> {
    const result = await this.request("thread/start", { cwd: this.dir, ...params });
    this.threadId = getString(getRecord(result, "thread"), "id") ?? "";
    return this.threadId;
  }

  prompt(text: string, more: Record<string, unknown> = {}): Promise<unknown> {
    return this.request("turn/start", {
      threadId: this.threadId,
      clientTurnId: `turn-${text.split(" ")[0]}`,
      input: [{ type: "text", text }],
      ...more,
    });
  }

  async turn(text: string, more: Record<string, unknown> = {}): Promise<void> {
    const total = this.completed + 1;
    await this.prompt(text, more);
    await this.until(() => this.completed >= total, `the turn ${text}`);
  }

  async until(ready: () => boolean | Promise<boolean>, what: string): Promise<void> {
    const deadline = performance.now() + DEADLINE_MS;
    while (!(await ready())) {
      if (performance.now() > deadline) throw new Error(`Timed out: ${what}. ${JSON.stringify(this.result(), null, 1)}`);
      await new Promise((resume) => setTimeout(resume, 10));
    }
  }

  commands(process: number): Promise<Record<string, unknown>[]> {
    return readJsonl<Record<string, unknown>>(join(this.dir, "processes", String(process), "log.jsonl"));
  }

  async received(process: number, type: string, total = 1): Promise<void> {
    await this.until(async () => {
      const entries = await this.commands(process);
      return entries.filter(({ command }) => isDynamicRecord(command) && command.type === type).length >= total;
    }, `${type} in process ${process}`);
  }

  async ended(process: number): Promise<void> {
    await this.until(async () => {
      const entries = await this.commands(process);
      return entries.some((entry) => "closed" in entry || "exit" in entry || "signal" in entry);
    }, `the end of process ${process}`);
  }

  async toolEnded(process: number): Promise<void> {
    const entries = await this.commands(process);
    const pid = entries.map(({ tool }) => tool).find(isNumber);
    if (pid === undefined) throw new Error("The tool did not start.");
    await this.until(() => !isAlive(pid), "the end of the tool");
  }

  async fileState(path: string): Promise<unknown> {
    const info = await stat(path).catch(() => null);
    return info ? { size: info.size, mode: (info.mode & 0o777).toString(8) } : null;
  }

  async processes(): Promise<unknown[]> {
    const names = await readdir(join(this.dir, "processes"));
    return Promise.all(
      names
        .map(Number)
        .sort((left, right) => left - right)
        .map(async (number) => {
          const [first, ...rest] = await this.commands(number);
          return {
            ...first,
            commands: rest.flatMap((entry) => ("command" in entry ? [entry.command] : [])),
          };
        }),
    );
  }

  result() {
    const { calls, events, diagnostics, history, notes } = this;
    return { calls, events, diagnostics, history, notes };
  }
}

function normalize(value: unknown, places: readonly (readonly [string, string])[], key = ""): unknown {
  if (isString(value)) {
    let text = value;
    for (const [path, name] of places) text = text.replaceAll(path, name);
    return text
      .replace(UUID, "<uuid>")
      .replace(/openbot-pi-[A-Za-z0-9]{6}/gu, "openbot-pi-<random>")
      .replace(/sent nothing for \d+ ms/u, "sent nothing for <n> ms");
  }
  if (Array.isArray(value)) return value.map((item) => normalize(item, places));
  if (isDynamicRecord(value))
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .filter((name) => value[name] !== undefined)
        .map((name) => [name, normalize(value[name], places, name)]),
    );
  return key === "startedAt" && typeof value === "number" && value > 1_750_000_000 ? "<now>" : value;
}

export async function runPiScenario(
  scenario: PiScenario,
  create: CreatePiClient,
  createFast: CreatePiClient,
): Promise<unknown> {
  const dir = await realpath(await mkdtemp(join(tmpdir(), "pi-scenario-")));
  const session = new PiSession(dir);
  try {
    await mkdir(join(dir, "processes"));
    await mkdir(join(dir, "sessions"));
    await writeFile(join(dir, "plan.json"), JSON.stringify(scenario.plan ?? {}));
    const executable = join(dir, "bin", "pi");
    if (!scenario.missingCli) await installFakeAgent(executable, "pi-scripted", { FAKE_PI_DIR: dir });
    if (scenario.answer) session.answer = scenario.answer;
    session.attach(
      (scenario.fastTimers ? createFast : create)(
        { executable, version: "1.6.0", source: "managed" },
        { discoveryCwd: () => dir, ...scenario.options?.(session) },
      ),
    );
    await scenario.run(session);
    await runCauseEffect(session.client.stop());
    const processes = await session.processes();
    return normalize(JSON.parse(JSON.stringify({ ...session.result(), processes })), [
      [dir, "<dir>"],
      [homedir(), "<home>"],
    ]);
  } finally {
    await runCauseEffect(session.client.stop()).catch(() => undefined);
    await rm(dir, { recursive: true, force: true });
  }
}
