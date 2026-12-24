import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { DatabaseSync, type DatabaseSyncOptions } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { isMessageReaction } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { isConversationUiBlock } from "@openbot/contracts/ui-blocks";
import { sourceTextByKey } from "@openbot/i18n/source";
import koffi from "koffi";
import { currentConversationMessagesJson } from "./database/legacy-conversation-message";
import { noteCommits } from "./database/sqlite-transaction";
import { cachedStatement } from "./database/statement-cache";
import { attemptNative, nativeLibraryPaths, requireNative } from "./native-request";
import { timeZoneOffsetsJson } from "./time-zone-offsets";

export interface StoreFailure {
  readonly message?: string;
  readonly key?: string;
  readonly params?: Record<string, string | number> | null;
  readonly reason?: string | null;
  readonly data?: unknown;
  readonly errcode?: number;
  readonly code?: string;
  readonly syscall?: string;
  readonly path?: string;
}

interface StoreReply<Value> {
  readonly value: Value;
  readonly failure?: StoreFailure;
  readonly commits?: readonly number[];
}

interface FinishedTask extends StoreReply<unknown> {
  readonly task: number;
}

const BUSY_WAIT = 10;

export interface StoreOwner {
  readonly connection: DatabaseSync;
}

export class StoreError extends Error {
  readonly reason: string | null;
  readonly data: unknown;

  constructor({ key, params, message, reason, data, errcode, ...file }: StoreFailure) {
    super(key ? sourceTextByKey(key, params ?? undefined) : (message ?? reason ?? ""));
    this.reason = reason ?? null;
    this.data = data;
    Object.assign(this, errcode === undefined ? file : { code: "ERR_SQLITE_ERROR", errcode });
  }
}

export const isStoreRefusal = (error: unknown, reason: string): error is StoreError =>
  error instanceof StoreError && error.reason === reason;

const refusalErrors = new Map<string, (text: string) => Error>();

export function setRefusalError(reason: string, create: (text: string) => Error): void {
  refusalErrors.set(reason, create);
}

function failureError(failure: StoreFailure): Error {
  const error = new StoreError(failure);
  const text = typeof error.data === "string" ? error.data : error.message;
  return refusalErrors.get(error.reason ?? "")?.(text) ?? error;
}

function libraryPath(): string {
  const path = nativeLibraryPaths("openbot_stores").find((candidate) => existsSync(candidate));
  if (!path) throw new Error("Native operation is unavailable.");
  return path;
}

export function openStoreDatabase(path: string, options?: DatabaseSyncOptions): DatabaseSync {
  const db = new DatabaseSync(path, { ...options, allowExtension: true });
  try {
    db.loadExtension(libraryPath());
    db.enableLoadExtension(false);
    db.function("openbot_time_zone", { directOnly: true }, (zone) => timeZoneOffsetsJson(String(zone)));
    db.function("openbot_date_millis", { directOnly: true }, (text) => Date.parse(String(text)));
    db.function("openbot_is_message_reaction", { directOnly: true }, (emoji) => Number(isMessageReaction(emoji)));
    db.function("openbot_is_ui_block", { directOnly: true }, (block) =>
      Number(isConversationUiBlock(JSON.parse(String(block)))),
    );
    db.function("openbot_current_messages", { directOnly: true }, currentConversationMessagesJson);
    return db;
  } catch (error) {
    db.close();
    throw error;
  }
}

export function releaseStores(db: DatabaseSync): void {
  db.prepare("SELECT openbot_store_release()").get();
}

function replied<Value>(reply: StoreReply<Value>): Value {
  if (reply.failure) throw failureError(reply.failure);
  return reply.value;
}

function replyValue<Value>(text: unknown, db?: DatabaseSync): Value {
  if (typeof text !== "string") throw new Error("Native operation is unavailable.");
  const reply: StoreReply<Value> = JSON.parse(text);
  if (db && reply.commits) noteCommits(db, reply.commits);
  return replied(reply);
}

const argumentsJson = (values: readonly unknown[]): string =>
  JSON.stringify(values.map((value) => (typeof value === "number" && !Number.isFinite(value) ? String(value) : value)));

const checkedArgumentsJson = (values: readonly unknown[]): string =>
  requireNative(attemptNative(() => argumentsJson(values)));

function methods<Methods extends object>(
  call: (name: string, input: string) => unknown,
  first: readonly unknown[],
  toJson: (values: readonly unknown[]) => string = checkedArgumentsJson,
): Methods {
  const known = new Map<string | symbol, (...input: unknown[]) => unknown>();
  return new Proxy<Methods>(Object.create(null), {
    get(_target, name) {
      if (typeof name !== "string" || name === "then") return undefined;
      const method = known.get(name) ?? ((...input) => call(name, toJson([...first, ...input])));
      known.set(name, method);
      return method;
    },
  });
}

const callDatabase = (group: string, owner: { readonly connection: DatabaseSync }) => (name: string, input: string) => {
  const db = owner.connection;
  const row = cachedStatement(db, "SELECT openbot_store(?, ?) AS reply").get(`${group}.${name}`, input);
  return replyValue(isDynamicRecord(row) ? row.reply : null, db);
};

export function databaseMethods<Methods extends object>(
  group: string,
  owner: StoreOwner,
  ...first: readonly unknown[]
): Methods {
  return methods(callDatabase(group, owner), first);
}

function openFileCall() {
  const library = koffi.load(libraryPath());
  const text = koffi.disposable("str", library.func("void openbot_stores_release_v1(void *)"));
  return library.func("openbot_stores_call_v1", text, ["str", "str"]);
}

let openedFileCall: ReturnType<typeof openFileCall> | undefined;

function fileCall() {
  openedFileCall ??= openFileCall();
  return openedFileCall;
}

const callFiles = <Value>(operation: string, input: string): Value => replyValue(fileCall()(operation, input));

export const fileMethods = <Methods extends object>(group: string, ...first: readonly unknown[]): Methods =>
  methods((name, input) => callFiles(`${group}.${name}`, input), first);

const taskOwner = randomUUID();
const runningTasks = new Map<number, (reply: FinishedTask) => void>();
let lastTask = 0;

const waitForTasks = () =>
  new Promise<string>((resolve, reject) => {
    fileCall().async("tasks.wait", argumentsJson([taskOwner]), (error: Error | null, reply: string) =>
      error ? reject(error) : resolve(reply),
    );
  });

async function deliverTasks(): Promise<void> {
  while (runningTasks.size > 0) {
    const finished = await waitForTasks().catch(() => delay(BUSY_WAIT));
    if (finished === undefined) continue;
    for (const reply of replyValue<readonly FinishedTask[]>(finished)) {
      runningTasks.get(reply.task)?.(reply);
      runningTasks.delete(reply.task);
    }
  }
}

async function runTask(operation: string, input: string): Promise<FinishedTask> {
  lastTask += 1;
  const task = lastTask;
  callFiles("tasks.start", `["${taskOwner}",${task},"${operation}",${input}]`);
  const finished = new Promise<FinishedTask>((resolve) => runningTasks.set(task, resolve));
  if (runningTasks.size === 1) void deliverTasks();
  return finished;
}

export const fileTasks = <Methods extends object>(group: string, ...first: readonly unknown[]): Methods =>
  methods(async (name, input) => replied(await runTask(`${group}.${name}`, input)), first);

export const exactDatabaseMethods = <Methods extends object>(group: string, owner: StoreOwner): Methods =>
  methods(callDatabase(group, owner), [], JSON.stringify);
