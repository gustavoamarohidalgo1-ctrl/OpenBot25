import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { AgentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { databaseRows } from "../src/backend/database/database-rows";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-writer-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-writer.exe" : "openbot-conversation-writer",
);
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const SUBSET_TABLES = [
  "agent_usage_activity",
  "file_deletion_outbox",
  "orchestration_command_receipts",
  "orchestration_events",
  "projection_agents",
  "projection_attachments",
  "projection_deleted_thread_messages",
  "projection_deliveries",
  "projection_mailbox_idempotency",
  "projection_mailbox_messages",
  "projection_pinned_thread_messages",
  "projection_queue_state",
  "projection_reactions",
  "projection_thread_activities",
  "projection_thread_messages",
  "projection_thread_read_baselines",
  "projection_thread_reads",
  "projection_threads",
  "projection_turns",
  "provider_history_imports",
  "provider_history_staging",
  "provider_history_turns",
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
  if (typeof value === "string" && UUID_PATTERN.test(value)) return "<uuid>";
  if (column === "command_id" && typeof value === "string") {
    return value
      .replace(/^(conversation|mailbox):.*$/, "$1:<random>")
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

function dumpSubset(database: OpenBotDatabase): { [table: string]: { [column: string]: DumpValue }[] } {
  const out: { [table: string]: { [column: string]: DumpValue }[] } = {};
  for (const table of SUBSET_TABLES) {
    const rows = databaseRows(database.connection.prepare(`SELECT * FROM "${table}"`).all()).map((row) => {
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

function userMessage(id: string, text: string, createdAt: string): ConversationMessage {
  return { id, author: "user", text, createdAt, status: "completed" };
}

function assistantMessage(
  id: string,
  text: string,
  createdAt: string,
  extra: Partial<ConversationMessage> = {},
): ConversationMessage {
  return { id, turnId: "turn-1", author: "assistant", text, createdAt, status: "completed", ...extra };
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

async function createDatabase(nativePath?: string): Promise<OpenBotDatabase> {
  const root = await mkdtemp(join(tmpdir(), "openbot-conversation-writer-"));
  const database = new OpenBotDatabase(root, undefined, undefined, undefined, undefined, nativePath);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  database.replaceAgents("cmd-agents-1", [chief()], "agents.imported");
  return database;
}

const syncDb = await createDatabase();
const nativeDb = await createDatabase(BINARY);
const threadId = "openbot-thread-chief";
const stepNames: string[] = [];

type Outcome = { ok: true; text: string } | { ok: false; name: string; message: string };

function toOutcome(error: unknown): Outcome {
  const err = error instanceof Error ? error : new Error(String(error));
  return { ok: false, name: err.constructor.name, message: err.message };
}

type ChangesInput = {
  agentId: string;
  threadId: string;
  activeTurnId: string | null;
  changedMessages: ConversationMessage[];
  removedMessageIds?: string[];
  eventType: string;
  detail?: unknown;
  commandId?: string;
  deletedMessageIds?: string[];
};

async function compareStep(name: string, makeInput: () => ChangesInput): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncOutcome = { ok: true, text: stableReturn(syncDb.persistConversationChanges(makeInput())) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(Effect.result(nativeDb.persistConversationChangesAsync(makeInput())));
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

type AppendInput = Parameters<OpenBotDatabase["appendConversationMessage"]>[0];

async function compareAppendStep(name: string, makeInput: () => AppendInput, compareMessage = true): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncOutcome = { ok: true, text: stableReturn(syncDb.appendConversationMessage(makeInput())) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(Effect.result(nativeDb.appendConversationMessageAsync(makeInput())));
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (compareMessage && !syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

const step1 = (): ChangesInput => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [
    userMessage("user-1", "Question one", "2026-08-20T10:00:00.000Z"),
    assistantMessage("assistant-1", "Answer one", "2026-08-20T10:00:01.000Z"),
  ],
  eventType: "conversation.message-edited",
  commandId: "cmd-changes-1",
});

await compareStep("changes-add", step1);
const hashAfterStep1 = createHash("sha256")
  .update(stable(dumpSubset(nativeDb)))
  .digest("hex");
await compareStep("changes-retry", step1);
assert.equal(
  createHash("sha256")
    .update(stable(dumpSubset(nativeDb)))
    .digest("hex"),
  hashAfterStep1,
  "receipt retry changed the native dump",
);

await compareStep("changes-edit-remove", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [assistantMessage("assistant-1", "Answer one edited", "2026-08-20T10:00:01.000Z")],
  removedMessageIds: ["user-1"],
  eventType: "conversation.message-edited",
}));

await compareStep("changes-attachment", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [
    assistantMessage("assistant-1", "Answer one edited", "2026-08-20T10:00:01.000Z", {
      attachments: [
        {
          id: "att-9",
          name: "shot.png",
          size: 5,
          kind: "image",
          mimeType: "image/png",
          previewKind: "image",
          previewUrl: null,
        },
      ],
    }),
  ],
  eventType: "conversation.message-edited",
}));

const snapshotMessages = (): ConversationMessage[] => [
  assistantMessage("assistant-1", "Answer one edited", "2026-08-20T10:00:01.000Z"),
  assistantMessage("assistant-2", "Answer two", "2026-08-20T10:00:02.000Z"),
];
await compareStep("snapshot-updated-1", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: snapshotMessages(),
  eventType: "conversation.snapshot-updated",
}));
await compareStep("snapshot-updated-2", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [
    assistantMessage("assistant-1", "Answer one edited again", "2026-08-20T10:00:01.000Z"),
    assistantMessage("assistant-2", "Answer two", "2026-08-20T10:00:02.000Z"),
  ],
  eventType: "conversation.snapshot-updated",
}));

await compareStep("tombstone-message", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [
    assistantMessage("assistant-2", "Resurrected answer", "2026-08-20T10:00:02.000Z"),
    assistantMessage("assistant-1", "Answer one edited again", "2026-08-20T10:00:01.000Z"),
  ],
  deletedMessageIds: ["assistant-2"],
  eventType: "conversation.message-edited",
}));

await compareStep("future-message", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [assistantMessage("assistant-future", "Future answer", "2030-01-01T00:00:00.000Z")],
  eventType: "conversation.message-edited",
}));
await compareStep("future-message-earlier-change", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [assistantMessage("assistant-future", "Future answer edited", "2026-08-20T10:00:03.000Z")],
  eventType: "conversation.message-edited",
}));
assert.equal(
  stableReturn(nativeDb.readConversation("chief", threadId).messages),
  stableReturn(syncDb.readConversation("chief", threadId).messages),
  "conversations differ after future-timestamp keep",
);
const futureNative = nativeDb.readConversation("chief", threadId).messages.find((m) => m.id === "assistant-future");
assert.equal(futureNative?.createdAt, "2030-01-01T00:00:00.000Z", "stored future timestamp must win");

await compareStep("turn-completed", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [assistantMessage("assistant-1", "Answer one edited again", "2026-08-20T10:00:01.000Z")],
  eventType: "turn.completed",
  detail: { turnId: "turn-1", status: "completed" },
}));
await compareStep("turn-interrupted-restart", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  changedMessages: [],
  eventType: "turn.interrupted-by-restart",
  detail: {},
}));

await compareStep("unknown-agent", () => ({
  agentId: "ghost",
  threadId,
  activeTurnId: null,
  changedMessages: [userMessage("user-9", "Boo", "2026-08-20T10:00:09.000Z")],
  eventType: "conversation.message-edited",
}));
await compareStep("wrong-thread", () => ({
  agentId: "chief",
  threadId: "openbot-thread-second",
  activeTurnId: null,
  changedMessages: [userMessage("user-9", "Boo", "2026-08-20T10:00:09.000Z")],
  eventType: "conversation.message-edited",
}));

const appendNew = (): AppendInput => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  message: assistantMessage("assistant-9", "Appended answer", "2026-08-20T10:00:09.000Z", {
    attachments: [
      {
        id: "att-10",
        name: "clip.png",
        size: 7,
        kind: "image",
        mimeType: "image/png",
        previewKind: "image",
        previewUrl: null,
      },
    ],
  }),
  eventType: "response.completed",
  commandId: "cmd-append-1",
});

await compareAppendStep("append-new", appendNew);
const hashBeforeAppendRetry = createHash("sha256")
  .update(stable(dumpSubset(nativeDb)))
  .digest("hex");
await compareAppendStep("append-retry", appendNew);
assert.equal(
  createHash("sha256")
    .update(stable(dumpSubset(nativeDb)))
    .digest("hex"),
  hashBeforeAppendRetry,
  "append retry changed the native dump",
);

await compareAppendStep("append-deleted", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  message: assistantMessage("assistant-2", "Resurrected by append", "2026-08-20T10:00:02.000Z"),
  eventType: "response.completed",
}));

await compareAppendStep("append-keepnew-future", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  message: assistantMessage("assistant-future-2", "Future append", "2026-08-20T10:00:10.000Z"),
  eventType: "response.completed",
}));
const appendedFuture = nativeDb
  .readConversation("chief", threadId)
  .messages.find((message) => message.id === "assistant-future-2");
assert.equal(
  appendedFuture?.createdAt,
  "2030-01-01T00:00:00.002Z",
  "append must keep the stored future timestamp floor",
);

await compareAppendStep("append-unknown-agent", () => ({
  agentId: "ghost",
  threadId,
  activeTurnId: null,
  message: userMessage("user-9", "Boo", "2026-08-20T10:00:09.000Z"),
  eventType: "response.completed",
}));
await compareAppendStep("append-wrong-thread", () => ({
  agentId: "chief",
  threadId: "openbot-thread-second",
  activeTurnId: null,
  message: userMessage("user-9", "Boo", "2026-08-20T10:00:09.000Z"),
  eventType: "response.completed",
}));

type StreamingWrite = Parameters<OpenBotDatabase["persistStreamingMessage"]>[0];

async function compareStreamingStep(
  name: string,
  makeWrite: (snapshot: ReturnType<OpenBotDatabase["readConversation"]>) => StreamingWrite,
  compareMessage = true,
): Promise<void> {
  let syncOutcome: Outcome;
  try {
    const snapshot = syncDb.readConversation("chief", threadId);
    syncOutcome = {
      ok: true,
      text: stableReturn(syncDb.persistStreamingMessage(makeWrite(structuredClone(snapshot)))),
    };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const nativeSnapshot = nativeDb.readConversation("chief", threadId);
  const resolved = await Effect.runPromise(
    Effect.result(nativeDb.persistStreamingMessageAsync(makeWrite(structuredClone(nativeSnapshot)))),
  );
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (compareMessage && !syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

function streamedWrite(
  snapshot: ReturnType<OpenBotDatabase["readConversation"]>,
  messageId: string,
  text: string,
  commandId?: string,
): StreamingWrite {
  const message = snapshot.messages.find((candidate) => candidate.id === messageId);
  assert.ok(message, `message ${messageId} must exist in the snapshot`);
  message.text = text;
  return {
    snapshot,
    messageId,
    eventType: "response.delta-flushed",
    ...(commandId ? { commandId } : {}),
  };
}

await compareStreamingStep("stream-first", (snapshot) =>
  streamedWrite(snapshot, "assistant-1", "streamed v1", "cmd-stream-1"),
);
const hashBeforeStreamRetry = createHash("sha256")
  .update(stable(dumpSubset(nativeDb)))
  .digest("hex");
await compareStreamingStep("stream-retry", (snapshot) =>
  streamedWrite(snapshot, "assistant-1", "streamed v1", "cmd-stream-1"),
);
assert.equal(
  createHash("sha256")
    .update(stable(dumpSubset(nativeDb)))
    .digest("hex"),
  hashBeforeStreamRetry,
  "stream retry changed the native dump",
);
await compareStreamingStep("stream-second-supersede", (snapshot) =>
  streamedWrite(snapshot, "assistant-1", "streamed v2"),
);

function batchResultsText(results: ReturnType<OpenBotDatabase["persistStreamingMessages"]>): string {
  return stableReturn(results.map((entry) => ("revision" in entry ? entry.revision : "error")));
}

async function compareBatchStep(
  name: string,
  makeWrites: (snapshot: ReturnType<OpenBotDatabase["readConversation"]>) => StreamingWrite[],
): Promise<void> {
  const syncSnapshot = syncDb.readConversation("chief", threadId);
  const syncResults = syncDb.persistStreamingMessages(makeWrites(structuredClone(syncSnapshot)));
  const nativeSnapshot = nativeDb.readConversation("chief", threadId);
  const resolved = await Effect.runPromise(
    Effect.result(nativeDb.persistStreamingMessagesAsync(makeWrites(structuredClone(nativeSnapshot)))),
  );
  assert.equal(resolved._tag, "Success", `step ${name} native batch failed`);
  assert.equal(batchResultsText(resolved.success), batchResultsText(syncResults), `step ${name} results differ`);
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

await compareBatchStep("stream-batch", (snapshot) => [
  streamedWrite(snapshot, "assistant-1", "streamed v3"),
  streamedWrite(snapshot, "assistant-9", "appended streamed"),
]);

await compareBatchStep("stream-batch-with-error", (snapshot) => {
  const good = streamedWrite(snapshot, "assistant-1", "streamed v4");
  const ghostSnapshot = structuredClone(snapshot);
  ghostSnapshot.agentId = "ghost";
  const bad: StreamingWrite = {
    snapshot: ghostSnapshot,
    messageId: "assistant-1",
    eventType: "response.delta-flushed",
  };
  return [good, bad];
});

await compareStreamingStep("stream-unknown-agent", (snapshot) => {
  snapshot.agentId = "ghost";
  return streamedWrite(snapshot, "assistant-1", "streamed v5");
});
await compareStreamingStep("stream-missing-message", (snapshot) => ({
  snapshot,
  messageId: "nope",
  eventType: "response.delta-flushed",
}));
await compareStreamingStep("stream-deleted-message", (snapshot) => {
  snapshot.messages.push(assistantMessage("assistant-2", "Resurrected stream", "2026-08-20T10:00:02.000Z"));
  return {
    snapshot,
    messageId: "assistant-2",
    eventType: "response.delta-flushed",
  };
});

interface SnapshotStep {
  snapshot: ReturnType<OpenBotDatabase["readConversation"]>;
  eventType: string;
  payload?: unknown;
  commandId?: string;
}

async function compareSnapshotStep(name: string, make: () => SnapshotStep): Promise<void> {
  let syncOutcome: Outcome;
  try {
    const step = make();
    syncOutcome = {
      ok: true,
      text: stableReturn(syncDb.persistConversation(step.snapshot, step.eventType, step.payload ?? {}, step.commandId)),
    };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const nativeStep = make();
  const resolved = await Effect.runPromise(
    Effect.result(
      nativeDb.persistConversationAsync(
        nativeStep.snapshot,
        nativeStep.eventType,
        nativeStep.payload ?? {},
        nativeStep.commandId,
      ),
    ),
  );
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

const snapshotFull = (): SnapshotStep => ({
  snapshot: {
    agentId: "chief",
    threadId,
    activeTurnId: "turn-1",
    revision: 0,
    messages: [
      userMessage("user-1", "Full question", "2026-08-20T10:00:20.000Z"),
      assistantMessage("assistant-1", "Full answer", "2026-08-20T10:00:21.000Z"),
    ],
  },
  eventType: "conversation.snapshot-updated",
  payload: {},
  commandId: "cmd-snapshot-1",
});

await compareSnapshotStep("snapshot-full", snapshotFull);
const hashBeforeSnapshotRetry = createHash("sha256")
  .update(stable(dumpSubset(nativeDb)))
  .digest("hex");
await compareSnapshotStep("snapshot-retry", snapshotFull);
assert.equal(
  createHash("sha256")
    .update(stable(dumpSubset(nativeDb)))
    .digest("hex"),
  hashBeforeSnapshotRetry,
  "snapshot retry changed the native dump",
);

await compareSnapshotStep("snapshot-turn-end", () => ({
  snapshot: {
    agentId: "chief",
    threadId,
    activeTurnId: "turn-1",
    revision: 0,
    messages: [assistantMessage("assistant-1", "Full answer final", "2026-08-20T10:00:21.000Z")],
  },
  eventType: "turn.completed",
  payload: { turnId: "turn-1", status: "completed" },
  commandId: "cmd-snapshot-end",
}));

await compareSnapshotStep("snapshot-unknown-agent", () => ({
  snapshot: {
    agentId: "ghost",
    threadId,
    activeTurnId: null,
    revision: 0,
    messages: [userMessage("user-1", "Boo", "2026-08-20T10:00:20.000Z")],
  },
  eventType: "conversation.snapshot-updated",
}));

await compareSnapshotStep("snapshot-no-thread", () => ({
  snapshot: {
    agentId: "chief",
    threadId: null,
    activeTurnId: null,
    revision: 7,
    messages: [],
  },
  eventType: "conversation.snapshot-updated",
}));

type UpsertInput = Parameters<OpenBotDatabase["upsertProviderHistoryMessage"]>[0];

async function compareUpsertStep(
  name: string,
  makeInput: (database: OpenBotDatabase) => UpsertInput,
  compareMessage = true,
): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncOutcome = { ok: true, text: stableReturn(syncDb.upsertProviderHistoryMessage(makeInput(syncDb))) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(
    Effect.result(nativeDb.upsertProviderHistoryMessageAsync(makeInput(nativeDb))),
  );
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (compareMessage && !syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  const nativeDump = dumpSubset(nativeDb);
  const syncDump = dumpSubset(syncDb);
  for (const table of Object.keys(syncDump)) {
    const syncRows = syncDump[table] ?? [];
    const nativeRows = nativeDump[table] ?? [];
    assert.equal(nativeRows.length, syncRows.length, `step ${name} table ${table} row count differs`);
    for (let index = 0; index < syncRows.length; index += 1) {
      const syncRow = syncRows[index];
      const nativeRow = nativeRows[index];
      assert.ok(syncRow && nativeRow);
      assert.equal(
        stable(nativeRow),
        stable(syncRow),
        `step ${name} table ${table} row ${index} differs: native=${stable(nativeRow)} sync=${stable(syncRow)}`,
      );
    }
  }
  stepNames.push(name);
}

await compareUpsertStep("upsert-new", () => ({
  agentId: "chief",
  threadId,
  message: userMessage("up-1", "Imported question", "2026-08-20T10:00:30.000Z"),
}));

await compareUpsertStep("upsert-merge", () => ({
  agentId: "chief",
  threadId,
  activeTurnId: "turn-1",
  message: assistantMessage("up-1", "Imported evolved", "2026-08-20T10:00:31.000Z", {
    attachments: [
      {
        id: "att-up1",
        name: "clip.png",
        size: 7,
        kind: "image",
        mimeType: "image/png",
        previewKind: "image",
        previewUrl: null,
      },
    ],
  }),
}));

for (const database of [syncDb, nativeDb]) {
  const importedActivity = databaseRows(
    database.connection
      .prepare(
        "SELECT created_at FROM projection_thread_activities WHERE thread_id = ? ORDER BY last_event_sequence DESC LIMIT 1",
      )
      .all(threadId),
  )[0];
  assert.equal(importedActivity?.created_at, "2026-08-20T10:00:31.000Z");
  const importedMessage = database
    .readConversation("chief", threadId)
    .messages.find((message) => message.id === "up-1");
  assert.ok(importedMessage);
  assert.equal(importedMessage.createdAt, "2026-08-20T10:00:30.000Z");
  const partialText = userMessage("new-partial", "🌎".slice(0, 1), "2026-08-20T10:00:32.000Z");
  const changedText = { ...importedMessage, text: "Edited" };
  assert.deepEqual(database.changedConversationMessages(threadId, [importedMessage, partialText, changedText]), [
    partialText,
    changedText,
  ]);
  assert.deepEqual(
    database.changedConversationMessages(threadId, [changedText], new Map([[changedText.id, changedText]])),
    [],
  );
}

const hashBeforeUpsertNoop = createHash("sha256")
  .update(stable(dumpSubset(nativeDb)))
  .digest("hex");
await compareUpsertStep("upsert-noop-fastpath", (database) => {
  const stored = database.readConversation("chief", threadId).messages.find((message) => message.id === "up-1");
  assert.ok(stored);
  return {
    agentId: "chief",
    threadId,
    message: structuredClone(stored),
  };
});
assert.equal(
  createHash("sha256")
    .update(stable(dumpSubset(nativeDb)))
    .digest("hex"),
  hashBeforeUpsertNoop,
  "upsert noop fast path changed the native dump",
);

await compareUpsertStep("upsert-deleted", () => ({
  agentId: "chief",
  threadId,
  message: assistantMessage("assistant-2", "Resurrected import", "2026-08-20T10:00:02.000Z"),
}));

await compareUpsertStep("upsert-unknown-agent", () => ({
  agentId: "ghost",
  threadId,
  message: userMessage("up-9", "Boo", "2026-08-20T10:00:32.000Z"),
}));

await compareUpsertStep("upsert-wrong-thread", () => ({
  agentId: "chief",
  threadId: "openbot-thread-second",
  message: userMessage("up-9", "Boo", "2026-08-20T10:00:32.000Z"),
}));

await compareUpsertStep("upsert-image-first", () => ({
  agentId: "chief",
  threadId,
  message: assistantMessage("img-1", "", "2026-08-20T10:00:40.000Z", {
    itemType: "image_generation",
    status: "failed",
    imageGeneration: { prompt: "cat", resolution: "1024x1024", aspectRatio: "square", error: "boom" },
  }),
}));

await compareUpsertStep("upsert-image-merge", () => ({
  agentId: "chief",
  threadId,
  message: assistantMessage("img-1", "", "2026-08-20T10:00:41.000Z", {
    itemType: "image_generation",
    status: "completed",
    imageGeneration: { resolution: "bad-size", aspectRatio: "landscape" },
  }),
}));
const imageNative = nativeDb.readConversation("chief", threadId).messages.find((m) => m.id === "img-1");
assert.equal(imageNative?.status, "failed", "kept unsaved image status must stay failed");
assert.equal(imageNative?.imageGeneration?.prompt, "cat");
assert.equal(imageNative?.imageGeneration?.resolution, "1024x1024");
assert.equal(imageNative?.imageGeneration?.error, "boom");

async function compareDeleteStep(name: string, input: { agentId: string; threadId: string }): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncOutcome = { ok: true, text: stableReturn(syncDb.deleteThreadHistory(input)) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(Effect.result(nativeDb.deleteThreadHistoryAsync(input)));
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(resolved.success) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (syncOutcome.ok && nativeOutcome.ok) {
    assert.equal(nativeOutcome.text, syncOutcome.text, `step ${name} return values differ`);
  } else if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

await compareDeleteStep("delete-history", { agentId: "chief", threadId });
assert.equal(
  stableReturn(nativeDb.readConversation("chief", threadId).messages),
  stableReturn(syncDb.readConversation("chief", threadId).messages),
  "conversations differ after delete",
);
await compareDeleteStep("delete-history-again", { agentId: "chief", threadId });
await compareDeleteStep("delete-unknown-agent", { agentId: "ghost", threadId });
await compareDeleteStep("delete-missing-thread", { agentId: "chief", threadId: "openbot-thread-second" });

function seedStaging(database: OpenBotDatabase): void {
  database.ensureProviderHistoryImport({
    sessionId: "sess-1",
    threadId,
    provider: "codex",
    externalSessionId: "ext-sess",
  });
  const db = database.connection;
  db.prepare(
    `INSERT INTO provider_history_turns (session_id, turn_id, turn_status, turn_started_at, complete, imported, updated_at)
     VALUES ('sess-1', 'turn-1', 'completed', 1, 1, 0, '2026-08-20T10:00:00.000Z')`,
  ).run();
  const insertStaged = db.prepare(
    `INSERT INTO provider_history_staging (session_id, turn_id, item_key, item_index, item_json, imported, updated_at)
     VALUES ('sess-1', 'turn-1', ?, ?, ?, 0, '2026-08-20T10:00:00.000Z')`,
  );
  for (let index = 0; index < 3; index += 1) {
    insertStaged.run(`item-${index}`, index, JSON.stringify({ type: "message", text: `staged ${index}` }));
  }
}

type ImportInput = Parameters<OpenBotDatabase["importProviderHistoryMessages"]>[0];

async function compareImportStep(name: string, makeInput: () => ImportInput): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncDb.importProviderHistoryMessages(makeInput());
    syncOutcome = { ok: true, text: "done" };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(Effect.result(nativeDb.importProviderHistoryMessagesAsync(makeInput())));
  const nativeOutcome: Outcome = resolved._tag === "Success" ? { ok: true, text: "done" } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

seedStaging(syncDb);
seedStaging(nativeDb);

await compareImportStep("import-partial", () => ({
  sessionId: "sess-1",
  turnId: "turn-1",
  agentId: "chief",
  threadId,
  messages: [
    userMessage("imp-1", "Import one", "2026-08-20T10:00:30.000Z"),
    assistantMessage("imp-2", "Import two", "2026-08-20T10:00:31.000Z"),
  ],
  throughItemIndex: 1,
  complete: false,
}));

await compareImportStep("import-complete-compact", () => ({
  sessionId: "sess-1",
  turnId: "turn-1",
  agentId: "chief",
  threadId,
  messages: [assistantMessage("imp-3", "Import three", "2026-08-20T10:00:32.000Z")],
  throughItemIndex: 2,
  complete: true,
  compact: true,
}));

await compareImportStep("import-invalid-progress", () => ({
  sessionId: "sess-1",
  turnId: "turn-1",
  agentId: "chief",
  threadId,
  messages: [userMessage("imp-4", "Import four", "2026-08-20T10:00:33.000Z")],
  throughItemIndex: -1,
  complete: false,
}));

await compareImportStep("import-unknown-agent", () => ({
  sessionId: "sess-1",
  turnId: "turn-1",
  agentId: "ghost",
  threadId,
  messages: [userMessage("imp-5", "Import five", "2026-08-20T10:00:34.000Z")],
  complete: false,
}));

type AgentsModelChange = Parameters<OpenBotDatabase["replaceAgents"]>[3];

async function compareAgentsStep(
  name: string,
  commandId: string,
  makeAgents: () => AgentSummary[],
  eventType = "agents.updated",
  modelChange?: AgentsModelChange,
): Promise<void> {
  let syncOutcome: Outcome;
  try {
    syncDb.replaceAgents(commandId, makeAgents(), eventType, modelChange);
    syncOutcome = { ok: true, text: stableReturn(null) };
  } catch (error) {
    syncOutcome = toOutcome(error);
  }
  const resolved = await Effect.runPromise(
    Effect.result(nativeDb.replaceAgentsAsync(commandId, makeAgents(), eventType, modelChange)),
  );
  const nativeOutcome: Outcome =
    resolved._tag === "Success" ? { ok: true, text: stableReturn(null) } : toOutcome(resolved.failure);
  assert.equal(nativeOutcome.ok, syncOutcome.ok, `step ${name} outcome differs`);
  if (!syncOutcome.ok && !nativeOutcome.ok) {
    assert.equal(nativeOutcome.message, syncOutcome.message, `step ${name} error message differs`);
  }
  assert.equal(stable(dumpSubset(nativeDb)), stable(dumpSubset(syncDb)), `step ${name} dumps differ`);
  stepNames.push(name);
}

const renamedChief = (): AgentSummary => ({
  ...chief(),
  name: "Chief Renamed",
  model: "gpt-5.6-sol",
  updatedAt: "2026-08-18T10:05:00.000Z",
});
const sideAgent = (): AgentSummary => ({
  ...chief(),
  id: "side",
  name: "Side",
  threadId: "openbot-thread-side",
  updatedAt: "2026-08-18T10:05:00.000Z",
  avatarSeed: "side",
});
const highChief = (): AgentSummary => ({ ...renamedChief(), reasoningEffort: "high" });

await compareAgentsStep("agents-replace-two", "agents-step-1", () => [renamedChief(), sideAgent()]);
await compareAgentsStep("agents-replace-retry", "agents-step-1", () => [renamedChief(), sideAgent()]);
await compareAgentsStep("agents-replace-drop", "agents-step-3", () => [renamedChief()]);
await compareAgentsStep("agents-replace-model-change", "agents-step-4", () => [highChief()], "agent.model-changed", {
  initiatingAgentId: "chief",
  targetAgentId: "chief",
  previous: { provider: "codex", model: "gpt-5.6-sol", reasoningEffort: "medium" },
  next: { provider: "codex", model: "gpt-5.6-sol", reasoningEffort: "high" },
});
await compareAgentsStep("agents-replace-prune-keeps-model", "agents-step-5", () => [highChief()]);
await compareAgentsStep("agents-replace-duplicate", "agents-step-6", () => [chief(), chief()]);

const fallbackDb = await createDatabase(join(syncDb.userDataPath, "no-such-writer-binary"));
const fallbackResolved = await Effect.runPromise(Effect.result(fallbackDb.persistConversationChangesAsync(step1())));
assert.equal(fallbackResolved._tag, "Success", "missing binary must fall back to sync");
const syncOnlyDb = await createDatabase();
syncOnlyDb.persistConversationChanges(step1());
assert.equal(stable(dumpSubset(fallbackDb)), stable(dumpSubset(syncOnlyDb)), "fallback dump differs from sync dump");
const fallbackAppend = await Effect.runPromise(Effect.result(fallbackDb.appendConversationMessageAsync(appendNew())));
assert.equal(fallbackAppend._tag, "Success", "missing binary append must fall back to sync");
syncOnlyDb.appendConversationMessage(appendNew());
assert.equal(
  stable(dumpSubset(fallbackDb)),
  stable(dumpSubset(syncOnlyDb)),
  "fallback append dump differs from sync dump",
);
const fallbackUpsert = await Effect.runPromise(
  Effect.result(
    fallbackDb.upsertProviderHistoryMessageAsync({
      agentId: "chief",
      threadId,
      message: userMessage("up-1", "Imported question", "2026-08-20T10:00:30.000Z"),
    }),
  ),
);
assert.equal(fallbackUpsert._tag, "Success", "missing binary upsert must fall back to sync");
syncOnlyDb.upsertProviderHistoryMessage({
  agentId: "chief",
  threadId,
  message: userMessage("up-1", "Imported question", "2026-08-20T10:00:30.000Z"),
});
assert.equal(
  stable(dumpSubset(fallbackDb)),
  stable(dumpSubset(syncOnlyDb)),
  "fallback upsert dump differs from sync dump",
);
seedStaging(fallbackDb);
seedStaging(syncOnlyDb);
const fallbackImport = await Effect.runPromise(
  Effect.result(
    fallbackDb.importProviderHistoryMessagesAsync({
      sessionId: "sess-1",
      turnId: "turn-1",
      agentId: "chief",
      threadId,
      messages: [userMessage("imp-1", "Import one", "2026-08-20T10:00:30.000Z")],
      throughItemIndex: 0,
      complete: false,
    }),
  ),
);
assert.equal(fallbackImport._tag, "Success", "missing binary import must fall back to sync");
syncOnlyDb.importProviderHistoryMessages({
  sessionId: "sess-1",
  turnId: "turn-1",
  agentId: "chief",
  threadId,
  messages: [userMessage("imp-1", "Import one", "2026-08-20T10:00:30.000Z")],
  throughItemIndex: 0,
  complete: false,
});
assert.equal(
  stable(dumpSubset(fallbackDb)),
  stable(dumpSubset(syncOnlyDb)),
  "fallback import dump differs from sync dump",
);
const fallbackDelete = await Effect.runPromise(
  Effect.result(fallbackDb.deleteThreadHistoryAsync({ agentId: "chief", threadId })),
);
assert.equal(fallbackDelete._tag, "Success", "missing binary delete must fall back to sync");
const syncDeleteRevision = syncOnlyDb.deleteThreadHistory({ agentId: "chief", threadId });
assert.equal(fallbackDelete.success, syncDeleteRevision, "fallback delete revision differs");
assert.equal(
  stable(dumpSubset(fallbackDb)),
  stable(dumpSubset(syncOnlyDb)),
  "fallback delete dump differs from sync dump",
);
syncOnlyDb.close();
fallbackDb.close();

const queueDb = await createDatabase(BINARY);
try {
  for (const reaction of [null, null, "👍", null]) {
    await Effect.runPromise(
      queueDb.persistConversationChangesAsync({
        agentId: "chief",
        threadId,
        activeTurnId: null,
        eventType: "conversation.snapshot-updated",
        changedMessages: [assistantMessage("repeat", "Status", "2026-08-20T10:00:01.000Z", { reaction })],
      }),
    );
  }
  const queueUpdates = databaseRows(
    queueDb.connection
      .prepare(
        "SELECT sequence FROM orchestration_events WHERE aggregate_id = ? AND event_type = 'conversation.snapshot-updated'",
      )
      .all(threadId),
  );
  assert.equal(queueUpdates.length, 2);
  const liveMessages = queueDb.readConversation("chief", threadId).messages;
  assert.deepEqual(queueDb.rebuildThreadProjection(threadId).messages, liveMessages);
} finally {
  queueDb.close();
}

const finalDump = stable(dumpSubset(nativeDb));
const report = {
  passed: true,
  steps: stepNames,
  finalHash: createHash("sha256").update(finalDump).digest("hex"),
};
syncDb.close();
nativeDb.close();
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
