import { chmod, copyFile, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import type { Effect } from "effect";
import type { AcpProviderOptions } from "../src/backend/acp-shared";
import type { AgentClient } from "../src/backend/agent-client";
import type { AgentCliInfo } from "../src/backend/cli";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { JsonValue } from "../src/backend/native-guards-types";
import { type AppServerRequest, decodeRecordResponse, getRecord, getString } from "../src/backend/protocol";
import { ACP_CASES } from "./acp-client-case-list";

const AGENT = resolve(import.meta.dirname, "fixtures/acp-case-agent.mjs");
const STEP_LIMIT_MS = 15_000;

export type MakeAcpClient = (cli: AgentCliInfo, timeoutMs: number, options: AcpProviderOptions) => AgentClient;

export interface AcpCaseRun {
  readonly client: AgentClient;
  readonly folder: string;
  readonly events: readonly unknown[][];
  call(method: string, params?: DynamicRecord): Promise<DynamicRecord | null>;
  open(params?: DynamicRecord): Promise<string>;
  turn(threadId: string, text: string, params?: DynamicRecord): Promise<void>;
  effect(name: string, run: () => Effect.Effect<unknown, { readonly cause: unknown }> | undefined): Promise<unknown>;
  note(name: string, value: unknown): void;
  until(label: string, done: () => boolean): Promise<void>;
  ended(count: number): Promise<void>;
  pause(milliseconds: number): Promise<void>;
  agentGot(method: string, count?: number): Promise<void>;
  bridge(calls: ReadonlyArray<readonly [string, DynamicRecord]>): Promise<unknown>;
}

export interface AcpCase {
  readonly name: string;
  readonly plan: DynamicRecord;
  readonly options?: (folder: string) => Partial<AcpProviderOptions>;
  readonly answers?: Readonly<Record<string, (request: AppServerRequest) => unknown>>;
  readonly timeoutMs?: number;
  readonly executable?: string;
  readonly loose?: boolean;
  readonly run: (run: AcpCaseRun) => Promise<void>;
}

const REPLACEMENTS: ReadonlyArray<readonly [RegExp, string]> = [
  [/http:\/\/127\.0\.0\.1:\d+[^"\\\s]*/gu, "<bridge>"],
  [/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gu, "<uuid>"],
  [/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z/gu, "<time>"],
  [/Bearer [\w.-]+/gu, "Bearer <token>"],
  [/for \d+ ms/gu, "for <ms> ms"],
  [/"command":"[^"]*\/node"/gu, '"command":"<node>"'],
  [/\{"name":"PATH","value":"[^"]*"\}/gu, '{"name":"PATH","value":"<path>"}'],
  [/"(startedAt|completedAt|startedAtMs|completedAtMs|durationMs|updatedAt|createdAt)":\d+(?:\.\d+)?/gu, '"$1":0'],
];

function settled(value: unknown, folder: string): JsonValue {
  let text = JSON.stringify(value ?? null)
    .split(folder)
    .join("<folder>")
    .split(process.cwd())
    .join("<cwd>");
  for (const [pattern, shown] of REPLACEMENTS) text = text.replace(pattern, shown);
  return JSON.parse(text);
}

function joinDeltas(events: readonly unknown[][]): unknown[][] {
  const joined: unknown[][] = [];
  for (const event of events) {
    const last = joined.at(-1);
    const [kind, method, params] = event;
    if (
      kind === "notification" &&
      isString(method) &&
      method.endsWith("delta") &&
      last?.[1] === method &&
      isDynamicRecord(params) &&
      isDynamicRecord(last[2]) &&
      params.itemId === last[2].itemId &&
      isString(params.delta)
    )
      last[2] = { ...last[2], delta: `${last[2].delta}${params.delta}` };
    else joined.push([...event]);
  }
  return joined;
}

function startsBeforeUpdates(events: unknown[][]): unknown[][] {
  const results = events.filter(([kind, method]) => kind === "result" && method === "turn/start");
  if (results.length === 0) return events;
  const others = events.filter((event) => !results.includes(event));
  return others.flatMap((event) => {
    if (event[1] !== "turn/started") return [event];
    const id = getString(getRecord(event[2], "turn"), "id");
    return [event, ...results.filter(([, , result]) => getString(getRecord(result, "turn"), "id") === id)];
  });
}

export async function runAcpCase(test: AcpCase, make: MakeAcpClient, root: string): Promise<DynamicRecord> {
  const folder = join(root, test.name);
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  const executable = test.executable ?? join(folder, "case-agent.mjs");
  if (!test.executable) {
    await copyFile(AGENT, executable);
    await chmod(executable, 0o755);
  }
  const logPath = join(folder, "agent.jsonl");
  await writeFile(logPath, "");
  await writeFile(join(folder, "plan.json"), JSON.stringify(test.plan));
  const events: unknown[][] = [];
  const requests = new Map<string, number>();
  const extra = test.options?.(folder) ?? {};
  const options: AcpProviderOptions = {
    provider: "opencode",
    flavor: {},
    argv: ["acp"],
    label: "Case",
    signInMessage: "Sign in to Case.",
    ...extra,
    env: { CASE_PLAN: join(folder, "plan.json"), CASE_LOG: logPath, ...extra.env },
  };
  const client = make({ executable, version: "1.0.0", source: "system" }, test.timeoutMs ?? 10_000, options);
  client.on("notification", ({ method, params }) => events.push(["notification", method, params]));
  client.on("diagnostic", (message, origin) => events.push(["diagnostic", message, origin ?? null]));
  const listen = () => {
    client.once("exit", (error) => {
      events.push(["exit", error.name, error.message, error.cause instanceof Error ? error.cause.message : null]);
      listen();
    });
  };
  listen();
  client.on("request", (request) => {
    events.push(["request", request.method, request.params]);
    requests.set(request.method, (requests.get(request.method) ?? 0) + 1);
    const answer = test.answers?.[request.method];
    if (!answer) return;
    const result = answer(request);
    if (result instanceof Error) client.respondError(request.id, { code: -32000, message: result.message });
    else if (result !== undefined) client.respond(request.id, result);
  });
  const agentLog = async () =>
    (await readFile(logPath, "utf8"))
      .split("\n")
      .filter(Boolean)
      .map((line): unknown => JSON.parse(line));
  const waitUntil = async (label: string, done: () => boolean | Promise<boolean>) => {
    const deadline = Date.now() + STEP_LIMIT_MS;
    while (!(await done())) {
      if (Date.now() > deadline) {
        events.push(["late", label]);
        return;
      }
      await new Promise((next) => setTimeout(next, 5));
    }
  };
  const count = (method: string) => events.filter((event) => event[1] === method).length;
  const failure = (error: unknown) => {
    const cause = error instanceof Error ? error : new Error(String(error));
    return [cause.name, cause.message, "code" in cause ? cause.code : null];
  };
  const run: AcpCaseRun = {
    client,
    folder,
    events,
    call: async (method, params = {}) => {
      try {
        const result = await runCauseEffect(client.request(method, params, decodeRecordResponse));
        events.push(["result", method, result]);
        return result;
      } catch (error) {
        events.push(["failed", method, ...failure(error)]);
        return null;
      }
    },
    open: async (params = {}) => {
      const opened = await run.call("thread/start", { cwd: folder, model: "default", dynamicTools: [], ...params });
      return getString(getRecord(opened, "thread"), "id") ?? "";
    },
    turn: async (threadId, text, params = {}) => {
      const before = count("turn/completed");
      const clientTurnId = `turn-${count("turn/started") + 1}`;
      const started = await run.call("turn/start", {
        threadId,
        clientTurnId,
        input: [{ type: "text", text }],
        ...params,
      });
      if (started) await waitUntil(`turn ${text}`, () => count("turn/completed") > before);
    },
    effect: async (name, start) => {
      const work = start();
      if (!work) {
        events.push(["value", name, "missing"]);
        return null;
      }
      try {
        const value = await runCauseEffect(work);
        events.push(["value", name, value ?? null]);
        return value;
      } catch (error) {
        events.push(["failed", name, ...failure(error)]);
        return null;
      }
    },
    note: (name, value) => events.push(["value", name, value ?? null]),
    until: waitUntil,
    pause: (milliseconds) => new Promise((next) => setTimeout(next, milliseconds)),
    ended: (total) => waitUntil(`${total} ended turns`, () => count("turn/completed") >= total),
    agentGot: (method, total = 1) =>
      waitUntil(
        `${total} ${method}`,
        async () =>
          (await agentLog()).filter((entry) => isDynamicRecord(entry) && entry.method === method).length >= total,
      ),
    bridge: async (calls) => {
      const opened = (await agentLog()).filter(isDynamicRecord).findLast((entry) => entry.method === "session/new");
      const servers = getRecord(opened, "params")?.mcpServers;
      const server = (Array.isArray(servers) ? servers : [])
        .filter(isDynamicRecord)
        .find((entry) => getString(entry, "url")?.startsWith("http://127.0.0.1:"));
      if (!server) return "no bridge";
      const given = Array.isArray(server.headers) ? server.headers.filter(isDynamicRecord) : [];
      const headers = Object.fromEntries(given.map((header) => [String(header.name), String(header.value)]));
      const answers: unknown[] = [];
      for (const [id, [method, params]] of calls.entries()) {
        const response = await fetch(String(server.url), {
          method: "POST",
          headers: { ...headers, "content-type": "application/json", accept: "application/json, text/event-stream" },
          body: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
        }).catch((error: unknown) => (error instanceof Error ? error.name : "failed"));
        if (isString(response)) answers.push([method, response]);
        else {
          const text = await response.text();
          const data = text.split("\n").find((line) => line.startsWith("data: "));
          answers.push([method, response.status, data ? JSON.parse(data.slice(6)) : text]);
        }
      }
      return answers;
    },
  };
  try {
    client.start();
    await test.run(run);
  } catch (error) {
    events.push(["threw", ...failure(error)]);
  } finally {
    await runCauseEffect(client.stop()).catch((error: unknown) => events.push(["stop failed", ...failure(error)]));
  }
  events.push(["value", "running", client.running]);
  const agent = await agentLog();
  const files = (await readdir(folder)).filter((name) => !name.startsWith("agent.") && name !== "plan.json").sort();
  const shown = joinDeltas(startsBeforeUpdates(events)).map((event) => JSON.parse(JSON.stringify(event)));
  return {
    events: settled(test.loose ? shown.filter((event) => event[0] !== "diagnostic") : shown, folder),
    agent: settled(agent, folder),
    files,
  };
}

export async function runAcpCases(
  make: MakeAcpClient,
  root: string,
  names: ReadonlySet<string> | null = null,
): Promise<Record<string, DynamicRecord>> {
  const results: Record<string, DynamicRecord> = {};
  for (const test of ACP_CASES) {
    if (names && !names.has(test.name)) continue;
    results[test.name] = await runAcpCase(test, make, root);
  }
  return results;
}
