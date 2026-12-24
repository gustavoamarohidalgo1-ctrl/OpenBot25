import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { agent, type Part, PNG, Session, USER } from "./session";

const AT = "2026-03-04T05:06:07.000Z";
const FILE = { size: 4, kind: "file", mimeType: "text/plain", previewKind: "text", path: "/none/é", sha256: "0" };
const EMPTY = {
  version: 3,
  messages: [],
  deliveries: [],
  drafts: [],
  pausedAgentIds: [],
  idempotency: {},
  reactions: [],
};

const LEGACY = {
  version: 1,
  messages: [
    {
      id: "m1",
      sender: { kind: "bot", botId: "alpha" },
      text: "From é",
      attachments: [],
      replyToMessageId: "",
      createdAt: AT,
    },
    {
      id: "m2",
      sender: { kind: "routine", routineId: "r", runId: "x", routineName: "😀".repeat(90), scheduledFor: AT },
      senderMember: { id: "", name: "Nobody" },
      text: "Routine",
      attachments: [{ id: "f1", name: "é.txt", ...FILE }],
      replyToMessageId: null,
      createdAt: AT,
      extra: { kept: true },
    },
    {
      id: "m3",
      sender: { kind: "user" },
      senderMember: { id: "member-1", name: "Zoë" },
      text: "User",
      attachments: [],
      replyToMessageId: "m1",
      createdAt: AT,
    },
  ],
  deliveries: [
    {
      id: "d1",
      messageId: "m1",
      recipientBotId: "beta",
      status: "completed",
      turnId: "beta-1",
      error: null,
      createdAt: AT,
    },
    { id: "d2", messageId: "m2", recipientBotId: "alpha", status: "queued", turnId: null, error: null, createdAt: AT },
    {
      id: "d3",
      messageId: "m3",
      recipientBotId: "alpha",
      queueOrder: 5,
      status: "running",
      turnId: "alpha-1",
      error: null,
      createdAt: AT,
    },
    {
      id: "d4",
      messageId: "m3",
      recipientAgentId: "beta",
      recipientBotId: "x",
      status: "queued",
      turnId: null,
      error: null,
      createdAt: AT,
    },
  ],
  drafts: [{ id: "draft-1", name: "draft.txt", ...FILE, createdAt: AT }],
  generatedAttachments: [{ id: "g1", name: "made.png", ...FILE, ownerBotId: "alpha", ownerThreadId: "thread-1" }],
  pausedBotIds: ["alpha"],
  idempotency: { "one:beta:beta-1:0": "m1", two: "m3" },
  reactions: [
    { botId: "alpha", messageId: "m1", emoji: "👍", updatedAt: AT },
    { botId: "alpha", messageId: "m1", emoji: "🎉", actor: { kind: "bot", botId: "beta" }, updatedAt: AT },
  ],
};

export const restarts: Part = async (context) => {
  await legacyFiles(context);
  await unreadableRows(context);
  await secondStore(context);
};

async function legacyFiles(context: Parameters<Part>[0]): Promise<void> {
  const contents: Readonly<Record<string, string>> = {
    current: JSON.stringify(LEGACY),
    "with mark": `\ufeff${JSON.stringify({ ...EMPTY, version: 2, pausedAgentIds: ["é"] })}`,
    empty: "",
    blank: " \n\u0000",
    broken: '{"version":3',
    list: "[]",
    "version 4": JSON.stringify({ ...EMPTY, version: 4 }),
    "bad row": JSON.stringify({ ...LEGACY, messages: [{ ...LEGACY.messages[0], text: 1 }] }),
    "no deliveries": JSON.stringify({ ...EMPTY, deliveries: undefined }),
  };
  for (const [label, content] of Object.entries(contents)) {
    const s = new Session(context, `legacy ${label}`);
    for (const id of ["m1", "m2", "m3"]) s.messages.set(id, id);
    for (const id of ["d1", "d2", "d3", "d4"]) s.deliveries.set(id, id);
    for (const key of Object.keys(LEGACY.idempotency)) s.keys.add(key);
    s.turns.add("beta-1").add("alpha-1");
    mkdirSync(s.folder, { recursive: true });
    writeFileSync(join(s.folder, "mailbox.json"), content);
    await s.open(label === "current" ? "full" : "light");
    await s.step("backups", () =>
      readdirSync(s.folder)
        .filter((name) => name.startsWith("mailbox"))
        .sort(),
    );
    if (label === "current") {
      await s.send("new", { recipientAgentIds: ["alpha"] });
      await s.reopen();
    }
    s.close();
  }
}

async function unreadableRows(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "unreadable");
  await s.open("none");
  for (const alias of ["good", "bad text", "bad status", "bad reply", "half", "bare"])
    await s.send(alias, { idempotencyKey: `key ${alias}` }, "none");
  await s.draft("bad draft.txt", "bad", "text/plain", { preserveOnRestart: true });
  await s.draft("good draft.txt", "good", "text/plain", { preserveOnRestart: true });
  for (const name of ["bad made.png", "good made.png"])
    s.keepFiles([
      await s.effect(`generate ${name}`, (mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG, name }), "none"),
    ]);
  await s.effect("react", (mailbox) => mailbox.setReaction("alpha", s.message("good"), USER, "👍"), "none");
  await s.effect(
    "react bad",
    (mailbox) => mailbox.setReaction("alpha", s.message("half"), agent("beta"), "🎉"),
    "none",
  );
  const patch = (table: string, column: string, idColumn: string, id: string, path: string, value: string) =>
    s.database.connection
      .prepare(`UPDATE ${table} SET ${column} = json_set(${column}, ?, json(?)) WHERE ${idColumn} = ?`)
      .run(path, value, id);
  const patchMessage = (alias: string, path: string, value: string) =>
    patch("projection_mailbox_messages", "message_json", "message_id", s.message(alias), path, value);
  await s.reopen("reopen with bad rows", () => {
    patchMessage("bad text", "$.text", "1");
    patchMessage("bad reply", "$.expectsReply", "true");
    patchMessage("half", "$.text", '"New \\ud83d message"');
    patchMessage("bare", "$.unknownField", '{"kept":[1,2.5,"é"]}');
    patch("projection_deliveries", "delivery_json", "delivery_id", s.delivery("bad status"), "$.status", '"lost"');
    patch("projection_deliveries", "delivery_json", "delivery_id", s.delivery("bare"), "$.queueOrder", "null");
    patch("projection_attachments", "metadata_json", "name", "bad draft.txt", "$.size", '"big"');
    patch("projection_attachments", "metadata_json", "name", "bad made.png", "$.ownerAgentId", "7");
    s.database.connection.prepare("UPDATE projection_reactions SET emoji = 'words' WHERE emoji = '🎉'").run();
  });
  await s.tree("bad rows");
  await s.send("retry", { idempotencyKey: "key bad text" });
  await s.send("retry status", { idempotencyKey: "key bad status" });
  await s.reopen("reopen again");
  await s.act("replace all keeps bad rows", () => s.run(s.mailbox.deleteAgentData("nobody")), "full");
  await s.tree("replaced all");
  s.close();
}

async function secondStore(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "second-store");
  await s.open("none");
  await s.send("one", { idempotencyKey: "one" });
  await s.act("not open yet", () => {
    const other = context.stores.mailbox(s.folder, s.shared, s.database);
    return {
      before: other.listQueue("alpha"),
      reads: other.savedStateGeneration() === null,
    };
  });
  await s.act("second store", async () => {
    const other = context.stores.mailbox(s.folder, s.shared, s.database);
    await s.run(other.initialize());
    const before = other.listQueue("alpha");
    await s.run(other.markStarting(s.delivery("one")));
    return { before, first: s.mailbox.listQueue("alpha"), second: other.listQueue("alpha") };
  });
  await s.send("two", { idempotencyKey: "two" });
  await s.act("restore from second", () => s.mailbox.restorePersistedState(), "full");
  s.close();
}
