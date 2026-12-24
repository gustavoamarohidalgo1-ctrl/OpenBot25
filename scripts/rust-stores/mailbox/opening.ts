import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { later } from "./clock";
import { AT, deliveryRow, fileRow, legacyState, messageRow, writeLegacy } from "./legacy";
import { agent, type Part, Session, USER } from "./session";

const MINUTE = 60_000;

export const opening: Part = async (context) => {
  await fixedOrder(context);
  await normalized(context);
  await editClock(context);
  await draftClock(context);
  await failedOpenings(context);
  await closedDatabase(context);
  await oddKeys(context);
  await twins(context);
  await orphans(context);
  await unreadableMessage(context);
};

const mailboxEvents = (s: Session) =>
  s.database.connection
    .prepare("SELECT sequence, event_type FROM orchestration_events WHERE aggregate_type = 'mailbox' ORDER BY sequence")
    .all();
const storedDeliveries = (s: Session) =>
  s.database.connection.prepare("SELECT delivery_json FROM projection_deliveries ORDER BY rowid").all();

async function fixedOrder(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "fixed-order", true);
  const ids = ["m9", "m10", "ma", "Mb", "m2", "é"];
  writeLegacy(
    s,
    legacyState({
      messages: ids.map((id) => messageRow(id, id === "m2" ? { attachments: [fileRow("z1"), fileRow("a1")] } : {})),
      deliveries: ["d5", "d4", "d50", "D1", "d2", "d3"].map((id, index) =>
        deliveryRow(id, ids[index] ?? "", {
          recipientAgentId: index % 2 === 0 ? "beta" : "alpha",
          ...(index < 3 ? { queueOrder: 3 - index } : {}),
          ...(id === "d2" ? { editId: "edit-1" } : {}),
        }),
      ),
      drafts: ["t3", "t1", "T2"].map((id) => fileRow(id, { createdAt: AT, ownerEditId: "edit-1" })),
      generatedAttachments: ["g3", "g1", "G2"].map((id) => fileRow(id, { ownerAgentId: "alpha" })),
      pausedAgentIds: ["zeta", "beta", "alpha"],
      idempotency: { "z:1": "m9", "a:1": "m10", "10": "ma", "9": "Mb" },
      reactions: [
        { agentId: "beta", messageId: "m9", emoji: "👍", updatedAt: AT },
        { agentId: "alpha", messageId: "m10", emoji: "🎉", actor: agent("beta"), updatedAt: AT },
        { agentId: "alpha", messageId: "m10", emoji: "👍", actor: USER, updatedAt: AT },
        { agentId: "alpha", messageId: "m10", emoji: "👀", actor: agent("alpha"), updatedAt: AT },
      ],
    }),
  );
  for (const id of ids) s.messages.set(id, id);
  for (const id of ["d5", "d4", "d50", "D1", "d2", "d3"]) s.deliveries.set(id, id);
  for (const key of ["z:1", "a:1", "10", "9"]) s.keys.add(key);
  const positions = (label: string) =>
    s.ask(label, () => ({
      queued: [...s.mailbox.queuedPositions()],
      alpha: s.mailbox.queuedDeliveryIds("alpha"),
      beta: s.mailbox.queuedDeliveryIds("beta"),
      files: s.mailbox.listStoredFiles().map(({ attachment }) => attachment.id),
      reactions: s.mailbox.getDelivery("d4"),
    }));
  await s.open();
  await positions("opened");
  await s.act("begin", () => s.mailbox.beginQueueEdit("alpha", "d3", "edit-2"));
  await s.effect("save", (mailbox) => mailbox.updateQueuedMessage("alpha", "d3", " Fixed é ", [], [], "edit-2"));
  await s.act("begin again", () => s.mailbox.beginQueueEdit("beta", "d2", "edit-1"));
  await s.effect("save files", (mailbox) =>
    mailbox.updateQueuedMessage("beta", "d2", "Files", ["a1", "z1"], [], "edit-1"),
  );
  await s.effect("reorder", (mailbox) => mailbox.reorderQueue("beta", ["d2", "d50", "d5"]));
  await positions("reordered");
  await s.reopen();
  await positions("reopened");
  await s.effect("remove agent", (mailbox) => mailbox.deleteAgentData("beta"), "full");
  await s.reopen("reopen after removal");
  await positions("reopened after removal");
  s.close();
}

async function normalized(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "normalized", true);
  writeLegacy(
    s,
    legacyState({
      messages: ["m1", "m2"].map((id) => messageRow(id)),
      deliveries: ["d1", "d2"].map((id, index) => deliveryRow(id, `m${index + 1}`, { queueOrder: index })),
    }),
  );
  await s.open("light");
  await s.reopen(
    "without order",
    () =>
      s.database.connection
        .prepare("UPDATE projection_deliveries SET delivery_json = json_remove(delivery_json, '$.queueOrder')")
        .run(),
    "light",
  );
  await s.ask("without order", () => ({ events: mailboxEvents(s), deliveries: storedDeliveries(s) }));
  await s.reopen("second start", () => {}, "light");
  await s.ask("second start", () => mailboxEvents(s));
  await s.reopen(
    "other field order",
    () => {
      s.database.connection
        .prepare(
          `UPDATE projection_mailbox_messages SET message_json = '{"createdAt":"${AT}","id":"m1","attachments":[],"text":"New","sender":{"kind":"user"},"replyToMessageId":null}' WHERE message_id = 'm1'`,
        )
        .run();
      s.database.connection
        .prepare(
          `UPDATE projection_deliveries SET delivery_json = '{"queueOrder":7,"createdAt":"${AT}","error":null,"turnId":null,"status":"queued","recipientAgentId":"alpha","messageId":"m1","id":"d1"}' WHERE delivery_id = 'd1'`,
        )
        .run();
    },
    "full",
  );
  await s.ask("other field order", () => ({ events: mailboxEvents(s), deliveries: storedDeliveries(s) }));
  s.reject("orchestration_events", "INSERT");
  await s.reopen(
    "failed write",
    () =>
      s.database.connection
        .prepare("UPDATE projection_deliveries SET delivery_json = json_remove(delivery_json, '$.queueOrder')")
        .run(),
    "none",
  );
  s.accept();
  await s.effect("open after the failed write", (mailbox) => mailbox.initialize(), "full");
  s.close();
}

async function editClock(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "edit-clock");
  await s.open("none");
  for (const alias of ["held", "steered", "saved", "moved"]) {
    await s.send(alias, {}, "none");
    await s.act(
      `begin ${alias}`,
      () => s.mailbox.beginQueueEdit("alpha", s.delivery(alias), `edit-${alias}`),
      alias === "moved" ? "full" : "none",
    );
  }
  await later(9 * MINUTE, () => s.look("before the limit"));
  await later(10 * MINUTE + 1_000, async () => {
    await s.look("after the limit");
    await s.act("begin again", () => s.mailbox.beginQueueEdit("alpha", s.delivery("moved"), "edit-moved"));
    await s.effect("start expired", (mailbox) => mailbox.markStarting(s.delivery("held")));
    await s.effect("steer expired", (mailbox) => mailbox.markSteering(s.delivery("steered"), "alpha-1"));
    await s.effect("save expired", (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery("saved"), "Late", [], [], "edit-saved"),
    );
    await s.act("finish expired", () => s.mailbox.finishQueueEdit("alpha", s.delivery("moved"), "edit-moved"));
  });
  await s.look("back");
  s.close();
}

async function draftClock(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "draft-clock");
  await s.open("none");
  const keep = { preserveOnRestart: true };
  await s.draft("kept.txt", "kept", "text/plain", keep);
  await s.draft("plain.txt");
  const owned = await s.draft("owned.txt", "owned", "text/plain", keep);
  await s.send("edited", {}, "none");
  await s.act("own", () => {
    s.mailbox.beginQueueEdit("alpha", s.delivery("edited"), "edit-1");
    s.mailbox.retainQueueEditAttachments("alpha", s.delivery("edited"), "edit-1", [owned]);
  });
  const names = (label: string) => s.ask(label, () => [...s.files.values()].map((id) => s.mailbox.draftName(id)));
  for (const [label, age] of [
    ["23 hours", 23 * 60 * MINUTE],
    ["25 hours", 25 * 60 * MINUTE],
  ] as const) {
    await later(age, () => s.effect(`sweep after ${label}`, (mailbox) => mailbox.sweepExpiredDrafts()));
    await names(`sweep after ${label}`);
    await s.tree(`sweep after ${label}`);
  }
  await s.draft("later.txt", "later", "text/plain", keep);
  await later(23 * 60 * MINUTE, () => s.reopen("start after 23 hours", () => {}, "light"));
  await names("start after 23 hours");
  await later(25 * 60 * MINUTE, () => s.reopen("start after 25 hours", () => {}, "light"));
  await names("start after 25 hours");
  await s.tree("start after 25 hours");
  s.close();
}

async function failedOpenings(context: Parameters<Part>[0]): Promise<void> {
  const folder = new Session(context, "folder-as-state");
  const legacy = join(folder.folder, "mailbox.json");
  mkdirSync(legacy, { recursive: true });
  await folder.open("none");
  await folder.send("too early", {}, "light");
  rmSync(legacy, { recursive: true });
  await folder.open("full");
  await folder.open("light");
  await folder.send("first");
  folder.close();

  const blocked = new Session(context, "blocked-files");
  mkdirSync(blocked.shared, { recursive: true });
  const transfers = join(blocked.shared, "Transfers");
  writeFileSync(transfers, "a file");
  await blocked.open("none");
  await blocked.ask("blocked", () => blocked.mailbox.listQueue("alpha"));
  rmSync(transfers);
  await blocked.open("light");
  await blocked.send("second");
  blocked.close();

  const drafts = new Session(context, "blocked-drafts");
  mkdirSync(drafts.folder, { recursive: true });
  const draftFolder = join(drafts.folder, "attachment-drafts");
  await drafts.open("none");
  await drafts.draft("lost.txt");
  rmSync(draftFolder, { recursive: true });
  writeFileSync(draftFolder, "a file");
  await drafts.reopen("start with blocked drafts", () => {}, "none");
  rmSync(draftFolder);
  await drafts.open("light");
  await drafts.tree("drafts again");
  drafts.close();

  const refused = new Session(context, "refused-import");
  writeLegacy(
    refused,
    legacyState({ messages: [messageRow("m1")], deliveries: [deliveryRow("d1", "m1", { queueOrder: 0 })] }),
  );
  refused.deliveries.set("d1", "d1");
  await refused.run(refused.database.initialize());
  refused.reject("projection_deliveries", "INSERT");
  await refused.open("none");
  refused.accept();
  await refused.open("full");
  refused.close();
}

async function closedDatabase(context: Parameters<Part>[0]): Promise<void> {
  const empty = new Session(context, "no-rows");
  await empty.run(empty.database.initialize());
  await empty.act("restore", () => empty.mailbox.restorePersistedState(), "light");
  await empty.open("light");
  empty.close();

  const s = new Session(context, "closed");
  await s.open("none");
  await s.send("before", { idempotencyKey: "before" });
  await s.look("open");
  s.close();
  await s.look("closed");
  await s.send("after", { idempotencyKey: "after" }, "none");
  await s.act("restore", () => s.mailbox.restorePersistedState(), "none");
  await s.effect("start", (mailbox) => mailbox.markStarting(s.delivery("before")), "none");
  await s.act("begin", () => s.mailbox.beginQueueEdit("alpha", s.delivery("before"), "edit-1"), "none");
  await s.look("closed again");
}

async function oddKeys(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "odd-keys");
  await s.open("none");
  await s.send("edited", {}, "none");
  const id = s.delivery("edited");
  const outcomes = () =>
    s.database.connection
      .prepare(
        "SELECT delivery_json ->> '$.finishedEditOutcomes' AS outcomes FROM projection_deliveries WHERE delivery_id = ?",
      )
      .all(id);
  for (const editId of ["zz", "10", "9", "é", "-1", "01", "4294967295", "4294967294"]) {
    await s.act(`begin ${editId}`, () => s.mailbox.beginQueueEdit("alpha", id, editId), "none");
    if (editId === "é") await s.act("finish é", () => s.mailbox.finishQueueEdit("alpha", id, editId), "none");
    else
      await s.effect(
        `save ${editId}`,
        (mailbox) => mailbox.updateQueuedMessage("alpha", id, editId, [], [], editId),
        "none",
      );
  }
  await s.ask("order", outcomes);
  await s.rows("order");
  for (const editId of ["constructor", "__proto__", "toString"]) {
    await s.act(`begin ${editId}`, () => s.mailbox.beginQueueEdit("alpha", id, editId), "none");
    await s.act(`finish ${editId}`, () => s.mailbox.finishQueueEdit("alpha", id, editId), "none");
    await s.step(`outcome ${editId}`, () => s.mailbox.finishedQueueEditAction("alpha", id, editId) ?? null);
  }
  await s.ask("odd order", outcomes);
  for (const key of ["b:1", "10", "9", "a", "", "constructor", "__proto__", "toString"])
    await s.send(`key ${key}`, { idempotencyKey: key }, "none");
  await s.look("odd keys");
  await s.act("forget", () => s.mailbox.forgetIdempotencyKey("toString"), "light");
  await s.reopen("reopen", () => {}, "full");
  s.close();
}

async function twins(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "twins", true);
  s.messages.set("m1", "m1");
  s.deliveries.set("d1", "d1");
  writeLegacy(
    s,
    legacyState({
      messages: ["first", "second"].map((text) => messageRow("m1", { text })),
      deliveries: [1, 2].map((queueOrder) => deliveryRow("d1", "m1", { queueOrder })),
      reactions: ["👍", "🎉"].map((emoji) => ({
        agentId: "alpha",
        messageId: "m1",
        emoji,
        actor: USER,
        updatedAt: AT,
      })),
    }),
  );
  await s.open();
  await s.effect("react", (mailbox) => mailbox.setReaction("alpha", "m1", agent("beta"), "👀"));
  await s.reopen();
  s.close();
}

async function orphans(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "orphan", true);
  s.messages.set("m1", "m1").set("gone", "gone");
  s.deliveries.set("d0", "d0").set("d1", "d1");
  s.keys.add("k");
  const state = {
    messages: [messageRow("m1")],
    deliveries: [deliveryRow("d0", "gone", { queueOrder: 1 }), deliveryRow("d1", "m1", { queueOrder: 2 })],
    idempotency: { k: "gone" },
  };
  writeLegacy(s, legacyState(state));
  await s.open("none");
  await s.open("none");
  writeLegacy(s, legacyState({ ...state, deliveries: state.deliveries.slice(1) }));
  await s.open("full");
  s.close();
}

async function unreadableMessage(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "unreadable-message");
  await s.open("none");
  await s.send("bad", { idempotencyKey: "bad" }, "none");
  await s.send("good", { idempotencyKey: "good" }, "none");
  await s.reopen("reopen", () =>
    s.database.connection
      .prepare("UPDATE projection_mailbox_messages SET message_json = '{}' WHERE message_id = ?")
      .run(s.message("bad")),
  );
  await s.ask("reopen", () => ({ bad: s.mailbox.receiptForKey("bad"), good: s.mailbox.receiptForKey("good") }));
  const id = s.delivery("bad");
  await s.effect("start", (mailbox) => mailbox.markStarting(id));
  await s.effect("save", (mailbox) => mailbox.updateQueuedMessage("alpha", id, "x", [], []));
  await s.effect("move", (mailbox) => mailbox.moveToTask("alpha", id, "task-1"));
  await s.send("again", { idempotencyKey: "bad" });
  await s.act("forget", () => s.mailbox.forgetIdempotencyKeys("bad", new Date(Date.now() - 1)), "full");
  await s.reopen("reopen after forget");
  s.close();
}
