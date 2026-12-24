import assert from "node:assert/strict";
import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { AgentModelChange } from "../src/backend/database/agent-roster-types";
import { databaseRow, databaseRows, requiredNumberColumn } from "../src/backend/database/database-rows";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/roster-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-writer.exe" : "openbot-conversation-writer",
);
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const SUBSET_TABLES = [
  "orchestration_command_receipts",
  "orchestration_events",
  "projection_agents",
  "projection_threads",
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

function stableReturn(value: unknown): string {
  const text = JSON.stringify(value) ?? "null";
  const parsed = JSON.parse(text);
  if (!isDumpValue(parsed)) throw new Error("Step returned a non-JSON value.");
  return stable(parsed);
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
  if (column === "event_id" || column === "activity_id" || column.endsWith("_at")) return "<excluded>";
  if (column === "command_id" && typeof value === "string") {
    return value
      .replace(/^(conversation|mailbox):.*$/, "$1:<random>")
      .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi, "<uuid>");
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

function dumpConnection(db: DatabaseSync): DumpValue {
  const tables: { [table: string]: { [column: string]: DumpValue }[] } = {};
  for (const table of SUBSET_TABLES) {
    const rows = databaseRows(db.prepare(`SELECT * FROM "${table}"`).all()).map((row) => {
      const normalized: { [column: string]: DumpValue } = {};
      for (const column of Object.keys(row)) normalized[column] = normalizeCell(column, row[column]);
      return normalized;
    });
    rows.sort((a, b) => stable(a).localeCompare(stable(b)));
    tables[table] = rows;
  }
  const sequences = databaseRows(db.prepare("SELECT name, seq FROM sqlite_sequence ORDER BY name").all()).map(
    (row) => ({
      name: String(row.name),
      seq: normalizeCell("seq", row.seq),
    }),
  );
  return { tables, sequences };
}

function dumpOf(database: OpenBotDatabase): DumpValue {
  return dumpConnection(database.connection);
}

function dumpHash(database: OpenBotDatabase): string {
  return createHash("sha256")
    .update(stable(dumpOf(database)))
    .digest("hex");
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

function second(): AgentSummary {
  return {
    ...chief(),
    id: "second",
    name: "Second",
    title: "Worker",
    threadId: "openbot-thread-second",
    workspacePath: "/tmp/openbot-second",
    preview: "7",
    avatarSeed: "second",
  };
}

function threadless(): AgentSummary {
  return {
    ...chief(),
    id: "threadless",
    name: "Threadless",
    threadId: null,
    preview: "0",
    avatarSeed: "threadless",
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
      "openbot-conversation-writer",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The conversation writer binary did not build.");
}

async function createDatabase(nativePath: string | null): Promise<OpenBotDatabase> {
  const root = await mkdtemp(join(tmpdir(), "openbot-roster-native-"));
  const database = new OpenBotDatabase(root, undefined, undefined, undefined, undefined, nativePath);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  return database;
}

async function createSeededDatabase(nativePath: string | null): Promise<OpenBotDatabase> {
  const database = await createDatabase(nativePath);
  database.replaceAgents("cmd-seed-1", [chief(), second()], "agents.imported");
  return database;
}

const syncDb = await createSeededDatabase(null);
const nativeDb = await createSeededDatabase(BINARY);
const roots = { sync: syncDb.userDataPath, native: nativeDb.userDataPath };
const stepNames: string[] = [];

type Outcome = { ok: true; text: string } | { ok: false; name: string; message: string };

function toOutcome(error: unknown): Outcome {
  const err = error instanceof Error ? error : new Error(String(error));
  return { ok: false, name: err.constructor.name, message: err.message };
}

async function compareStep(
  name: string,
  syncRun: () => unknown,
  nativeRun: () => Effect.Effect<unknown, Error>,
): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncOutcome = { ok: true, text: stableReturn(syncRun()) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(Effect.result(nativeRun()));
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.name, syncOutcome.name, `step ${name} error class differs`);
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpOf(nativeDb)), stable(dumpOf(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

function assertReadsEqual(name: string, read: (database: OpenBotDatabase) => unknown): void {
  assert.equal(stableReturn(read(nativeDb)), stableReturn(read(syncDb)), `reads differ after ${name}`);
}

function sequenceState(database: OpenBotDatabase, commandId: string): number {
  const connection = database.connection;
  const receipt = databaseRow(
    connection
      .prepare(
        "SELECT first_sequence, last_sequence, result_json FROM orchestration_command_receipts WHERE command_id = ?",
      )
      .get(commandId),
  );
  assert.ok(receipt, `receipt ${commandId} must exist`);
  const first = requiredNumberColumn(receipt, "first_sequence");
  const last = requiredNumberColumn(receipt, "last_sequence");
  assert.equal(first, last, `receipt ${commandId} first/last sequence must match`);
  assert.equal(String(receipt.result_json), "null", `receipt ${commandId} result must be null`);
  const event = databaseRow(
    connection.prepare("SELECT sequence FROM orchestration_events WHERE command_id = ?").get(commandId),
  );
  assert.ok(event, `event ${commandId} must exist`);
  assert.equal(requiredNumberColumn(event, "sequence"), last, `event ${commandId} sequence must equal receipt`);
  const stored = databaseRow(
    connection.prepare("SELECT seq FROM sqlite_sequence WHERE name = 'orchestration_events'").get(),
  );
  assert.ok(stored, "sqlite_sequence row for orchestration_events must exist");
  assert.equal(
    requiredNumberColumn(stored, "seq"),
    last,
    `sqlite_sequence must equal receipt sequence for ${commandId}`,
  );
  return last;
}

function agentSequence(database: OpenBotDatabase, agentId: string): number {
  const row = databaseRow(
    database.connection.prepare("SELECT last_event_sequence FROM projection_agents WHERE agent_id = ?").get(agentId),
  );
  assert.ok(row, `projection_agents row ${agentId} must exist`);
  return requiredNumberColumn(row, "last_event_sequence");
}

const chiefV2: AgentSummary = { ...chief(), model: "gpt-5.6-sol", preview: "43" };
const chiefV3: AgentSummary = { ...chiefV2, model: "gpt-5.6-terra", preview: "44" };
const modelChange: AgentModelChange = {
  initiatingAgentId: "chief",
  targetAgentId: "chief",
  previous: { provider: chiefV2.provider, model: chiefV2.model, reasoningEffort: chiefV2.reasoningEffort },
  next: { provider: chiefV3.provider, model: chiefV3.model, reasoningEffort: chiefV3.reasoningEffort },
};

await compareStep(
  "insert-threadless",
  () => syncDb.replaceAgents("cmd-roster-1", [chief(), second(), threadless()], "agents.imported"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-1", [chief(), second(), threadless()], "agents.imported"),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-1"), sequenceState(syncDb, "cmd-roster-1"));
assertReadsEqual("insert-threadless", (database) => database.listAgents().map((agent) => agent.id));

await compareStep(
  "update-changed",
  () => syncDb.replaceAgents("cmd-roster-2", [chiefV2, second(), threadless()], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-2", [chiefV2, second(), threadless()], "agents.updated"),
);
const seqChanged = sequenceState(nativeDb, "cmd-roster-2");
assert.equal(seqChanged, sequenceState(syncDb, "cmd-roster-2"));
assert.equal(agentSequence(nativeDb, "chief"), seqChanged, "changed agent row must carry the new sequence");
assert.equal(agentSequence(syncDb, "chief"), seqChanged, "changed agent row must carry the new sequence on sync twin");

await compareStep(
  "update-unchanged",
  () => syncDb.replaceAgents("cmd-roster-3", [chiefV2, second(), threadless()], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-3", [chiefV2, second(), threadless()], "agents.updated"),
);
const seqUnchanged = sequenceState(nativeDb, "cmd-roster-3");
assert.ok(seqUnchanged > seqChanged, "unchanged step must still append its event");
assert.equal(agentSequence(nativeDb, "chief"), seqChanged, "unchanged agent row must keep its prior sequence");
assert.equal(
  agentSequence(syncDb, "chief"),
  seqChanged,
  "unchanged agent row must keep its prior sequence on sync twin",
);

await compareStep(
  "reorder",
  () => syncDb.replaceAgents("cmd-roster-4", [second(), chiefV2, threadless()], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-4", [second(), chiefV2, threadless()], "agents.updated"),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-4"), sequenceState(syncDb, "cmd-roster-4"));
assertReadsEqual("reorder", (database) => database.listAgents().map((agent) => agent.id));

await compareStep(
  "remove-agent",
  () => syncDb.replaceAgents("cmd-roster-5", [second(), chiefV2], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-5", [second(), chiefV2], "agents.updated"),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-5"), sequenceState(syncDb, "cmd-roster-5"));
assertReadsEqual("remove-agent", (database) => database.listAgents().map((agent) => agent.id));

await compareStep(
  "model-change-present",
  () => syncDb.replaceAgents("cmd-roster-6", [second(), chiefV3], "agent.model-changed", modelChange),
  () => nativeDb.replaceAgentsAsync("cmd-roster-6", [second(), chiefV3], "agent.model-changed", modelChange),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-6"), sequenceState(syncDb, "cmd-roster-6"));
assertReadsEqual("model-change-present", (database) => database.latestRosterAgents());
for (const database of [syncDb, nativeDb]) {
  database.persistConversation(
    {
      agentId: "chief",
      threadId: "openbot-thread-chief",
      activeTurnId: null,
      revision: 0,
      messages: [
        {
          id: "user-1",
          author: "user",
          text: "Question one",
          createdAt: "2026-08-20T10:00:00.000Z",
          status: "completed",
        },
        {
          id: "assistant-1",
          turnId: "turn-1",
          author: "assistant",
          text: "Answer one",
          createdAt: "2026-08-20T10:00:01.000Z",
          status: "completed",
        },
      ],
    },
    "conversation.snapshot-updated",
    {},
    "cmd-replay-seed",
  );
}
assert.equal(stable(dumpOf(nativeDb)), stable(dumpOf(syncDb)), "replay seed dumps differ");
assertReadsEqual("model-change-present-replay", (database) => ({
  chief: database.rebuildThreadProjection("openbot-thread-chief"),
  agents: database.listAgents(),
}));

await compareStep(
  "model-change-absent-prunes-older",
  () => syncDb.replaceAgents("cmd-roster-7", [second(), chiefV3], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-7", [second(), chiefV3], "agents.updated"),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-7"), sequenceState(syncDb, "cmd-roster-7"));

const hashBeforeRetry = dumpHash(nativeDb);
await compareStep(
  "receipt-retry",
  () => syncDb.replaceAgents("cmd-roster-7", [second(), chiefV3], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-7", [second(), chiefV3], "agents.updated"),
);
assert.equal(dumpHash(nativeDb), hashBeforeRetry, "receipt retry must not change the native dump");

const hashBeforeDuplicate = dumpHash(nativeDb);
const chiefDuplicate: AgentSummary = { ...chiefV3, preview: "duplicate" };
await compareStep(
  "duplicate-id-rollback",
  () => syncDb.replaceAgents("cmd-roster-dup", [chiefV3, chiefDuplicate, second()], "agents.imported"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-dup", [chiefV3, chiefDuplicate, second()], "agents.imported"),
);
assert.equal(dumpHash(nativeDb), hashBeforeDuplicate, "duplicate-id failure must leave the native dump unchanged");
assert.equal(dumpHash(syncDb), hashBeforeDuplicate, "duplicate-id failure must leave the sync dump unchanged");

const hashBeforeInvalid = dumpHash(nativeDb);
const invalidAgent: AgentSummary = JSON.parse(JSON.stringify({ ...chiefV3, model: undefined }));
await compareStep(
  "invalid-agent-rollback",
  () => syncDb.replaceAgents("cmd-roster-invalid", [second(), invalidAgent], "agents.updated"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-invalid", [second(), invalidAgent], "agents.updated"),
);
assert.equal(dumpHash(nativeDb), hashBeforeInvalid, "invalid-agent failure must leave the native dump unchanged");
assert.equal(dumpHash(syncDb), hashBeforeInvalid, "invalid-agent failure must leave the sync dump unchanged");

await compareStep(
  "empty-agents",
  () => syncDb.replaceAgents("cmd-roster-empty", [], "agents.imported"),
  () => nativeDb.replaceAgentsAsync("cmd-roster-empty", [], "agents.imported"),
);
assert.equal(sequenceState(nativeDb, "cmd-roster-empty"), sequenceState(syncDb, "cmd-roster-empty"));
assertReadsEqual("empty-agents", (database) => database.listAgents());

const finalDumpNative = stable(dumpOf(nativeDb));
syncDb.close();
nativeDb.close();
const reopenedSync = new OpenBotDatabase(roots.sync);
await Effect.runPromise(Effect.result(reopenedSync.initialize()).pipe(Effect.asVoid));
const reopenedNative = new OpenBotDatabase(roots.native);
await Effect.runPromise(Effect.result(reopenedNative.initialize()).pipe(Effect.asVoid));
assert.equal(stable(dumpOf(reopenedNative)), finalDumpNative, "reopen must not change the native dump");
assert.equal(stable(dumpOf(reopenedNative)), stable(dumpOf(reopenedSync)), "reopened dumps must differ");
assert.equal(
  stableReturn(reopenedNative.listAgents()),
  stableReturn(reopenedSync.listAgents()),
  "reopened agents must differ",
);
reopenedSync.close();
reopenedNative.close();

const fallbackDb = await createSeededDatabase(join(tmpdir(), "openbot-roster-no-such-writer-binary"));
const syncOnlyDb = await createSeededDatabase(null);
const fallbackResolved = await Effect.runPromise(
  Effect.result(
    fallbackDb.replaceAgentsAsync("cmd-roster-fallback-1", [chief(), second(), threadless()], "agents.imported"),
  ),
);
assert.equal(fallbackResolved._tag, "Success", "missing binary must fall back to sync");
syncOnlyDb.replaceAgents("cmd-roster-fallback-1", [chief(), second(), threadless()], "agents.imported");
assert.equal(stable(dumpOf(fallbackDb)), stable(dumpOf(syncOnlyDb)), "fallback dump differs from sync dump");
const fallbackChanged = await Effect.runPromise(
  Effect.result(
    fallbackDb.replaceAgentsAsync("cmd-roster-fallback-2", [chiefV2, second(), threadless()], "agents.updated"),
  ),
);
assert.equal(fallbackChanged._tag, "Success", "missing binary update must fall back to sync");
syncOnlyDb.replaceAgents("cmd-roster-fallback-2", [chiefV2, second(), threadless()], "agents.updated");
assert.equal(stable(dumpOf(fallbackDb)), stable(dumpOf(syncOnlyDb)), "fallback update dump differs from sync dump");
fallbackDb.close();
syncOnlyDb.close();

const killAgents: AgentSummary[] = [chiefV2, second(), threadless()];
const killInput = {
  commandId: "cmd-kill-1",
  agents: killAgents,
  eventType: "agents.updated",
  modelChange: null,
  now: "2026-08-20T11:00:00.000Z",
};

async function seedKillDatabase(): Promise<{ root: string; databasePath: string }> {
  const root = await mkdtemp(join(tmpdir(), "openbot-roster-kill-"));
  const database = new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  database.replaceAgents("cmd-seed-1", [chief(), second()], "agents.imported");
  const databasePath = database.path;
  database.close();
  return { root, databasePath };
}

function waitForReady(child: ChildProcess): Promise<void> {
  return new Promise((resolvePromise, rejectPromise) => {
    let buffer = "";
    child.stdout?.on("data", (chunk: Buffer) => {
      buffer += chunk.toString("utf8");
      if (buffer.includes('"ready"')) resolvePromise();
    });
    child.once("error", rejectPromise);
    child.once("exit", (code) => rejectPromise(new Error(`writer exited before ready with code ${code}`)));
  });
}

function spawnWriter(databasePath: string): ChildProcess {
  return spawn(BINARY, [databasePath], { stdio: ["pipe", "pipe", "pipe"] });
}

function exitPromise(child: ChildProcess): Promise<{ code: number | null; signal: NodeJS.Signals | null }> {
  return new Promise((resolvePromise) => {
    child.once("close", (code, signal) => resolvePromise({ code, signal }));
  });
}

async function runWriterOnce(databasePath: string): Promise<void> {
  const child = spawnWriter(databasePath);
  const exited = exitPromise(child);
  await waitForReady(child);
  const reply = new Promise<string>((resolvePromise) => {
    let buffer = "";
    child.stdout?.on("data", (chunk: Buffer) => {
      buffer += chunk.toString("utf8");
      const lines = buffer.split("\n").filter((line) => line.includes('"id":1'));
      const line = lines[0];
      if (line) resolvePromise(line);
    });
  });
  child.stdin?.write(`${JSON.stringify({ id: 1, command: { kind: "replaceAgents", input: killInput } })}\n`);
  const line = await reply;
  const parsed = JSON.parse(line);
  assert.ok(isDynamicRecord(parsed) && parsed.result === null, "control writer run must succeed");
  child.stdin?.end();
  child.kill();
  await exited;
}

function assertKillIntegrity(databasePath: string): void {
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

function assertKillInvariant(databasePath: string): boolean {
  const db = new DatabaseSync(databasePath);
  try {
    const countOf = (sql: string, param: string): number => {
      const row = databaseRow(db.prepare(sql).get(param));
      assert.ok(row);
      return requiredNumberColumn(row, "count");
    };
    const events = countOf(
      "SELECT COUNT(*) AS count FROM orchestration_events WHERE command_id = ?",
      killInput.commandId,
    );
    const receipts = countOf(
      "SELECT COUNT(*) AS count FROM orchestration_command_receipts WHERE command_id = ?",
      killInput.commandId,
    );
    const threaded = countOf("SELECT COUNT(*) AS count FROM projection_agents WHERE agent_id = ?", "threadless");
    const agentsTotal = countOf("SELECT COUNT(*) AS count FROM projection_agents WHERE agent_id != ?", "");
    const present = [events > 0, receipts > 0, threaded > 0];
    assert.ok(
      present.every((flag) => flag === present[0]),
      `replaceAgents invariant broken: events=${events} receipts=${receipts} threadless=${threaded}`,
    );
    assert.equal(agentsTotal, present[0] ? 3 : 2, "agent count must match the committed side");
    return present[0] ?? false;
  } finally {
    db.close();
  }
}

const control = await seedKillDatabase();
await runWriterOnce(control.databasePath);
assert.equal(assertKillInvariant(control.databasePath), true, "control run must commit");
const controlDb = new DatabaseSync(control.databasePath);
const afterDump = stable(dumpConnection(controlDb));
controlDb.close();

const lockedSeed = await seedKillDatabase();
const lockedBeforeDb = new DatabaseSync(lockedSeed.databasePath);
const lockedBeforeDump = stable(dumpConnection(lockedBeforeDb));
lockedBeforeDb.exec("BEGIN IMMEDIATE");
const lockedChild = spawnWriter(lockedSeed.databasePath);
const lockedExited = exitPromise(lockedChild);
await waitForReady(lockedChild);
lockedChild.stdin?.write(`${JSON.stringify({ id: 1, command: { kind: "replaceAgents", input: killInput } })}\n`);
await new Promise((resolvePromise) => setTimeout(resolvePromise, 400));
assert.equal(lockedChild.exitCode, null, "locked child must still be blocked on the write lock");
lockedChild.kill("SIGKILL");
const lockedExit = await lockedExited;
assert.equal(lockedExit.signal, "SIGKILL", "locked child must die by SIGKILL");
lockedBeforeDb.exec("ROLLBACK");
lockedBeforeDb.close();
assertKillIntegrity(lockedSeed.databasePath);
assert.equal(assertKillInvariant(lockedSeed.databasePath), false, "locked kill must not commit");
const lockedAfterDb = new DatabaseSync(lockedSeed.databasePath);
assert.equal(stable(dumpConnection(lockedAfterDb)), lockedBeforeDump, "locked kill must leave the pre-operation dump");
lockedAfterDb.close();

const immediateOutcomes: boolean[] = [];
for (const delayMs of [0, 1, 3, 6, 12, 25]) {
  const seeded = await seedKillDatabase();
  const beforeDb = new DatabaseSync(seeded.databasePath);
  const beforeDump = stable(dumpConnection(beforeDb));
  beforeDb.close();
  const child = spawnWriter(seeded.databasePath);
  const exited = exitPromise(child);
  await waitForReady(child);
  child.stdin?.write(`${JSON.stringify({ id: 1, command: { kind: "replaceAgents", input: killInput } })}\n`);
  const timer = setTimeout(() => child.kill("SIGKILL"), delayMs);
  child.stdin?.end();
  await exited;
  clearTimeout(timer);
  const reopened = new OpenBotDatabase(seeded.root);
  await Effect.runPromise(Effect.result(reopened.initialize()).pipe(Effect.asVoid));
  reopened.close();
  assertKillIntegrity(seeded.databasePath);
  const committed = assertKillInvariant(seeded.databasePath);
  const afterDb = new DatabaseSync(seeded.databasePath);
  const dumpAfter = stable(dumpConnection(afterDb));
  afterDb.close();
  assert.ok(
    dumpAfter === beforeDump || dumpAfter === afterDump,
    "dump after kill must equal the pre-operation or post-operation dump",
  );
  assert.equal(dumpAfter === afterDump, committed, "committed flag must match the dump side");
  immediateOutcomes.push(committed);
}

const report = {
  passed: true,
  steps: stepNames,
  finalHash: createHash("sha256").update(finalDumpNative).digest("hex"),
  kill: {
    lockedCommitted: false,
    immediateKills: immediateOutcomes,
    controlHash: createHash("sha256").update(afterDump).digest("hex"),
  },
  fallback: true,
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
