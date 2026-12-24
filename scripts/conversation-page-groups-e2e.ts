import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  type ConversationMessage,
  type ConversationPage,
  type ConversationPageAnchor,
  ROUTINE_QUIET_ANSWER_ITEM_TYPE,
} from "@openbot/contracts/ipc";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { refreshThreadOrder } from "../src/backend/database/thread-message-order";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = resolve(import.meta.dirname, "../.openbot-build/conversation-page-groups-e2e");
const agentId = "page-agent";
const time = (second: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString();
const id = (index: number) => `m${index}`;
const cases: { name: string; count: number; older: number }[] = [];

function seed(database: OpenBotDatabase, threadId: string, groups: readonly number[], marker?: number) {
  const db = database.connection;
  withTransaction(db, () => {
    db.prepare(
      "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, 'Pages', ?, ?, 9)",
    ).run(threadId, agentId, time(0), time(0));
    const insert = db.prepare(
      "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, 'assistant', 'completed', ?, ?, ?, ?, 9)",
    );
    let index = 0;
    for (const [group, count] of groups.entries()) {
      const turnId = `${threadId}-café-🌎-${group}`;
      for (let member = 0; member < count; member++) {
        index++;
        const message: ConversationMessage = {
          id: id(index),
          turnId,
          author: "assistant",
          text: `Message ${index}`,
          status: "completed",
          createdAt: time(index),
          ...(index === marker ? { itemType: ROUTINE_QUIET_ANSWER_ITEM_TYPE } : {}),
          ...(index === 8 ? { replyToMessageId: id(2) } : {}),
        };
        insert.run(
          threadId,
          message.id,
          turnId,
          message.itemType ?? null,
          message.createdAt,
          index - 1,
          JSON.stringify(message),
        );
      }
    }
    refreshThreadOrder(db, threadId);
  });
}

function expectPage(name: string, page: ConversationPage, first: number, last: number, older: number) {
  const expected = Array.from({ length: last - first + 1 }, (_, offset) => id(first + offset));
  assert.deepEqual(
    page.messages.map((message) => message.id),
    expected,
    name,
  );
  assert.equal(page.pageInfo.hasOlder, older > 0, name);
  assert.equal(page.pageInfo.olderCount, older || undefined, name);
  assert.equal(page.pageInfo.olderCursor !== null, older > 0, name);
  cases.push({ name, count: expected.length, older });
}

function before(page: ConversationPage): ConversationPageAnchor {
  const cursor = page.pageInfo.olderCursor;
  assert.ok(cursor);
  return { type: "before", cursor };
}

function run(database: OpenBotDatabase) {
  seed(database, "grouped", [2, 3, 1, 2]);
  seed(database, "large", [130]);
  seed(database, "tail", [130, 1]);
  seed(database, "filtered", [1, 1, 1, 1], 3);
  const latest: ConversationPageAnchor = { type: "latest" };
  const around = (index: number): ConversationPageAnchor => ({ type: "around", messageId: id(index) });
  const page = (anchor: ConversationPageAnchor, limit: number, threadId = "grouped") =>
    database.readConversationPage(agentId, threadId, anchor, limit);
  const end = page(latest, 1);
  expectPage("latest full turn", end, 7, 8, 6);
  assert.equal(end.references.m2?.text, "Message 2");
  assert.equal(end.pageInfo.oldestAt, time(1));
  assert.equal(end.revision, 9);
  const prior = page(before(end), 2);
  expectPage("before full turns", prior, 3, 6, 2);
  expectPage("first turn", page(before(prior), 1), 1, 2, 0);
  const cursor = Buffer.from(JSON.stringify({ version: 1, createdAt: time(7), ordinal: 6, messageId: id(7) })).toString(
    "base64url",
  );
  assert.deepEqual(page({ type: "before", cursor }, 2), prior);
  expectPage("middle odd", page(around(4), 3), 3, 5, 2);
  expectPage("middle even", page(around(4), 4), 1, 5, 0);
  expectPage("first anchor", page(around(1), 1), 1, 2, 0);
  expectPage("last anchor", page(around(8), 3), 7, 8, 6);
  expectPage("missing anchor", page(around(99), 5), 1, 0, 0);
  expectPage("missing thread", page(latest, 2, "missing"), 1, 0, 0);
  const large = page(latest, 1, "large");
  expectPage("oversized first group", large, 31, 130, 30);
  expectPage("oversized remainder", page(before(large), 1, "large"), 1, 30, 0);
  expectPage("oversized newer side", page(around(20), 4, "large"), 20, 119, 19);
  expectPage("oversized older side", page(around(95), 4, "large"), 31, 130, 30);
  expectPage("oversized following group", page(latest, 2, "tail"), 131, 131, 130);
  const filtered = (anchor: ConversationPageAnchor) =>
    database.readConversationPage(agentId, "filtered", anchor, 1, { excludeRoutineQuietAnswers: true });
  const filteredEnd = filtered(latest);
  expectPage("filtered count", filteredEnd, 4, 4, 2);
  expectPage("filtered before", filtered(before(filteredEnd)), 2, 2, 1);
  expectPage("filtered anchor", filtered(around(3)), 1, 0, 0);
  assert.throws(() => page({ type: "before", cursor: "invalid" }, 2), /Native operation is unavailable/);
  assert.throws(() => page(latest, 0), /Native operation is unavailable/);
}

await mkdir(out, { recursive: true });
const root = await mkdtemp(join(out, "fixture-"));
const database = new OpenBotDatabase(root);
try {
  await runCauseEffect(database.initialize());
  run(database);
  await writeFile(join(out, "report.json"), `${JSON.stringify({ passed: true, cases }, null, 2)}\n`);
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}
