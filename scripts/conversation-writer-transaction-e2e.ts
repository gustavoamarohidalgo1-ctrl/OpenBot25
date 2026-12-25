import assert from "node:assert/strict";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AgentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { ConversationWriterService } from "../src/backend/database/conversation-writer-native";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { type MailboxRowsWrite, mailboxRows, savedMailboxRows, saveMailboxRows } from "./mailbox-rows";

const output = resolve(import.meta.dirname, "../.openbot-build/conversation-writer-transaction-e2e");
const binary = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-writer.exe" : "openbot-conversation-writer",
);
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const threadId = "openbot-thread-chief";
const time = "2026-10-01T12:00:00.000Z";
const agent: AgentSummary = {
  id: "chief",
  provider: "codex",
  name: "Chief",
  title: "Coordinator",
  description: "",
  notifications: true,
  model: "gpt-5.6-luna",
  reasoningEffort: "medium",
  threadId,
  workspacePath: root,
  preview: "",
  updatedAt: time,
  avatarSeed: "chief",
  avatarHue: null,
  avatarUrl: null,
};

class NativeDatabase extends OpenBotDatabase {
  directSnapshots = false;
  override persistConversation(...input: Parameters<OpenBotDatabase["persistConversation"]>) {
    if (!this.directSnapshots) throw new Error("Unexpected snapshot fallback.");
    return super.persistConversation(...input);
  }
  readonly retries: string[] = [];
  override persistStreamingMessages(inputs: Parameters<OpenBotDatabase["persistStreamingMessages"]>[0]) {
    for (const input of inputs) {
      if (input.commandId !== "stream-rejected") throw new Error("Unexpected streaming fallback.");
      this.retries.push(input.commandId);
    }
    return super.persistStreamingMessages(inputs);
  }
}
const db = new NativeDatabase(root, undefined, undefined, undefined, undefined, binary);
const writer = new ConversationWriterService({ databasePath: db.path, nativePath: binary });
const passed: string[] = [];
const message = (id: string, createdAt = time): ConversationMessage => ({
  id,
  author: "assistant",
  text: `Text ${id} 🌎`,
  createdAt,
  status: "completed",
});
const snapshot = (...messages: ConversationMessage[]): ConversationSnapshot => ({
  agentId: agent.id,
  threadId,
  revision: 0,
  activeTurnId: "live",
  messages,
});
const persistWithMailbox = (
  data: ConversationSnapshot,
  eventType: string,
  mailbox: MailboxRowsWrite,
  commandId?: string,
) => {
  db.directSnapshots = true;
  try {
    return withTransaction(db.connection, () => {
      saveMailboxRows(db, mailbox);
      return db.persistConversation(data, eventType, {}, commandId);
    });
  } finally {
    db.directSnapshots = false;
  }
};
const stream = (data: ConversationSnapshot, id: string) => ({
  snapshot: data,
  messageId: id,
  eventType: "response.delta-flushed",
  commandId: `stream-${id}`,
});
const run = Effect.runPromise;
try {
  await run(db.initialize());
  db.replaceAgents("agents", [agent], "agents.imported");
  const first = message("first");
  const removed = message("removed");
  const future = message("future", "2099-12-31T23:59:59.990Z");
  const persist = (deletedMessageIds: string[], changedMessages: ConversationMessage[]) =>
    db.persistConversationChanges({
      agentId: agent.id,
      threadId,
      activeTurnId: "existing",
      changedMessages,
      deletedMessageIds,
      eventType: "conversation.message-edited",
    });
  persist([], [first, removed]);
  const draft = snapshot(first, removed, future);
  const delayed = db.persistConversationAsync(draft, "test.snapshot", {}, "snapshot");
  const delayedStream = db.persistStreamingMessageAsync(stream(draft, removed.id));
  const revision = persist([removed.id], []);
  assert.equal(await run(delayedStream), revision);
  assert.equal(db.commandResult("stream-removed"), undefined);
  passed.push("Deletion before stream execution");
  const session = db.bindProviderSession({
    threadId,
    provider: "codex",
    externalSessionId: "synthetic",
    model: agent.model,
    effort: "medium",
  });
  const saved = await run(delayed);
  assert.deepEqual(
    saved.messages.map((item) => item.id),
    [first.id, future.id],
  );
  assert.equal(draft.messages.length, 3);
  assert.equal((await run(delayed)).revision, saved.revision);
  const events = db.connection
    .prepare("SELECT payload_json FROM orchestration_events WHERE command_id = ?")
    .all("snapshot");
  assert.equal(events.length, 1);
  const payload = JSON.parse(String(events[0]?.payload_json));
  assert.deepEqual(payload.snapshot.messages, saved.messages);
  assert.equal(payload.recovery.turnProviderSessionIds.existing, null);
  assert.equal(payload.recovery.turnProviderSessionIds.live, session.id);
  passed.push(
    "Saved snapshot excludes a late deletion",
    "Retry keeps one event",
    "Existing null session stays null",
    "New turn uses current provider session",
  );
  const result = persistWithMailbox(draft, "test.combined", {
    eventType: "test.mailbox",
    rows: mailboxRows({ pausedAgentIds: ["chief"] }),
  });
  assert.deepEqual(
    db.readConversation(agent.id, threadId).messages.map((item) => item.id),
    saved.messages.map((item) => item.id),
  );
  const before = savedMailboxRows(db);
  assert.deepEqual(before?.pausedAgentIds, ["chief"]);
  const badMailbox = { commandId: "bad-mailbox", eventType: "test.bad-mailbox", rows: mailboxRows() };
  const badSnapshot = { ...draft, agentId: "unknown" };
  assert.throws(() => persistWithMailbox(badSnapshot, "test.bad", badMailbox, "bad-snapshot"), /Unknown agent/);
  assert.deepEqual(savedMailboxRows(db), before);
  const refused = await run(
    Effect.result(
      writer.run("saveSnapshot", {
        snapshot: badSnapshot,
        commandId: "refused-snapshot",
        eventType: "test.refused",
        detail: {},
      }),
    ),
  );
  assert.equal(refused._tag, "Failure");
  assert.equal(db.commandResult("refused-snapshot"), undefined);
  assert.equal(db.commandResult("bad-mailbox"), undefined);
  assert.equal(db.commandResult("bad-snapshot"), undefined);
  passed.push("Combined write filters deleted rows", "A rejected snapshot rolls back mailbox rows and receipts");
  const newItem = message("new");
  const earlier = message("future");
  const updates = await run(
    db.persistStreamingMessagesAsync([
      stream(snapshot(newItem), newItem.id),
      stream(draft, "missing"),
      stream({ ...draft, threadId: null, revision: 123 }, "orphan"),
      stream(draft, "removed"),
      stream(snapshot(earlier), earlier.id),
    ]),
  );
  assert.equal(updates.length, 5);
  assert.deepEqual(updates.slice(1, 4), [
    { revision: result.revision },
    { revision: 123 },
    { revision: result.revision },
  ]);
  assert.equal(newItem.createdAt, "2099-12-31T23:59:59.991Z");
  assert.equal(earlier.createdAt, future.createdAt);
  const current = db.readConversation(agent.id, threadId);
  assert.equal(current.messages.find((row) => row.id === newItem.id)?.createdAt, newItem.createdAt);
  assert.equal(current.messages.find((row) => row.id === future.id)?.createdAt, future.createdAt);
  assert.ok(!current.messages.some((row) => row.id === removed.id));
  passed.push(
    "Mixed batch returns revisions in request order",
    "New stream follows stored future time",
    "Earlier edit keeps the saved time",
  );
  const accepted = message("accepted");
  const rejected = message("rejected");
  const mixed = await run(
    db.persistStreamingMessagesAsync([
      stream(snapshot(accepted), accepted.id),
      stream({ ...snapshot(rejected), agentId: "unknown" }, rejected.id),
      { ...stream({ ...snapshot(accepted), agentId: "unknown" }, accepted.id), commandId: "stale" },
      { ...stream(snapshot({ ...accepted, text: "Newest" }), accepted.id), commandId: "latest" },
    ]),
  );
  assert.ok(mixed[0] && "revision" in mixed[0]);
  assert.ok(mixed[1] && "error" in mixed[1]);
  assert.ok(mixed[2] && "error" in mixed[2]);
  assert.ok(mixed[3] && "revision" in mixed[3]);
  assert.deepEqual(db.retries, ["stream-rejected"]);
  assert.equal(db.commandResult("stream-accepted"), undefined);
  assert.equal(db.commandResult("stream-rejected"), undefined);
  assert.equal(db.readConversation(agent.id, threadId).messages.find((row) => row.id === accepted.id)?.text, "Newest");
  assert.equal(
    db.connection.prepare("SELECT count(*) AS count FROM orchestration_events WHERE command_id = ?").get("latest")
      ?.count,
    1,
  );
  passed.push("A failed stream rolls back only its own row and the writer returns each result once");
  passed.push("Only failed writes without a newer success are retried");
  const zone = message("zone", "2100-01-02T12:00:00.1+02:00");
  const later = message("later", "2100-01-02T10:30:00.120Z");
  const beforeZone = message("before-zone", "2100-01-02T05:30:00.09-0430");
  for (const item of [zone, later, beforeZone])
    await run(db.persistStreamingMessageAsync(stream(snapshot(item), item.id)));
  assert.equal(zone.createdAt, "2100-01-02T12:00:00.1+02:00");
  assert.equal(later.createdAt, "2100-01-02T10:30:00.120Z");
  assert.equal(beforeZone.createdAt, "2100-01-02T10:00:00.101Z");
  const storedTimes = new Map(db.readConversation(agent.id, threadId).messages.map((row) => [row.id, row.createdAt]));
  for (const item of [zone, later, beforeZone]) assert.equal(storedTimes.get(item.id), item.createdAt);
  passed.push("UTC offsets and short fractions keep the stored and in-memory times equal");
  const noThread = persistWithMailbox({ ...draft, threadId: null, revision: 123 }, "test.orphan", {
    eventType: "test.mailbox-only",
    rows: mailboxRows(),
  });
  assert.equal(noThread.revision, 123);
  assert.deepEqual(noThread.messages, draft.messages);
  assert.notDeepEqual(savedMailboxRows(db), before);
  passed.push("Mailbox-only commit preserves detached conversation");
  assert.deepEqual(db.connection.prepare("PRAGMA foreign_key_check").all(), []);
  assert.equal(db.connection.prepare("PRAGMA integrity_check").get()?.integrity_check, "ok");
  passed.push("SQLite integrity and foreign keys");
  await writeFile(join(output, "report.json"), JSON.stringify({ count: passed.length, passed }, null, 2));
} finally {
  writer.closeSync();
  db.close();
}
