import { existsSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceTextByKey } from "@openbot/i18n/source";
import { noteCommits } from "./database/sqlite-transaction";
import { cachedStatement } from "./database/statement-cache";
import { nativeJson, nativeLibraryPaths } from "./native-request";

interface StoreFailure {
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

function libraryPath(): string {
  const path = nativeLibraryPaths("openbot_stores").find((candidate) => existsSync(candidate));
  if (!path) throw new Error("Native operation is unavailable.");
  return path;
}

export function openStoreDatabase(path: string): DatabaseSync {
  const db = new DatabaseSync(path, { allowExtension: true });
  try {
    db.loadExtension(libraryPath());
    db.enableLoadExtension(false);
    return db;
  } catch (error) {
    db.close();
    throw error;
  }
}

export function releaseStores(db: DatabaseSync): void {
  db.prepare("SELECT openbot_store_release()").get();
}

function replyValue<Value>(text: unknown, db: DatabaseSync): Value {
  if (typeof text !== "string") throw new Error("Native operation is unavailable.");
  const reply: StoreReply<Value> = JSON.parse(text);
  if (reply.commits) noteCommits(db, reply.commits);
  if (reply.failure) throw new StoreError(reply.failure);
  return reply.value;
}

function methods<Methods extends object>(
  call: (name: string, input: string) => unknown,
  first: readonly unknown[],
): Methods {
  const known = new Map<string | symbol, (...input: unknown[]) => unknown>();
  return new Proxy<Methods>(Object.create(null), {
    get(_target, name) {
      if (typeof name !== "string" || name === "then") return undefined;
      const method = known.get(name) ?? ((...input) => call(name, nativeJson([...first, ...input])));
      known.set(name, method);
      return method;
    },
  });
}

export function databaseMethods<Methods extends object>(
  group: string,
  owner: { readonly connection: DatabaseSync },
  ...first: readonly unknown[]
): Methods {
  return methods((name, input) => {
    const db = owner.connection;
    const row = cachedStatement(db, "SELECT openbot_store(?, ?) AS reply").get(`${group}.${name}`, input);
    return replyValue(isDynamicRecord(row) ? row.reply : null, db);
  }, first);
}
