import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync, type SQLInputValue } from "node:sqlite";
import type { AgentSummary } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect, Schema } from "effect";
import { databaseRows } from "../src/backend/database/database-rows";
import type { ReleasedDatabaseCase } from "../src/backend/migration-harness";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const { releasedCasesNative } = harnessOperations;

const HARNESS_APPLIED_AT = "2026-11-01T09:00:00.000Z";
function openHarnessDatabase(path = ":memory:"): DatabaseSync {
  const db = new DatabaseSync(path);
  if (path !== ":memory:") db.exec("PRAGMA journal_mode = WAL");
  db.exec("PRAGMA foreign_keys = ON");
  db.exec("PRAGMA busy_timeout = 5000");
  db.exec("PRAGMA synchronous = NORMAL");
  return db;
}
function query(database: DatabaseSync, sql: string, ...parameters: SQLInputValue[]): readonly DynamicRecord[] {
  return database
    .prepare(sql)
    .all(...parameters)
    .map((row) => {
      if (!isDynamicRecord(row)) throw new Error(`Unexpected row shape from: ${sql}`);
      return row;
    });
}
function buildReleasedDatabase(db: DatabaseSync, released: ReleasedDatabaseCase): void {
  for (const sql of released.statements) db.exec(sql);
  const hasAppliedAt = query(db, "PRAGMA table_info(schema_migrations)").some((row) => row.name === "applied_at");
  const insert = db.prepare(
    hasAppliedAt
      ? "INSERT INTO schema_migrations (version, applied_at) VALUES (?, ?)"
      : "INSERT INTO schema_migrations (version) VALUES (?)",
  );
  for (const version of released.migrations) {
    if (hasAppliedAt) insert.run(version, HARNESS_APPLIED_AT);
    else insert.run(version);
  }
}
const Changes = <Item extends Schema.Constraint>(item: Item) =>
  Schema.Array(Schema.Union([item, Schema.Tuple([Schema.Number, Schema.Number])]));
const ReleasedSchema = Schema.Struct({ migrations: Changes(Schema.Number), objects: Changes(Schema.String) });
const ReleasedSchemas = Schema.Struct({
  releases: Schema.Array(
    Schema.Struct({ tag: Schema.String, newInstall: ReleasedSchema, upgraded: Schema.optional(ReleasedSchema) }),
  ),
  statements: Schema.Record(Schema.String, Schema.String),
});
function releasedDatabaseCases(): readonly ReleasedDatabaseCase[] {
  const file = Schema.decodeUnknownSync(ReleasedSchemas)(
    JSON.parse(readFileSync(join(import.meta.dirname, "../src/backend/released-schemas", "releases.json"), "utf8")),
  );

  const native = releasedCasesNative(file.releases, file.statements);
  if (native) {
    if (native.startsWith("missing:")) {
      throw new Error(`releases.json has no statement ${native.slice("missing:".length)}.`);
    }
    try {
      const parsed: ReleasedDatabaseCase[] = JSON.parse(native);
      if (Array.isArray(parsed)) return parsed;
    } catch {}
  }
  return [];
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-sessions-released-e2e");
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

const pending = {
  agentId: "chief",
  threadId: "openbot-thread-chief",
  turnId: "turn-1",
  operationId: "operation-1",
  action: "publish" as const,
  status: "succeeded" as const,
  details: {
    siteId: "site-1",
    title: "Launch page",
    hostname: "launch-page-23456789ab.openbot.site",
    url: "https://launch-page-23456789ab.openbot.site",
  },
  markerCommandId: "hosted-site-event:chief:operation-1:succeeded",
  createdAt: "2026-09-01T12:00:00.000Z",
};

const threadId = "openbot-thread-chief";
const bindInput = {
  threadId,
  provider: "codex" as const,
  externalSessionId: "ext-1",
  model: "m1",
  effort: "low",
};

interface CaseResult {
  name: string;
  schemaVersion: number | undefined;
  bindState: string | null;
  afterDeactivate: (string | null)[];
  latestSummaryText: string | null;
  pendingAfterRecord: number;
  pendingAfterDelete: number;
  dumpHash: string;
}

async function runCase(released: ReleasedDatabaseCase, mode: "sync" | "native"): Promise<CaseResult> {
  const root = await mkdtemp(join(tmpdir(), "openbot-f1-released-"));
  const databasePath = join(root, "openbot.db");
  const harnessDb = openHarnessDatabase(databasePath);
  buildReleasedDatabase(harnessDb, released);
  harnessDb.close();

  const database =
    mode === "native" ? new OpenBotDatabase(root, undefined, undefined, undefined, BINARY) : new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  database.replaceAgents("cmd-agents-1", [chief()], "agents.imported");

  let bindState: string | null;
  let afterDeactivate: (string | null)[];
  let latestSummaryText: string | null;
  let pendingAfterRecord: number;
  let pendingAfterDelete: number;

  if (mode === "sync") {
    const session = database.bindProviderSession(bindInput);
    bindState = session.state;
    database.deactivateProviderSessions(threadId);
    afterDeactivate = database.listProviderSessions(threadId).map((row) => row.state);
    database.saveThreadSummary(threadId, "m1", "Saved context", 3);
    latestSummaryText = database.latestThreadSummary(threadId)?.text ?? null;
    database.recordPendingHostedSiteTerminalEvent(pending);
    pendingAfterRecord = database.pendingHostedSiteTerminalEvents().length;
    database.deletePendingHostedSiteTerminalEvent(pending.agentId, pending.operationId, pending.status);
    pendingAfterDelete = database.pendingHostedSiteTerminalEvents().length;
  } else {
    const bound = await Effect.runPromise(Effect.result(database.bindProviderSessionAsync(bindInput)));
    assert.equal(bound._tag, "Success", `native bind failed for ${released.name}`);
    bindState = bound.success.state;
    const deactivated = await Effect.runPromise(Effect.result(database.deactivateProviderSessionsAsync(threadId)));
    assert.equal(deactivated._tag, "Success", `native deactivate failed for ${released.name}`);
    afterDeactivate = database.listProviderSessions(threadId).map((row) => row.state);
    const saved = await Effect.runPromise(
      Effect.result(database.saveThreadSummaryAsync(threadId, "m1", "Saved context", 3)),
    );
    assert.equal(saved._tag, "Success", `native summary failed for ${released.name}`);
    latestSummaryText = database.latestThreadSummary(threadId)?.text ?? null;
    const recorded = await Effect.runPromise(
      Effect.result(database.recordPendingHostedSiteTerminalEventAsync(pending)),
    );
    assert.equal(recorded._tag, "Success", `native record failed for ${released.name}`);
    pendingAfterRecord = database.pendingHostedSiteTerminalEvents().length;
    const deleted = await Effect.runPromise(
      Effect.result(
        database.deletePendingHostedSiteTerminalEventAsync(pending.agentId, pending.operationId, pending.status),
      ),
    );
    assert.equal(deleted._tag, "Success", `native delete failed for ${released.name}`);
    pendingAfterDelete = database.pendingHostedSiteTerminalEvents().length;
  }

  const quick = databaseRows(database.connection.prepare("PRAGMA quick_check(20)").all());
  assert.deepEqual(
    quick.map((row) => row.quick_check),
    ["ok"],
    `quick_check failed for ${released.name} (${mode})`,
  );
  const violations = databaseRows(database.connection.prepare("PRAGMA foreign_key_check").all());
  assert.equal(violations.length, 0, `foreign_key_check failed for ${released.name} (${mode})`);
  const dumpHash = createHash("sha256")
    .update(stable(dumpSubset(database.connection)))
    .digest("hex");
  database.close();
  return {
    name: released.name,
    schemaVersion: released.migrations.at(-1),
    bindState,
    afterDeactivate,
    latestSummaryText,
    pendingAfterRecord,
    pendingAfterDelete,
    dumpHash,
  };
}

const cases = releasedDatabaseCases();
const nativeNames = new Set<string>();
const first = cases[0];
const last = cases.at(-1);
if (first) nativeNames.add(first.name);
if (last) nativeNames.add(last.name);
for (const target of [17, 28, 65, 76]) {
  const boundary = cases.find((entry) => (entry.migrations.at(-1) ?? 0) >= target);
  if (boundary) nativeNames.add(boundary.name);
}

const results: CaseResult[] = [];
const nativeComparisons: string[] = [];
for (const released of cases) {
  const syncResult = await runCase(released, "sync");
  assert.equal(syncResult.bindState, "active", `bind state wrong for ${released.name}`);
  assert.deepEqual(syncResult.afterDeactivate, ["inactive"], `deactivate wrong for ${released.name}`);
  assert.equal(syncResult.latestSummaryText, "Saved context", `summary wrong for ${released.name}`);
  assert.equal(syncResult.pendingAfterRecord, 1, `pending record wrong for ${released.name}`);
  assert.equal(syncResult.pendingAfterDelete, 0, `pending delete wrong for ${released.name}`);
  results.push(syncResult);
  if (nativeNames.has(released.name)) {
    const nativeResult = await runCase(released, "native");
    assert.equal(nativeResult.bindState, syncResult.bindState, `native bind differs for ${released.name}`);
    assert.deepEqual(
      nativeResult.afterDeactivate,
      syncResult.afterDeactivate,
      `native deactivate differs for ${released.name}`,
    );
    assert.equal(
      nativeResult.latestSummaryText,
      syncResult.latestSummaryText,
      `native summary differs for ${released.name}`,
    );
    assert.equal(
      nativeResult.pendingAfterRecord,
      syncResult.pendingAfterRecord,
      `native pending differs for ${released.name}`,
    );
    assert.equal(
      nativeResult.pendingAfterDelete,
      syncResult.pendingAfterDelete,
      `native pending delete differs for ${released.name}`,
    );
    assert.equal(nativeResult.dumpHash, syncResult.dumpHash, `native dump differs for ${released.name}`);
    nativeComparisons.push(released.name);
  }
}

const report = {
  passed: true,
  cases: results.length,
  nativeComparisons,
  sample: results.filter((entry) => nativeNames.has(entry.name)),
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
