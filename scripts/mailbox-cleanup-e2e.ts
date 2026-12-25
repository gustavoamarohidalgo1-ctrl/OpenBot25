import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { QueuedMessageReceipt } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { savedMailboxRows } from "./mailbox-rows";

const output = resolve(import.meta.dirname, "../.openbot-build/mailbox-cleanup-e2e");
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const profile = join(root, "profile");
const shared = join(root, "shared");
const db = new OpenBotDatabase(profile);
const mailbox = new MailboxStore(profile, shared, db);
const alpha = "alpha";
const beta = "beta";
const channel = "room-🌊";
const task = "task-ñ";
const user = { kind: "user" } as const;
const passed: string[] = [];

async function draft(name: string) {
  const [file] = await runCauseEffect(
    mailbox.prepareImportedAttachments([], [{ name, mimeType: "text/plain", bytes: Buffer.from(name) }]),
  );
  assert.ok(file);
  return file.id;
}

function send(
  text: string,
  recipientAgentIds: string[],
  options: Partial<Parameters<MailboxStore["enqueue"]>[0]> = {},
) {
  return runCauseEffect(mailbox.enqueue({ sender: user, text, recipientAgentIds, idempotencyKey: text, ...options }));
}

function delivery(receipt: QueuedMessageReceipt, agentId = alpha) {
  const row = receipt.deliveries.find((candidate) => candidate.recipientAgentId === agentId);
  assert.ok(row);
  return row.id;
}

async function finish(receipt: QueuedMessageReceipt) {
  for (const { id } of receipt.deliveries) {
    await runCauseEffect(mailbox.markStarting(id));
    await runCauseEffect(mailbox.markTerminal(id, "completed"));
  }
}

function exists(id: string) {
  return Boolean(
    db.connection.prepare("SELECT message_id FROM projection_mailbox_messages WHERE message_id=?").get(id),
  );
}

function attachmentPath(id: string) {
  const row = mailbox.listStoredFiles().find((file) => file.attachment.id === id);
  assert.ok(row);
  return row.path;
}

async function personalMessages() {
  const first = await send("shared-user", [alpha, beta], { draftIds: [await draft("shared.txt")] });
  const a = delivery(first);
  const b = delivery(first, beta);
  assert.equal(await runCauseEffect(mailbox.deleteShownMessages(alpha, [a, b])), "busy");
  assert.ok(mailbox.getDelivery(a));
  await finish(first);
  const attachment = mailbox.listStoredFiles().find((file) => file.messageId === first.messageId);
  assert.ok(attachment);
  const other = await send("same-path", [alpha]);
  await finish(other);
  db.connection
    .prepare(`UPDATE projection_mailbox_messages SET message_json =
    json_set(message_json, '$.attachments', json((SELECT json_set(json_extract(message_json, '$.attachments'), '$[0].id', ?)
      FROM projection_mailbox_messages WHERE message_id = ?)))
    WHERE message_id = ?`)
    .run(randomUUID(), first.messageId, other.messageId);
  mailbox.restorePersistedState();
  assert.equal(
    db.connection
      .prepare(
        "SELECT json_extract(message_json,'$.attachments[0].path') AS path FROM projection_mailbox_messages WHERE message_id=?",
      )
      .get(other.messageId)?.path,
    attachment.path,
  );
  await runCauseEffect(mailbox.setReaction(alpha, a, user, "👍"));
  await runCauseEffect(mailbox.setReaction(beta, a, user, "🎉"));
  await runCauseEffect(mailbox.setReaction(beta, first.messageId, user, "❤️"));
  assert.equal(await runCauseEffect(mailbox.deleteShownMessages(alpha, [a, a, b])), "deleted");
  assert.equal(mailbox.getDelivery(a), null);
  assert.ok(mailbox.getDelivery(b));
  assert.equal(mailbox.reactionFor(alpha, a), null);
  assert.equal(mailbox.reactionFor(beta, a), "🎉");
  assert.equal(mailbox.reactionFor(beta, first.messageId), "❤️");
  assert.equal(mailbox.receiptForKey("shared-user")?.messageId, first.messageId);
  assert.ok(exists(first.messageId));
  await runCauseEffect(mailbox.deleteShownMessage(beta, b));
  assert.equal(mailbox.reactionFor(beta, first.messageId), null);
  assert.equal(mailbox.receiptForKey("shared-user"), null);
  assert.ok(!exists(first.messageId));
  assert.equal(await readFile(attachment.path, "utf8"), "shared.txt");
  passed.push("Busy recipient, last delivery, scoped reactions, shared path and idempotency");

  const before = savedMailboxRows(db);
  db.connection.exec(`CREATE TRIGGER reject_cleanup BEFORE DELETE ON projection_mailbox_messages
    BEGIN SELECT RAISE(ABORT, 'reject cleanup'); END;`);
  await assert.rejects(runCauseEffect(mailbox.deleteShownMessage(alpha, delivery(other))), /reject cleanup/);
  assert.deepEqual(savedMailboxRows(db), before);
  assert.ok(mailbox.getDelivery(delivery(other)));
  assert.equal(mailbox.receiptForKey("same-path")?.messageId, other.messageId);
  assert.ok(existsSync(attachment.path));
  assert.deepEqual(db.pendingFileDeletions(), []);
  db.connection.exec("DROP TRIGGER reject_cleanup");
  assert.equal(await runCauseEffect(mailbox.deleteShownMessage(alpha, delivery(other))), "deleted");
  assert.equal(mailbox.receiptForKey("same-path"), null);
  assert.ok(!existsSync(attachment.path));
  assert.deepEqual(db.pendingFileDeletions(), []);
  passed.push("Delete rollback and retry, including attachment outbox");
}

async function taskMessages() {
  const input = await send("private-task", [alpha], { taskId: task });
  await assert.rejects(runCauseEffect(mailbox.deleteTaskMessages(alpha, task)), {
    message: sourceText("error.backend.threadStillRunning"),
  });
  await finish(input);
  const reply = await send("teammate-answer", [alpha], { taskId: task, sender: { kind: "agent", agentId: beta } });
  await finish(reply);
  await runCauseEffect(mailbox.setReaction(alpha, input.messageId, user, "👍"));
  await runCauseEffect(mailbox.deleteTaskMessages(alpha, task));
  assert.equal(mailbox.getDelivery(delivery(input)), null);
  assert.equal(mailbox.receiptForKey("private-task"), null);
  assert.equal(mailbox.reactionFor(alpha, input.messageId), null);
  assert.equal(mailbox.receiptForKey("teammate-answer")?.messageId, reply.messageId);
  assert.ok(mailbox.getDelivery(delivery(reply)));
  await runCauseEffect(mailbox.deleteShownMessage(alpha, delivery(reply)));
  assert.ok(exists(reply.messageId));
  const foreign = await send("foreign-task", [beta], { taskId: "other" });
  await finish(foreign);
  await assert.rejects(runCauseEffect(mailbox.deleteTaskMessages(alpha, "other")), {
    message: sourceText("error.backend.threadStillRunning"),
  });
  assert.ok(exists(foreign.messageId));
  passed.push("Task owner guard, active task refusal, teammate survival");
}

async function channelCopy() {
  const messageId = randomUUID();
  const committed = await runCauseEffect(
    mailbox.commitChannelAttachments({
      channelId: channel,
      messageId,
      text: "file",
      draftIds: [await draft("copy.txt")],
    }),
  );
  await runCauseEffect(committed.accept);
  const [attachment] = committed.attachments;
  assert.ok(attachment);
  return { messageId, path: attachmentPath(attachment.id) };
}

async function ownerMessages() {
  const first = await channelCopy();
  const second = await channelCopy();
  const sent = await send("delivered-channel", [alpha], { channelId: channel });
  await finish(sent);
  await runCauseEffect(mailbox.deleteChannelMessageCopies(channel, [first.messageId, sent.messageId]));
  assert.ok(!exists(first.messageId) && !existsSync(first.path));
  assert.ok(exists(second.messageId) && existsSync(second.path));
  await runCauseEffect(mailbox.deleteChannelMessageCopies(channel, "all"));
  assert.ok(!exists(second.messageId) && !existsSync(second.path));
  assert.ok(exists(sent.messageId));
  passed.push("Channel copies selected by ID and all copies, with delivered messages retained");

  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    "base64",
  );
  const generated = (ownerThreadId: string) =>
    runCauseEffect(
      mailbox.storeGeneratedAttachment({
        bytes: png,
        name: "made.png",
        mimeType: "image/png",
        ownerAgentId: alpha,
        ownerThreadId,
      }),
    );
  const privateFile = await generated("private");
  const sharedFile = await generated("channel-thread");
  const privatePath = attachmentPath(privateFile.id);
  const channelPath = attachmentPath(sharedFile.id);
  const retained = await send("retained", [alpha, beta]);
  await finish(retained);
  await runCauseEffect(mailbox.setReaction(alpha, retained.messageId, user, "👍"));
  await runCauseEffect(mailbox.setReaction(beta, retained.messageId, user, "🎉"));
  await runCauseEffect(mailbox.deleteAgentData(alpha, ["channel-thread"]));
  assert.equal(mailbox.getDelivery(delivery(retained)), null);
  assert.ok(mailbox.getDelivery(delivery(retained, beta)));
  assert.equal(mailbox.reactionFor(alpha, retained.messageId), null);
  assert.equal(mailbox.reactionFor(beta, retained.messageId), "🎉");
  assert.ok(exists(sent.messageId));
  assert.ok(!existsSync(privatePath) && existsSync(channelPath));
  await runCauseEffect(mailbox.deleteChannelData(channel, ["channel-thread"]));
  assert.ok(!exists(sent.messageId) && !existsSync(channelPath));
  assert.equal(mailbox.receiptForKey("delivered-channel"), null);
  assert.ok(exists(retained.messageId));
  assert.deepEqual(db.pendingFileDeletions(), []);
  passed.push("Agent and channel ownership, generated files, remaining recipient and reactions");
}

try {
  await runCauseEffect(mailbox.initialize());
  await personalMessages();
  await taskMessages();
  await ownerMessages();
  assert.deepEqual(db.connection.prepare("PRAGMA foreign_key_check").all(), []);
  assert.equal(db.connection.prepare("PRAGMA integrity_check").get()?.integrity_check, "ok");
} finally {
  db.close();
}

const reopened = new OpenBotDatabase(profile);
try {
  const saved = new MailboxStore(profile, shared, reopened);
  await runCauseEffect(saved.initialize());
  assert.equal(saved.receiptForKey("same-path"), null);
  assert.equal(saved.receiptForKey("teammate-answer"), null);
  assert.equal(saved.receiptForKey("delivered-channel"), null);
  assert.equal(saved.receiptForKey("retained")?.deliveries.length, 1);
  assert.equal(saved.receiptForKey("retained")?.deliveries[0]?.recipientAgentId, beta);
  assert.ok(saved.receiptForKey("foreign-task"));
  passed.push("Projection after restart and SQLite integrity");
  const report = { ok: true, passed };
  await writeFile(join(output, "report.json"), JSON.stringify(report, null, 2));
  process.stdout.write(`${JSON.stringify(report)}\n`);
} finally {
  reopened.close();
}
