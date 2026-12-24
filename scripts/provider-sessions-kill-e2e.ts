import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { databaseRow, databaseRows, requiredNumberColumn } from "../src/backend/database/database-rows";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import {
  type PreparedBindProviderSession,
  type ProviderSession,
  prepareBindProviderSession,
} from "../src/backend/database/provider-sessions";
import { databaseRequest } from "../src/backend/native-process-reply";

type Source = { databasePath: string; nativePath: string };
const runSessions = <T,>(source: Source, operation: string, fields: object) =>
  databaseRequest(source, "provider sessions", { operation, ...fields }, (result: T) => result);
const bindPreparedProviderSessionInNativeProcess = (source: Source, prepared: PreparedBindProviderSession) =>
  runSessions<ProviderSession>(source, "bindProviderSession", prepared);

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-sessions-kill-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-provider-sessions.exe" : "openbot-provider-sessions",
);
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const SUBSET_TABLES = [
  "orchestration_command_receipts",
  "orchestration_events",
  "projection_provider_sessions",
  "projection_thread_summaries",
];

type DumpValue = string | number | boolean | null | DumpValue[] | { [key: string]: DumpValue };

function exists(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

function isDumpValue(value: unknown): value is DumpValue {
  if (value === null || typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return true;
  }
  if (Array.isArray(value)) return value.every((entry) => isDumpValue(entry));
  return isDynamicRecord(value) && Object.values(value).every((entry) => isDumpValue(entry));
}

function normalizeJson(value: DumpValue): DumpValue {
  if (typeof value === "string") return UUID_PATTERN.test(value) ? "<uuid>" : value;
  if (Array.isArray(value)) return value.map((entry) => normalizeJson(entry));
  if (typeof value === "object" && value !== null) {
    const out: { [key: string]: DumpValue } = {};
    for (const key of Object.keys(value).sort()) {
      if (key === "createdAt" || key === "updatedAt") {
        out[key] = "<ts>";
        continue;
      }
      const entry = value[key];
      if (entry !== undefined) out[key] = normalizeJson(entry);
    }
    return out;
  }
  return value;
}

function stable(value: DumpValue): string {
  return JSON.stringify(normalizeJson(value));
}

function parseDumpJson(text: string): DumpValue | null {
  try {
    const parsed = JSON.parse(text);
    return isDumpValue(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function normalizeCell(column: string, value: unknown): DumpValue {
  if (column === "event_id" || column.endsWith("_at")) return "<excluded>";
  if (column === "command_id" && typeof value === "string") {
    return value
      .replace(/^(conversation|mailbox|provider-session:deactivate:[^:]+:).*$/, "$1<random>")
      .replace(/[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/gi, "<uuid>");
  }
  if (value instanceof Uint8Array) return { blobHex: Buffer.from(value).toString("hex") };
  if (typeof value === "bigint") return `bigint:${value.toString()}`;
  if (typeof value === "string" && (value.startsWith("{") || value.startsWith("["))) {
    return parseDumpJson(value) ?? value;
  }
  if (value === null || typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return value;
  }
  return String(value);
}

function dumpSubset(db: DatabaseSync): { [table: string]: { [column: string]: DumpValue }[] } {
  const out: { [table: string]: { [column: string]: DumpValue }[] } = {};
  for (const table of SUBSET_TABLES) {
    const rows = databaseRows(db.prepare(`SELECT * FROM "${table}"`).all()).map((row) => {
      const normalized: { [column: string]: DumpValue } = {};
      for (const column of Object.keys(row)) normalized[column] = normalizeCell(column, row[column]);
      return normalized;
    });
    rows.sort((a, b) => stable(a).localeCompare(stable(b)));
    out[table] = rows;
  }
  return out;
}

function chief(): AgentSummary {
  return {
    id: "chief",
    provider: "codex",
    name: "Chief",
    title: "Coordinator",
    description: "",
    notifications: true,
    model: "gpt-5.6-luna",
    reasoningEffort: "medium",
    threadId: "openbot-thread-chief",
    workspacePath: "/tmp/openbot-chief",
    preview: "42",
    updatedAt: "2026-08-18T10:00:01.000Z",
    avatarSeed: "chief",
    avatarHue: null,
    avatarUrl: null,
  };
}

mkdirSync(OUT, { recursive: true });
if (!exists(BINARY)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-provider-sessions",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The provider sessions binary did not build.");
}

async function seedDatabase(): Promise<{ root: string; databasePath: string }> {
  const root = await mkdtemp(join(tmpdir(), "openbot-provider-sessions-kill-"));
  const database = new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  database.replaceAgents("cmd-agents-1", [chief()], "agents.imported");
  const databasePath = database.path;
  database.close();
  return { root, databasePath };
}

const prepared = prepareBindProviderSession({
  threadId: "openbot-thread-chief",
  provider: "codex",
  externalSessionId: "ext-kill",
  model: "m1",
  effort: "low",
});

const control = await seedDatabase();
await Effect.runPromise(
  bindPreparedProviderSessionInNativeProcess({ databasePath: control.databasePath, nativePath: BINARY }, prepared),
);
const controlDb = new DatabaseSync(control.databasePath);
const afterDump = stable(dumpSubset(controlDb));
controlDb.close();

function assertOpenIntegrity(databasePath: string): void {
  const db = new DatabaseSync(databasePath);
  try {
    const quick = databaseRows(db.prepare("PRAGMA quick_check(20)").all());
    assert.deepEqual(
      quick.map((row) => row.quick_check),
      ["ok"],
      "quick_check must pass after kill",
    );
    const violations = databaseRows(db.prepare("PRAGMA foreign_key_check").all());
    assert.equal(violations.length, 0, "foreign_key_check must pass after kill");
  } finally {
    db.close();
  }
}

function assertBindInvariant(databasePath: string): boolean {
  const db = new DatabaseSync(databasePath);
  try {
    const countOf = (sql: string, param: string): number => {
      const row = databaseRow(db.prepare(sql).get(param));
      assert.ok(row);
      return requiredNumberColumn(row, "count");
    };
    const events = {
      count: countOf("SELECT COUNT(*) AS count FROM orchestration_events WHERE command_id = ?", prepared.commandId),
    };
    const receipts = {
      count: countOf(
        "SELECT COUNT(*) AS count FROM orchestration_command_receipts WHERE command_id = ?",
        prepared.commandId,
      ),
    };
    const sessions = {
      count: countOf("SELECT COUNT(*) AS count FROM projection_provider_sessions WHERE id = ?", prepared.session.id),
    };
    const present = [events.count > 0, receipts.count > 0, sessions.count > 0];
    assert.ok(
      present.every((flag) => flag === present[0]),
      `bind invariant broken: events=${events.count} receipts=${receipts.count} sessions=${sessions.count}`,
    );
    return present[0] ?? false;
  } finally {
    db.close();
  }
}

async function lockedKillAttempt(): Promise<{ committed: boolean; dumpHash: string }> {
  const seeded = await seedDatabase();
  const beforeDb = new DatabaseSync(seeded.databasePath);
  const beforeDump = stable(dumpSubset(beforeDb));
  beforeDb.exec("BEGIN IMMEDIATE");
  const child = spawn(BINARY, [], { stdio: ["pipe", "pipe", "pipe"] });
  const exited = new Promise<{ code: number | null; signal: NodeJS.Signals | null }>((resolvePromise) => {
    child.once("close", (code, signal) => resolvePromise({ code, signal }));
  });
  child.stdin?.write(
    `${JSON.stringify({
      databasePath: seeded.databasePath,
      operation: "bindProviderSession",
      commandId: prepared.commandId,
      eventId: prepared.eventId,
      now: prepared.now,
      session: prepared.session,
    })}\n`,
  );
  child.stdin?.end();
  await new Promise((resolvePromise) => setTimeout(resolvePromise, 400));
  assert.equal(child.killed, false, "child must still be blocked on the write lock");
  child.kill("SIGKILL");
  const exit = await exited;
  assert.equal(exit.signal, "SIGKILL", "child must die by SIGKILL");
  beforeDb.exec("ROLLBACK");
  beforeDb.close();
  assertOpenIntegrity(seeded.databasePath);
  const committed = assertBindInvariant(seeded.databasePath);
  const db = new DatabaseSync(seeded.databasePath);
  const dumpAfter = stable(dumpSubset(db));
  db.close();
  assert.equal(dumpAfter, beforeDump, "locked kill must leave the pre-operation dump");
  assert.equal(committed, false);
  return { committed, dumpHash: createHash("sha256").update(dumpAfter).digest("hex") };
}

async function immediateKillAttempt(delayMs: number): Promise<boolean> {
  const seeded = await seedDatabase();
  const beforeDb = new DatabaseSync(seeded.databasePath);
  const beforeDump = stable(dumpSubset(beforeDb));
  beforeDb.close();
  const reopened = new OpenBotDatabase(seeded.root);
  await Effect.runPromise(Effect.result(reopened.initialize()).pipe(Effect.asVoid));
  const checkDb = new DatabaseSync(seeded.databasePath);
  const beforeReopen = stable(dumpSubset(checkDb));
  assert.equal(beforeReopen, beforeDump, "reopen alone must not change the dump");
  checkDb.close();
  reopened.close();

  const child = spawn(BINARY, [], { stdio: ["pipe", "pipe", "pipe"] });
  const exited = new Promise<{ code: number | null; signal: NodeJS.Signals | null }>((resolvePromise) => {
    child.once("close", (code, signal) => resolvePromise({ code, signal }));
  });
  child.stdin?.write(
    `${JSON.stringify({
      databasePath: seeded.databasePath,
      operation: "bindProviderSession",
      commandId: prepared.commandId,
      eventId: prepared.eventId,
      now: prepared.now,
      session: prepared.session,
    })}\n`,
  );
  child.stdin?.end();
  const timer = setTimeout(() => child.kill("SIGKILL"), delayMs);
  const exit = await exited;
  clearTimeout(timer);
  void exit;
  const reopenedAfter = new OpenBotDatabase(seeded.root);
  await Effect.runPromise(Effect.result(reopenedAfter.initialize()).pipe(Effect.asVoid));
  reopenedAfter.close();
  assertOpenIntegrity(seeded.databasePath);
  const committed = assertBindInvariant(seeded.databasePath);
  const db = new DatabaseSync(seeded.databasePath);
  const dumpAfter = stable(dumpSubset(db));
  db.close();
  assert.ok(
    dumpAfter === beforeDump || dumpAfter === afterDump,
    "dump after kill must equal the pre-operation or post-operation dump",
  );
  assert.equal(dumpAfter === afterDump, committed, "committed flag must match the dump side");
  return committed;
}

const locked = await lockedKillAttempt();
const immediateOutcomes: boolean[] = [];
for (const delay of [0, 1, 3, 6, 12, 25]) {
  immediateOutcomes.push(await immediateKillAttempt(delay));
}

const report = {
  passed: true,
  lockedKill: locked,
  immediateKills: immediateOutcomes,
  controlHash: createHash("sha256").update(afterDump).digest("hex"),
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
