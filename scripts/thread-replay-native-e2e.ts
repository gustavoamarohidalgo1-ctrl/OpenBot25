import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { AGENT_PROVIDERS } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { type AgentHistorySelection, decodeHistoryMessages } from "../src/backend/database/agent-history-queries";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/thread-replay");
const providerSessionNative = (value: DynamicRecord | null) => callNative.api.providerSession(value, AGENT_PROVIDERS);
const summaryNative = (record: DynamicRecord | null) => callNative.decode("summaryNative", { op: "summary", record });
const turnSessionIdsNative = (value: unknown) =>
  callNative.decode("turnSessionIdsNative", { op: "turnSessionIds", value });

const OUT = resolve(import.meta.dirname, "../.openbot-build/thread-replay-native-e2e");

function libraryFile(): "openbot_thread_replay.dll" | "libopenbot_thread_replay.dylib" | "libopenbot_thread_replay.so" {
  if (process.platform === "win32") return "openbot_thread_replay.dll";
  if (process.platform === "darwin") return "libopenbot_thread_replay.dylib";
  return "libopenbot_thread_replay.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function checkHistory(database: OpenBotDatabase): void {
  const cases: Array<[string, AgentHistorySelection, string[]]> = [
    ["plan-basic", { limit: 50 }, ["m5", "m3", "m2", "m4", "m1", "m0"]],
    [
      "plan-full-selection",
      {
        limit: 10,
        messageId: "m1",
        author: "user",
        outgoing: true,
        notices: true,
        acrossResets: true,
        activeUserMessages: true,
      },
      ["m1"],
    ],
    ["plan-before", { limit: 5, before: "m2" }, ["m4", "m1", "m0"]],
    ["plan-empty-message-id", { limit: 5, messageId: "" }, ["m5", "m3", "m2", "m4", "m1"]],
    ["plan-author-only", { limit: 3, author: "assistant" }, ["m5", "m3", "m2"]],
  ];
  for (const [name, selection, expected] of cases) {
    const history = database.readAgentHistory("agent-1", "thread-1", selection);
    assert.deepEqual(
      history.messages.map(({ message }) => message.id),
      expected,
      name,
    );
    results.push({ name, pass: true });
  }
}

async function replayChecks(): Promise<void> {
  const root = await mkdtemp(join(OUT, "replay-"));
  const database = new OpenBotDatabase(root);
  try {
    await runCauseEffect(database.initialize());
    const db = database.connection;
    const threadId = "thread-1";
    const time = (second: number) => new Date(Date.UTC(2026, 0, 1, 12, 0, second)).toISOString();
    db.prepare(
      "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, 'agent-1', 'Replay', ?, ?, 1)",
    ).run(threadId, time(0), time(0));
    const insert = db.prepare(
      "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
    );
    const emit = (kind: string, payload: DynamicRecord) =>
      Number(insert.run(randomUUID(), randomUUID(), threadId, kind, time(0), JSON.stringify(payload)).lastInsertRowid);
    const session = (id: string) => ({
      id,
      threadId,
      provider: "codex",
      externalSessionId: `external-${id}`,
      model: "base",
      effort: "low",
      state: "active",
      createdAt: time(0),
      updatedAt: time(1),
      resumeCursor: null,
    });
    const message = (n: number, turnId: string | undefined, status = "completed") => ({
      id: `m${n}`,
      turnId,
      status,
      author: n === 1 ? "user" : "assistant",
      text: `Text ${n} ✓`,
      createdAt: time(n),
    });
    const snapshot = (
      activeTurnId: string,
      messages: DynamicRecord[] = [],
      turnProviderSessionIds: DynamicRecord = {},
    ) =>
      emit("conversation.snapshot-updated", {
        snapshot: { agentId: "agent-1", threadId, revision: 1, activeTurnId, messages },
        recovery: { turnProviderSessionIds },
      });
    emit("provider-session.bound", session("s1"));
    snapshot("first");
    const second = emit("provider-session.bound", { ...session("s2"), provider: "claude" });
    emit("provider-session.bound", { ...session("bad"), provider: "invalid" });
    snapshot("second");
    emit("provider-session.deactivated", { sessionIds: [null, "missing", "s2"] });
    snapshot("third");
    emit("provider-session.bound", { ...session("s1"), resumeCursor: "resumed" });
    emit("provider-session.config-updated", { sessionId: "s1", model: "changed", effort: "high" });
    const updated = emit("provider-session.config-updated", { sessionId: "s1", effort: 42 });
    snapshot("running", [], { running: null });
    const summary = {
      id: "summary",
      threadId,
      throughMessageId: "m1",
      text: "First reply",
      estimatedTokens: 5,
      createdAt: time(8),
    };
    const saved = emit("thread.summary-created", summary);
    emit("thread.summary-created", { ...summary, estimatedTokens: "5" });
    const last = snapshot(
      "running",
      [
        message(0, undefined),
        message(1, "first", "interrupted"),
        message(2, "second", "interrupted"),
        message(3, "third"),
        message(4, "first", "failed"),
        message(5, "running", "failed"),
        message(6, "deleted"),
      ],
      { second: "s2", first: 42 },
    );
    db.prepare(
      "INSERT INTO projection_deleted_thread_messages (thread_id,message_id,deleted_at) VALUES (?, 'm6', ?)",
    ).run(threadId, time(7));
    const rows = (query: string) =>
      db
        .prepare(query)
        .all()
        .map((row) => Object.values(row));
    const projection = () => ({
      sessions: rows(
        "SELECT id,provider,state,model,effort,resume_cursor,last_event_sequence FROM projection_provider_sessions ORDER BY rowid",
      ),
      turns: rows(
        "SELECT turn_id,provider_session_id,status,started_at,completed_at,last_event_sequence FROM projection_turns ORDER BY rowid",
      ),
      summaries: rows("SELECT summary_id,summary_text,last_event_sequence FROM projection_thread_summaries"),
      messages: rows("SELECT message_id, message_json FROM projection_thread_messages ORDER BY ordinal"),
      activities: rows(
        "SELECT activity_type,turn_id,payload_json,last_event_sequence FROM projection_thread_activities ORDER BY last_event_sequence",
      ),
    });
    const rebuilt = database.rebuildThreadProjection(threadId);
    const first = projection();
    assert.deepEqual(first.sessions, [
      ["s1", "codex", "active", "changed", "high", "resumed", updated],
      ["s2", "claude", "inactive", "base", "low", null, second],
    ]);
    assert.deepEqual(first.turns, [
      ["first", "s1", "failed", time(1), time(4), last],
      ["second", "s2", "interrupted", time(2), time(2), last],
      ["third", null, "completed", time(3), time(3), last],
      ["running", null, "running", time(5), null, last],
    ]);
    assert.deepEqual(first.summaries, [["summary", "First reply", saved]]);
    assert.deepEqual(
      first.messages.map(([id]) => id),
      ["m0", "m1", "m2", "m3", "m4", "m5"],
    );
    assert.deepEqual(database.rebuildThreadProjection(threadId), rebuilt);
    assert.deepEqual(projection(), first);
    results.push({ name: "rebuild-sessions-turns-and-deletions", pass: true });
    checkHistory(database);
    process.env.OPENBOT_THREAD_REPLAY_DISABLED = "1";
    try {
      assert.throws(() => database.rebuildThreadProjection(threadId), /Native operation is unavailable/);
    } finally {
      delete process.env.OPENBOT_THREAD_REPLAY_DISABLED;
    }
    assert.deepEqual(projection(), first);
    results.push({ name: "native-unavailable-preserves-history", pass: true });
    emit("thread.summary-created", summary);
    assert.throws(() => database.rebuildThreadProjection(threadId), /UNIQUE constraint failed/);
    assert.deepEqual(projection(), first);
    assert.deepEqual(rows("PRAGMA integrity_check"), [["ok"]]);
    assert.deepEqual(rows("PRAGMA foreign_key_check"), []);
    results.push({ name: "rollback-on-duplicate-summary", pass: true });

    const legacyThread = "legacy-thread";
    db.prepare(
      "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, 'agent-1', 'Older chat', ?, ?, 1)",
    ).run(legacyThread, time(0), time(0));
    const text = "Buenos días, café ☕";
    const appendedMessage = { ...message(7, "legacy-turn"), senderBotId: "agent-2", text };
    insert.run(
      randomUUID(),
      randomUUID(),
      legacyThread,
      "conversation.snapshot-updated",
      time(7),
      JSON.stringify({ appendedMessage }),
    );
    const legacy = database.rebuildThreadProjection(legacyThread);
    assert.equal(legacy.messages[0]?.text, text);
    assert.equal(legacy.messages[0]?.senderAgentId, "agent-2");
    assert.deepEqual(database.rebuildThreadProjection(legacyThread), legacy);
    results.push({ name: "rebuild-unicode-legacy-message", pass: true });
  } finally {
    database.close();
    await rm(root, { recursive: true, force: true });
  }
}

function directChecks(): void {
  let pass = true;
  try {
    const validSession: DynamicRecord = {
      id: "s1",
      threadId: "t1",
      provider: "codex",
      externalSessionId: "ext-1",
      model: "gpt-5",
      effort: "medium",
      state: "active",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
      resumeCursor: "cursor-1",
    };
    assert.deepStrictEqual(providerSessionNative(validSession), validSession);
    assert.strictEqual(providerSessionNative(null), null);
    assert.strictEqual(providerSessionNative({ ...validSession, provider: "nope" }), null);
    assert.strictEqual(providerSessionNative({ ...validSession, state: "weird" }), null);
    const noCursor: DynamicRecord = {
      id: "s1",
      threadId: "t1",
      provider: "codex",
      externalSessionId: "ext-1",
      model: "gpt-5",
      effort: "medium",
      state: "active",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    };
    assert.strictEqual(providerSessionNative(noCursor), null);
    assert.deepStrictEqual(providerSessionNative({ ...validSession, resumeCursor: null }), {
      ...validSession,
      resumeCursor: null,
    });

    const validSummary: DynamicRecord = {
      id: "sum-1",
      threadId: "t1",
      throughMessageId: "m9",
      text: "summary text",
      estimatedTokens: 42,
      createdAt: "2026-01-01T00:00:00.000Z",
    };
    assert.deepStrictEqual(summaryNative(validSummary), validSummary);
    assert.strictEqual(summaryNative(null), null);
    assert.strictEqual(summaryNative({ ...validSummary, estimatedTokens: "42" }), null);
    const noThrough: DynamicRecord = {
      id: "sum-1",
      threadId: "t1",
      text: "summary text",
      estimatedTokens: 42,
      createdAt: "2026-01-01T00:00:00.000Z",
    };
    assert.strictEqual(summaryNative(noThrough), null);
    assert.deepStrictEqual(summaryNative({ ...validSummary, throughMessageId: null }), {
      ...validSummary,
      throughMessageId: null,
    });

    assert.deepStrictEqual(
      turnSessionIdsNative({
        turnProviderSessionIds: { turn1: "sess1", turn2: null, turn3: 42, turn4: "sess4" },
      }),
      [
        ["turn1", "sess1"],
        ["turn2", null],
        ["turn4", "sess4"],
      ],
    );
    assert.deepStrictEqual(turnSessionIdsNative(null), []);
    assert.deepStrictEqual(turnSessionIdsNative({ turnProviderSessionIds: "nope" }), []);
    assert.deepStrictEqual(turnSessionIdsNative("junk"), []);

    const message = {
      id: "m1",
      turnId: "t1",
      author: "user",
      text: "hi",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
    };
    assert.deepStrictEqual(
      decodeHistoryMessages([
        {
          message_json: JSON.stringify(message),
          provider_session_id: "sess-9",
          before_reset: 1,
        },
        {
          message_json: JSON.stringify({ ...message, id: "m2" }),
          provider_session_id: null,
          before_reset: 0,
        },
      ]),
      [
        { message, providerSessionId: "sess-9", beforeReset: true },
        { message: { ...message, id: "m2" }, providerSessionId: null, beforeReset: false },
      ],
    );
    assert.throws(
      () => decodeHistoryMessages([{ message_json: JSON.stringify(message), provider_session_id: null }]),
      /Invalid SQLite column before_reset/u,
    );
  } catch {
    pass = false;
  }
  process.env.OPENBOT_THREAD_REPLAY_DISABLED = "1";
  const disabledUndefined =
    providerSessionNative(null) === undefined &&
    summaryNative(null) === undefined &&
    turnSessionIdsNative({}) === undefined;
  delete process.env.OPENBOT_THREAD_REPLAY_DISABLED;
  results.push({ name: "direct-decoder-checks", pass: pass && disabledUndefined });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_THREAD_REPLAY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `thread replay library not found at ${libraryPath}`);

  await replayChecks();
  directChecks();

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
