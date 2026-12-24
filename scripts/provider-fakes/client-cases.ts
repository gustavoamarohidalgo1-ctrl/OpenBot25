import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { AgentClient } from "../../src/backend/agent-client";
import type { AgentCliInfo } from "../../src/backend/cli";
import { runCauseEffect } from "../../src/backend/effect-boundary";
import { getRecord, getString, isRecord } from "../../src/backend/protocol";
import { installFakeAgent, readJsonl } from "./host";

export type ScriptedAction =
  | { reply: unknown }
  | { fail: unknown }
  | { notify: string; params: unknown }
  | { ask: string; id: unknown; params: unknown }
  | { raw: string }
  | { stderr: string }
  | { wait: number }
  | { ignoreTerm: true }
  | { child: "plain" | "stubborn" }
  | { signal: NodeJS.Signals }
  | { exit: number };

export interface ScriptedProvider {
  jsonrpc?: boolean;
  env?: string[];
  boot?: ScriptedAction[];
  staysOpen?: boolean;
  onTerm?: ScriptedAction[];
  on: Record<string, ScriptedAction[][]>;
}

export interface ClientCase<Options> {
  name: string;
  script: ScriptedProvider;
  options?: Options;
  run(play: CasePlay): Promise<void>;
}

export interface CaseResult {
  results: unknown[];
  events: unknown[];
  diagnostics: unknown[];
  wire: unknown[];
}

interface CaseFailure {
  readonly failed: string;
  readonly code?: unknown;
}

type PlainLeaf = string | number | boolean | null | undefined;
type PlainValue = PlainLeaf | PlainValue[] | DynamicRecord;

type CreateClient<Options> = (
  cli: AgentCliInfo,
  options: Options | undefined,
  env: Record<string, string>,
) => AgentClient;

const DEADLINE_MS = 10_000;
const WORKERS = 3;
const LONG_TEXT = 200;
const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gu;

function failure(error: unknown): CaseFailure {
  const cause = error instanceof Error && error.name.endsWith("OperationError") ? error.cause : error;
  if (!(cause instanceof Error)) return { failed: String(cause) };
  return { failed: `${cause.name}: ${cause.message}`, ...("code" in cause ? { code: cause.code } : {}) };
}

function onEveryExit(client: AgentClient, listener: (error: Error) => void): void {
  client.once("exit", (error) => {
    onEveryExit(client, listener);
    listener(error);
  });
}

export class CasePlay {
  readonly results: unknown[] = [];
  readonly events: DynamicRecord[] = [];
  readonly diagnostics: unknown[] = [];
  readonly answers = new Map<string, unknown[]>();
  thread = "";

  constructor(
    readonly client: AgentClient,
    readonly directory: string,
    readonly wireFile: string,
  ) {
    client.on("notification", ({ method, params }) => this.events.push({ method, params }));
    client.on("diagnostic", (message, origin) =>
      this.diagnostics.push(origin?.duringStop ? { message, origin } : message),
    );
    onEveryExit(client, (error) => this.events.push({ exit: `${error.name}: ${error.message}` }));
    client.on("request", ({ id, method, params, signal }) => {
      this.events.push({ request: method, params });
      signal?.addEventListener("abort", () => this.events.push({ aborted: method }), { once: true });
      const answer = this.answers.get(method)?.shift();
      if (answer === undefined) return;
      if (isRecord(answer) && isRecord(answer.error))
        client.respondError(id, { code: -1, message: String(answer.error.message) });
      else client.respond(id, answer);
    });
  }

  async call(method: string, params: unknown = {}, timeoutMs?: number): Promise<unknown> {
    try {
      const result = await runCauseEffect(this.client.request(method, params, (value) => value, timeoutMs));
      this.results.push({ [method]: result });
      return result;
    } catch (error) {
      this.results.push({ [method]: failure(error) });
      return undefined;
    }
  }

  async open(params: DynamicRecord = {}): Promise<string> {
    const started = await this.call("thread/start", { cwd: this.directory, ...params });
    this.thread = getString(getRecord(started, "thread"), "id") ?? "";
    return this.thread;
  }

  turn(text: string, params: DynamicRecord = {}, timeoutMs?: number): Promise<unknown> {
    const input = [{ type: "text", text }];
    return this.call("turn/start", { threadId: this.thread, input, ...params }, timeoutMs);
  }

  async history(items: "full" | "none" = "full", take = Number.POSITIVE_INFINITY, thread = this.thread): Promise<void> {
    const fragments: unknown[] = [];
    try {
      const read = this.client.readHistory?.({ threadId: thread, items }, (fragment) =>
        Effect.sync(() => {
          fragments.push(fragment);
          return fragments.length < take;
        }),
      );
      if (read) await runCauseEffect(read);
      this.results.push({ history: fragments });
    } catch (error) {
      this.results.push({ history: fragments, ...failure(error) });
    }
  }

  async attempt<Value>(
    label: string,
    run: (client: AgentClient) => Effect.Effect<Value, { readonly cause: unknown }> | undefined,
  ): Promise<void> {
    try {
      const effect = run(this.client);
      this.results.push({ [label]: effect ? ((await runCauseEffect(effect)) ?? null) : "missing" });
    } catch (error) {
      this.results.push({ [label]: failure(error) });
    }
  }

  async release(thread = this.thread, resumes?: boolean): Promise<void> {
    await this.attempt("release", (client) => client.releaseThread?.(thread, resumes));
  }

  async stop(): Promise<void> {
    await runCauseEffect(this.client.stop());
  }

  note(value: unknown): void {
    this.results.push(value);
  }

  async until(name: string, count = 1): Promise<void> {
    const seen = () =>
      this.events.filter((event) => event.method === name || event.request === name || name in event).length;
    await this.wait(() => seen() >= count, `${count} ${name}`);
  }

  async untilWire(method: string, count = 1): Promise<void> {
    const sent = (entry: unknown) => isRecord(entry) && (entry.method ?? ("id" in entry ? "answer" : null)) === method;
    await this.wait(
      async () => (await readJsonl(this.wireFile)).filter(sent).length >= count,
      `${count} ${method} on the wire`,
    );
  }

  async wait(ready: () => boolean | Promise<boolean>, label: string): Promise<void> {
    const deadline = Date.now() + DEADLINE_MS;
    while (!(await ready())) {
      if (Date.now() > deadline) {
        this.results.push({ timedOut: label });
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
  }
}

function shortened(text: string): string {
  if (text.length <= LONG_TEXT) return text;
  return `${text.slice(0, LONG_TEXT)}… ${text.length} ${createHash("sha256").update(text).digest("hex").slice(0, 16)}`;
}

function isPlainLeaf(value: unknown): value is PlainLeaf {
  return value === null || ["string", "number", "boolean", "undefined"].includes(typeof value);
}

function normalizer(directory: string): (value: unknown) => PlainValue {
  const ids = new Map<string, string>();
  const text = (value: string) =>
    shortened(
      value
        .replaceAll(directory, "<dir>")
        .replace(/(127\.0\.0\.1|localhost):\d+/gu, "$1:<port>")
        .replace(UUID, (id) => {
          const known = ids.get(id) ?? `<id${ids.size + 1}>`;
          ids.set(id, known);
          return known;
        }),
    );
  const walk = (value: unknown): PlainValue => {
    if (isRecord(value) && isRecord(value.mcpServers))
      return { ...value, mcpServers: Object.keys(value.mcpServers).sort() };
    if (typeof value === "string") return text(value);
    if (Array.isArray(value)) return value.map(walk);
    if (!isRecord(value)) {
      assert.ok(isPlainLeaf(value), `A case value must be plain data, not a ${typeof value}.`);
      return value;
    }
    const entries = Object.entries(value).filter(([, entry]) => entry !== undefined);
    return Object.fromEntries(
      entries.sort(([a], [b]) => (a < b ? -1 : 1)).map(([key, entry]) => [text(key), walk(entry)]),
    );
  };
  return walk;
}

export async function runClientCase<Options>(
  test: ClientCase<Options>,
  root: string,
  createClient: CreateClient<Options>,
): Promise<CaseResult> {
  const directory = join(root, test.name.replaceAll(/[^a-z0-9]+/giu, "-"));
  await rm(directory, { recursive: true, force: true });
  await mkdir(directory, { recursive: true });
  const script = join(directory, "script.json");
  const wireFile = join(directory, "wire.jsonl");
  const executable = join(directory, "fake-provider");
  await writeFile(script, JSON.stringify(test.script));
  await writeFile(wireFile, "");
  await installFakeAgent(executable, "scripted", { FAKE_SCRIPT: script, FAKE_LOG: wireFile });
  const client = createClient({ executable, version: "0.0.0-e2e", source: "system" }, test.options, {
    PATH: process.env.PATH ?? "",
    HOME: directory,
    TMPDIR: process.env.TMPDIR ?? "",
  });
  const play = new CasePlay(client, directory, wireFile);
  client.start();
  try {
    await test.run(play);
    play.note({ running: client.running });
  } finally {
    await play.stop();
  }
  const normalize = normalizer(directory);
  const { results, events, diagnostics } = play;
  const wire = await readJsonl(wireFile);
  const { results: a, events: b, wire: c, diagnostics: d } = Object(normalize({ results, events, wire, diagnostics }));
  return { results: a, events: b, diagnostics: d, wire: c };
}

export async function runClientCases<Options>(
  cases: readonly ClientCase<Options>[],
  root: string,
  createClient: CreateClient<Options>,
): Promise<Map<string, CaseResult>> {
  await mkdir(root, { recursive: true });
  const waiting = [...cases];
  const results = new Map<string, CaseResult>();
  const work = async () => {
    for (let test = waiting.shift(); test; test = waiting.shift())
      results.set(test.name, await runClientCase(test, root, createClient));
  };
  await Promise.all(Array.from({ length: WORKERS }, work));
  return results;
}

export async function compareWithRecording<Options>(
  provider: string,
  cases: readonly ClientCase<Options>[],
  createClient: CreateClient<Options>,
): Promise<void> {
  const directory = resolve(import.meta.dirname, `../../.openbot-build/${provider}-client-cases-e2e`);
  const fixture = resolve(import.meta.dirname, `../fixtures/${provider}-client-cases.json`);
  const recorded: Record<string, CaseResult> = JSON.parse(await readFile(fixture, "utf8"));
  const only = process.argv[2] ?? "";
  const selected = cases.filter((test) => test.name.includes(only));
  const results = await runClientCases(selected, directory, createClient);
  const differences: { name: string; error: string }[] = [];
  const compared = { cases: selected.length, results: 0, events: 0, diagnostics: 0, wire: 0 };
  for (const { name } of selected) {
    const actual = results.get(name);
    const expected = recorded[name];
    try {
      assert.ok(actual && expected, "The case has no recorded answer.");
      assert.deepEqual(actual, expected);
      compared.results += expected.results.length;
      compared.events += expected.events.length;
      compared.diagnostics += expected.diagnostics.length;
      compared.wire += expected.wire.length;
    } catch (error) {
      differences.push({ name, error: error instanceof Error ? error.message : String(error) });
    }
  }
  if (!only) assert.deepEqual(Object.keys(recorded).sort(), cases.map((test) => test.name).sort());
  const report = { ok: differences.length === 0, compared, differences };
  await writeFile(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report, null, 1)}\n`);
  process.exit(report.ok ? 0 : 1);
}
