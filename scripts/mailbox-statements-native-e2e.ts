import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { operations } from "../src/backend/mailbox-store-native";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { bridgeValue } from "../src/backend/rust-backend";

const NAMES = [
  "attachmentDelete",
  "attachmentUpsert",
  "deliveryDelete",
  "deliveryUpsert",
  "idempotencyDelete",
  "idempotencyUpsert",
  "messageDelete",
  "messageJson",
  "messageUpsert",
  "olderEventsDelete",
  "outboxInsert",
  "queueStateDelete",
  "queueUpsert",
  "reactionDelete",
  "reactionUpsert",
];
const MESSAGE_UPSERT =
  "INSERT INTO projection_mailbox_messages (message_id, sender_kind, sender_agent_id, text, reply_to_message_id, created_at, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(message_id) DO UPDATE SET sender_kind = excluded.sender_kind, sender_agent_id = excluded.sender_agent_id, text = excluded.text, reply_to_message_id = excluded.reply_to_message_id, created_at = excluded.created_at, message_json = excluded.message_json, last_event_sequence = excluded.last_event_sequence WHERE projection_mailbox_messages.message_json IS NOT excluded.message_json";

const checked = (raw: string | null) => bridgeValue({ op: "databaseLogic.mailboxStatements", raw });
const statements = checked(operations.prepareMailboxStatementsNative() ?? null);
assert.ok(isDynamicRecord(statements), "The mailbox gave no statements.");
const known: DynamicRecord = statements;

function sql(name: string): string {
  const text = known[name];
  assert.ok(isString(text), `The mailbox has no statement ${name}.`);
  return text;
}

function refused(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

const withoutDelete = () =>
  JSON.stringify(Object.fromEntries(Object.entries(known).filter(([name]) => name !== "messageDelete")));

async function messageRows() {
  const userData = mkdtempSync(join(tmpdir(), "openbot-mailbox-statements-"));
  const database = new OpenBotDatabase(userData);
  try {
    await runCauseEffect(database.initialize());
    const { connection } = database;
    const upsert = connection.prepare(sql("messageUpsert"));
    const write = (text: string, sequence: number) =>
      Number(upsert.run("m1", "user", null, text, null, "2026-01-01", JSON.stringify({ text }), sequence).changes);
    const added = write("one", 1);
    const same = write("one", 2);
    const changed = write("two", 3);
    const stored = { ...connection.prepare(sql("messageJson")).get("m1") };
    const deleted = Number(connection.prepare(sql("messageDelete")).run("m1").changes);
    const left = connection.prepare(sql("messageJson")).get("m1") ?? null;
    return { added, same, changed, stored, deleted, left };
  } finally {
    database.close();
    rmSync(userData, { recursive: true, force: true });
  }
}

const cases = [
  { name: "statement-names", run: () => Object.keys(known).toSorted(), expected: NAMES },
  {
    name: "statement-delete",
    run: () => sql("messageDelete"),
    expected: "DELETE FROM projection_mailbox_messages WHERE message_id = ?",
  },
  {
    name: "statement-upsert",
    run: () => sql("messageUpsert").trim().replace(/\s+/gu, " "),
    expected: MESSAGE_UPSERT,
  },
  { name: "statement-unknown", run: () => known.nope, expected: undefined },
  { name: "statement-missing", run: () => refused(() => checked(withoutDelete())), expected: true },
  { name: "statements-absent", run: () => refused(() => checked(null)), expected: true },
  {
    name: "statements-on-database",
    run: messageRows,
    expected: { added: 1, same: 0, changed: 1, stored: { message_json: '{"text":"two"}' }, deleted: 1, left: null },
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = await run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "mailbox-statements-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} mailbox-statements-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
