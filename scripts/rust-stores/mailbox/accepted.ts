import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { AcceptedChanges } from "../recorder";
import { deliveryRow, legacyState, messageRow, writeLegacy } from "./legacy";
import { type Part, Session } from "./session";

type Context = Parameters<Part>[0];

const steps = (session: string, ...names: readonly string[]) => names.map((name) => `${session} ${name}`);

const quiet = (context: Context): Context => ({
  ...context,
  step: async <Value>(_name: string, run: () => Value): Promise<Awaited<Value>> => await run(),
});

const storedText = (s: Session, alias: string) => s.mailbox.getDelivery(s.delivery(alias))?.delivery.text;
const fileNames = (s: Session, alias: string) =>
  s.mailbox.getDelivery(s.delivery(alias))?.managedAttachments.map(({ name }) => name);

async function savedDuringRestore(context: Context): Promise<void> {
  for (const editId of [undefined, "edit-1"]) {
    const s = new Session(quiet(context), `accepted save ${editId}`);
    await s.open("none");
    await s.send("saved", {}, "none");
    const id = s.delivery("saved");
    const draft = await s.draft("new.txt");
    if (editId) s.mailbox.beginQueueEdit("alpha", id, editId);
    const saved = s.run(s.mailbox.updateQueuedMessage("alpha", id, "New", [], [draft], editId));
    s.mailbox.restorePersistedState();
    await saved;
    const check = () => {
      assert.equal(storedText(s, "saved"), "New");
      assert.deepEqual(fileNames(s, "saved"), ["new.txt"]);
      assert.equal(s.mailbox.draftName(draft), null);
      if (editId) assert.equal(s.mailbox.finishedQueueEditAction("alpha", id, editId), "save");
    };
    check();
    await s.reopen("reopen", undefined, "none");
    check();
    s.close();
  }
}

async function sentDuringRestore(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted send");
  await s.open("none");
  const draft = await s.draft("new.txt");
  const sent = s.send("late", { draftIds: [draft] }, "none");
  s.mailbox.restorePersistedState();
  await sent;
  assert.equal(s.mailbox.draftName(draft), null);
  await s.reopen("reopen", undefined, "none");
  assert.deepEqual(fileNames(s, "late"), ["new.txt"]);
  s.close();
}

async function revertedAfterRestore(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted revert");
  await s.open("none");
  const draft = await s.draft("new.txt");
  const messageId = randomUUID();
  const { revert } = await s.run(
    s.mailbox.commitChannelAttachments({ channelId: "channel-1", messageId, text: "Copy", draftIds: [draft] }),
  );
  s.mailbox.restorePersistedState();
  await s.run(revert);
  assert.deepEqual(s.mailbox.listStoredFiles(), []);
  assert.equal(s.mailbox.draftName(draft), "new.txt");
  await s.reopen("reopen", undefined, "none");
  assert.deepEqual(s.mailbox.listStoredFiles(), []);
  s.close();
}

async function savedAfterRemoval(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted removal");
  await s.open("none");
  await s.send("saved", {}, "none");
  const draft = await s.draft("new.txt");
  const saved = s.run(s.mailbox.updateQueuedMessage("alpha", s.delivery("saved"), "New", [], [draft]));
  const refused = assert.rejects(saved, { message: "Queued message was not found." });
  await Promise.all([refused, s.run(s.mailbox.deleteAgentData("alpha"))]);
  assert.equal(s.mailbox.draftName(draft), "new.txt");
  assert.notEqual(await s.run(s.mailbox.resolveAttachment(draft)), null);
  const transfers = join(s.shared, "Transfers");
  assert.deepEqual(existsSync(transfers) ? readdirSync(transfers).filter((name) => name.includes("-edit-")) : [], []);
  s.close();
}

async function twins(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted twins", true);
  writeLegacy(
    s,
    legacyState({
      messages: ["first", "second"].map((text) => messageRow("m1", { text })),
      deliveries: [1, 2].map((queueOrder) => deliveryRow("d1", "m1", { queueOrder })),
    }),
  );
  await s.open("none");
  const queue = s.mailbox.listQueue("alpha");
  assert.deepEqual(
    queue.deliveries.map(({ id, text }) => [id, text]),
    [["d1", "second"]],
  );
  await s.reopen("reopen", undefined, "none");
  assert.deepEqual(s.mailbox.listQueue("alpha"), queue);
  s.close();
}

async function objectNames(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted keys");
  await s.open("none");
  const keys = ["constructor", "toString", "__proto__", "hasOwnProperty", "valueOf"];
  for (const key of keys) {
    assert.equal(s.mailbox.receiptForKey(key), null);
    const messageId = await s.send(key, { idempotencyKey: key }, "none");
    assert.equal(await s.send(`${key} again`, { idempotencyKey: key }, "none"), messageId);
  }
  await s.reopen("reopen", undefined, "none");
  for (const key of keys) assert.equal(s.mailbox.receiptForKey(key)?.messageId, s.message(key));
  s.close();
}

async function closedDatabase(context: Context): Promise<void> {
  const s = new Session(quiet(context), "accepted closed");
  await s.open("none");
  await s.send("before", {}, "none");
  const before = [s.mailbox.listQueue("alpha"), s.mailbox.savedStateGeneration()];
  s.close();
  await assert.rejects(s.run(s.mailbox.enqueue(s.input("after"))), { message: "OpenBot database is not initialized." });
  assert.deepEqual([s.mailbox.listQueue("alpha"), s.mailbox.savedStateGeneration()], before);
}

export const accepted: AcceptedChanges<Context> = {
  "A save or a send keeps its change when the row is replaced during the file copy": {
    steps: [
      ...steps("save during restore undefined", "save reads", "save rows", "save again reads", "save again rows"),
      ...steps("save during restore edit-1", "save reads", "save rows", "save again"),
      ...steps("save during restore edit-1", "save again reads", "save again rows", "reopen reads"),
      ...steps("send during restore", "send rows", "reopen rows"),
    ],
    check: async (context) => {
      await savedDuringRestore(context);
      await sentDuringRestore(context);
      await revertedAfterRestore(context);
    },
  },
  "A save fails and keeps its drafts when its message is gone": {
    steps: steps("save during delete agent undefined", "save", "save rows", "save files", "reopen rows"),
    check: savedAfterRemoval,
  },
  "Two rows with one id in mailbox.json show the last row from the first run": {
    steps: steps("twins", "open reads", "open rows", "react rows", "reopen reads"),
    check: twins,
  },
  "A name of Object.prototype works as an idempotency key": {
    steps: steps(
      "odd-keys",
      ...["constructor", "__proto__", "toString"].map((key) => `send key ${key}`),
      "odd keys reads",
      "forget rows",
    ),
    check: objectNames,
  },
  "A write that finds the database closed changes nothing in memory": {
    steps: ["closed closed again reads"],
    check: closedDatabase,
  },
};
