import assert from "node:assert/strict";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { Effect } from "effect";
import { ConversationReadStore } from "../src/backend/conversation-read-store";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { refreshThreadOrder } from "../src/backend/database/thread-message-order";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const output = resolve(import.meta.dirname, "../.openbot-build/conversation-read-store-e2e");
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const threadId = "thread-🌲";
const member = "member-ß";
const time = "2026-02-01T12:00:00.000Z";
const first = "answer-🌍";
const second = "answer-2";
const third = "answer-3";
const passed: string[] = [];

function message(id: string, n: number, itemType?: string): ConversationMessage {
  return {
    id,
    author: n === 0 ? "user" : "assistant",
    text: id,
    status: "completed",
    createdAt: new Date(Date.parse(time) + n * 1000).toISOString(),
    ...(itemType ? { itemType } : {}),
  };
}

const messages = [
  message("user", 0),
  message(first, 1),
  message("note", 2, "commentary"),
  message("routine", 3, "routine-event:trigger"),
  message(second, 4),
  message(third, 5),
];
const snapshot: ConversationSnapshot = { agentId: "agent", threadId, revision: 1, activeTurnId: null, messages };
const state = (throughMessageId: string | null, firstUnreadMessageId: string | null, unreadCount: number) => ({
  throughMessageId,
  firstUnreadMessageId,
  unreadCount,
});
const unread = state(null, first, 3);
const database = new OpenBotDatabase(root);
try {
  await Effect.runPromise(database.initialize());
  const db = database.connection;
  const store = new ConversationReadStore(database);
  db.prepare(`INSERT INTO projection_threads (thread_id,agent_id,title,created_at,updated_at,last_event_sequence)
    VALUES (?, 'agent', 'Test', ?, ?, 1)`).run(threadId, time, time);
  const baseline =
    db.prepare(`INSERT INTO projection_thread_read_baselines (thread_id, through_message_id, initialized_at)
    VALUES (?, ?, ?) ON CONFLICT(thread_id) DO UPDATE SET through_message_id = excluded.through_message_id`);
  baseline.run(threadId, first, time);
  const insert = db.prepare(`INSERT INTO projection_thread_messages
    (thread_id,message_id,author,status,item_type,created_at,ordinal,message_json,last_event_sequence)
    VALUES (?, ?, ?, 'completed', ?, ?, ?, ?, 1)`);
  function add(row: ConversationMessage, index: number) {
    insert.run(threadId, row.id, row.author, row.itemType ?? null, row.createdAt, index, JSON.stringify(row));
    refreshThreadOrder(db, threadId);
  }
  messages.forEach(add);
  const event = (id: string) =>
    db
      .prepare(`SELECT sequence,event_type,payload_json FROM orchestration_events
    WHERE aggregate_type = 'thread-read' AND aggregate_id = ? ORDER BY sequence`)
      .all(`${threadId}:${id}`);
  const saved = (id: string) =>
    db
      .prepare("SELECT through_message_id FROM projection_thread_reads WHERE thread_id = ? AND member_id = ?")
      .get(threadId, id)?.through_message_id;
  assert.deepEqual(store.readState(member, { ...snapshot, threadId: null }), state(null, null, 0));
  assert.equal(saved(member), undefined);
  assert.deepEqual(store.readState(member, snapshot), state(first, second, 2));
  assert.deepEqual(store.readStateForThread(member, threadId), state(first, second, 2));
  assert.equal(saved(member), first);
  assert.equal(event(member)[0]?.event_type, "thread-read.initialized");
  passed.push("Initial cursor, user messages and excluded events");

  assert.deepEqual(
    store.markRead(member, snapshot, "routine", { excludeRoutineEvents: true }),
    state("note", second, 2),
  );
  assert.equal(saved(member), "routine");
  assert.deepEqual(store.markRead(member, snapshot, second), state(second, third, 1));
  const marked = event(member);
  assert.equal(marked.length, 1);
  assert.equal(marked[0]?.event_type, "thread-read.marked");
  assert.deepEqual(JSON.parse(String(marked[0]?.payload_json)), {
    threadId,
    memberId: member,
    throughMessageId: second,
  });
  assert.deepEqual(store.markRead(member, snapshot, first), state(second, third, 1));
  assert.deepEqual(store.markRead(member, snapshot, null), state(second, third, 1));
  assert.throws(() => store.markRead(member, snapshot, "absent"), {
    message: sourceText("error.backend.readBoundaryUnavailable"),
  });
  assert.deepEqual(event(member), marked);
  passed.push("Supported marker, forward-only read and missing boundary");

  store.adoptMemberState(member, "copy");
  assert.equal(saved("copy"), second);
  assert.deepEqual(store.markUnread(member, snapshot), unread);
  assert.equal(saved(member), null);
  assert.deepEqual(store.readState(member, snapshot), unread);
  store.adoptMemberState(member, "copy");
  assert.equal(saved("copy"), second);
  assert.deepEqual(store.markReadForThread("copy", threadId, first), state(second, third, 1));
  assert.deepEqual(store.markUnreadForThread("copy", threadId, second), state("routine", second, 2));
  assert.deepEqual(store.markUnreadForThread("copy", threadId), unread);
  passed.push("Explicit null cursor, member adoption and reverse action");

  baseline.run(threadId, "deleted", time);
  assert.deepEqual(store.readState("stale", snapshot), state(third, null, 0));
  assert.deepEqual(store.readStateForThread("db-stale", threadId), state(third, null, 0));
  assert.deepEqual(store.readState("stale", { ...snapshot, messages: messages.slice(0, -1) }), state(second, null, 0));
  assert.equal(saved("stale"), second);
  assert.deepEqual(store.readState("stale", { ...snapshot, messages: [] }), state(null, null, 0));
  assert.equal(saved("stale"), null);
  assert.deepEqual(store.readState("stale", snapshot), unread);
  passed.push("Deleted baseline and stored cursor repair");

  assert.deepEqual(store.readStateForThread(member, threadId), unread);
  const fourth = message("answer-4", 6);
  assert.throws(
    () =>
      withTransaction(db, () => {
        add(fourth, 6);
        assert.deepEqual(store.readStateForThread(member, threadId), state(null, first, 4));
        throw new Error("Rollback synthetic message");
      }),
    /Rollback synthetic message/,
  );
  assert.deepEqual(store.readStateForThread(member, threadId), unread);
  add(fourth, 6);
  assert.deepEqual(store.readStateForThread(member, threadId), state(null, first, 4));
  assert.deepEqual(store.markReadForThread(member, threadId, third), state(third, fourth.id, 1));
  assert.deepEqual(store.readStateForThread(member, threadId), state(third, fourth.id, 1));
  assert.deepEqual(store.markReadForThread("copy", threadId, fourth.id), state(fourth.id, null, 0));
  passed.push("Transactional reads, rollback, cache refresh and empty count");
} finally {
  database.close();
}
const reopened = new OpenBotDatabase(root);
try {
  await Effect.runPromise(reopened.initialize());
  const store = new ConversationReadStore(reopened);
  assert.deepEqual(store.readStateForThread(member, threadId), state(third, "answer-4", 1));
  assert.deepEqual(store.readStateForThread("copy", threadId), state("answer-4", null, 0));
  assert.deepEqual(store.readStateForThread("stale", threadId), state(null, first, 4));
  passed.push("Independent read positions after reopen");
  const report = { ok: true, passed };
  await writeFile(join(output, "report.json"), JSON.stringify(report, null, 2));
  process.stdout.write(`${JSON.stringify(report)}\n`);
} finally {
  reopened.close();
}
