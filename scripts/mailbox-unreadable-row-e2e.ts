import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { isNumber, isString } from "@openbot/contracts/runtime-values";
import { databaseRow, requiredNumberColumn, requiredStringColumn } from "../src/backend/database/database-rows";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mailbox-unreadable-row-e2e");
const AGENT_ID = "agent-unreadable-row";
const RETRY_KEY = "retry-key-unreadable-row";
const LARGE_COPIES = 100;
const root = await mkdtemp(join(tmpdir(), "openbot-mailbox-unreadable-row-"));
const userData = join(root, "user-data");
const sharedRoot = join(root, "shared");

interface Report {
  passed: boolean;
  badMessageId: string | null;
  checks: Array<{ name: string; passed: boolean; detail?: unknown }>;
  error: string | null;
}

const report: Report = { passed: false, badMessageId: null, checks: [], error: null };
const check = (name: string, passed: boolean, detail?: unknown) => {
  report.checks.push({ name, passed, ...(detail === undefined ? {} : { detail }) });
  if (!passed) throw new Error(`Check failed: ${name}`);
};

async function openMailbox(): Promise<{ database: OpenBotDatabase; mailbox: MailboxStore }> {
  const database = new OpenBotDatabase(userData);
  const mailbox = new MailboxStore(userData, sharedRoot, database);
  await runCauseEffect(mailbox.initialize());
  return { database, mailbox };
}

async function enqueue(mailbox: MailboxStore, text: string, idempotencyKey?: string): Promise<string> {
  const receipt = await runCauseEffect(
    mailbox.enqueue({
      sender: { kind: "user" },
      recipientAgentIds: [AGENT_ID],
      text,
      ...(idempotencyKey ? { idempotencyKey } : {}),
    }),
  );
  return receipt.messageId;
}

function storedMessageJson(database: OpenBotDatabase, messageId: string): string | null {
  const row = databaseRow(
    database.connection
      .prepare("SELECT message_json FROM projection_mailbox_messages WHERE message_id = ?")
      .get(messageId),
  );
  return row ? requiredStringColumn(row, "message_json") : null;
}

function storedDeliveryCount(database: OpenBotDatabase, messageId: string): number {
  const row = databaseRow(
    database.connection
      .prepare("SELECT COUNT(*) AS count FROM projection_deliveries WHERE message_id = ?")
      .get(messageId),
  );
  return row ? requiredNumberColumn(row, "count") : 0;
}

function copyMessage(database: OpenBotDatabase, messageId: string, count: number): void {
  for (const table of ["projection_mailbox_messages", "projection_deliveries"]) {
    const row = databaseRow(
      database.connection.prepare(`SELECT * FROM ${table} WHERE message_id = ?`).get(messageId),
    );
    if (!row) throw new Error(`No row in ${table}.`);
    const names = Object.keys(row);
    const insert = database.connection.prepare(
      `INSERT INTO ${table} (${names.join(", ")}) VALUES (${names.map(() => "?").join(", ")})`,
    );
    const ids = [messageId, ...(isString(row.delivery_id) ? [row.delivery_id] : [])];
    for (let copy = 0; copy < count; copy += 1)
      insert.run(
        ...names.map((name) => {
          const value = row[name];
          if (isString(value)) return ids.reduce((text, id) => text.replaceAll(id, `${id}-${copy}`), value);
          return isNumber(value) ? value : null;
        }),
      );
  }
}

function queuedTexts(mailbox: MailboxStore): string[] {
  return mailbox
    .listQueue(AGENT_ID)
    .deliveries.map((delivery) => delivery.text)
    .sort();
}

try {
  mkdirSync(OUT, { recursive: true });
  const first = await openMailbox();
  const badMessageId = await enqueue(first.mailbox, "Unreadable message", RETRY_KEY);
  await enqueue(first.mailbox, "Readable message");
  report.badMessageId = badMessageId;
  const badJson = JSON.stringify({
    ...JSON.parse(storedMessageJson(first.database, badMessageId) ?? "{}"),
    expectsReply: true,
  });
  first.database.connection
    .prepare("UPDATE projection_mailbox_messages SET message_json = ? WHERE message_id = ?")
    .run(badJson, badMessageId);
  first.database.close();

  const second = await openMailbox();
  check("the mailbox opens with one unreadable message row", true);
  check("the readable message stays queued", queuedTexts(second.mailbox).join("|") === "Readable message", {
    queued: queuedTexts(second.mailbox),
  });
  check("the unreadable message row stays on disk", storedMessageJson(second.database, badMessageId) === badJson);
  check(
    "the delivery of the unreadable message stays on disk",
    storedDeliveryCount(second.database, badMessageId) === 1,
  );

  const retriedMessageId = await enqueue(second.mailbox, "New message", RETRY_KEY);
  check("a retry with the key of the unreadable message makes a new message", retriedMessageId !== badMessageId);
  check("a new message is queued", queuedTexts(second.mailbox).join("|") === "New message|Readable message", {
    queued: queuedTexts(second.mailbox),
  });
  check("the unreadable row stays on disk after a write", storedMessageJson(second.database, badMessageId) === badJson);
  second.database.close();

  const third = await openMailbox();
  check("the mailbox opens again", queuedTexts(third.mailbox).join("|") === "New message|Readable message", {
    queued: queuedTexts(third.mailbox),
  });
  check(
    "the unreadable row stays on disk after a restart",
    storedMessageJson(third.database, badMessageId) === badJson,
  );
  third.database.close();

  const writer = await openMailbox();
  const longText = `José 😀 half \ud83d and C:\\ud83d ${"ñ".repeat(90_000)}`;
  const longMessageId = await enqueue(writer.mailbox, longText);
  copyMessage(writer.database, longMessageId, LARGE_COPIES);
  writer.database.connection
    .prepare("UPDATE projection_mailbox_messages SET message_json = replace(message_json, 'New message', ?)")
    .run(String.raw`New \ud83d message`);
  writer.database.close();
  const large = await openMailbox();
  const longTexts = queuedTexts(large.mailbox).filter((text) => text === Buffer.from(longText).toString());
  check("a mailbox above 16 MiB opens after a restart", longTexts.length === LARGE_COPIES + 1, {
    messages: longTexts.length,
  });
  check(
    "a stored message with half an emoji stays readable",
    queuedTexts(large.mailbox).includes("New \ufffd message"),
  );
  large.database.close();
  report.passed = true;
} catch (error) {
  report.error = error instanceof Error ? error.message : String(error);
} finally {
  writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  await rm(root, { recursive: true, force: true });
}

process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
if (!report.passed) process.exitCode = 1;
