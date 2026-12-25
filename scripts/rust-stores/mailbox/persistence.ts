import type { ConversationSnapshot } from "@openbot/contracts/ipc";
import { withTransaction } from "../../../src/backend/database/sqlite-transaction";
import { type MailboxRowsWrite, mailboxRows } from "../../mailbox-rows";
import { type Part, Session } from "./session";

const at = (second: number) => new Date(Date.parse("2026-03-04T05:06:07.000Z") + second * 1_000).toISOString();
const TEXT = "Última 🚀 a\u2028b \u0000 \\ \"q\" 'x' \ud83d half";

const file = (id: string) => ({
  id,
  name: `${id} é.txt`,
  size: 12,
  kind: "file" as const,
  mimeType: "text/plain",
  previewKind: "text" as const,
  path: `/files/${id}/${id}.txt`,
  sha256: "0".repeat(64),
});

const message = (id: string, second: number, files: readonly string[] = [], text = `${id} ${TEXT}`) => ({
  id,
  sender: id.endsWith("2") ? { kind: "agent", agentId: "beta" } : { kind: "user" },
  text,
  attachments: files.map(file),
  replyToMessageId: null,
  createdAt: at(second),
});

const delivery = (id: string, messageId: string, status = "queued") => ({
  id,
  messageId,
  recipientAgentId: "alpha",
  queueOrder: Number(id.slice(-1)),
  status,
  turnId: status === "queued" ? null : "alpha-1",
  error: status === "failed" ? TEXT : null,
  createdAt: at(1),
});

const conversation = (text: string, threadId: string | null = "thread-alpha"): ConversationSnapshot => ({
  agentId: "alpha",
  threadId,
  activeTurnId: null,
  revision: 0,
  messages: [{ id: "said-1", author: "assistant", text, createdAt: at(0), status: "completed" }],
});

const made = { ...file("made-1"), previewUrl: null, ownerAgentId: "alpha", ownerThreadId: null };

const full = mailboxRows({
  messages: [message("m1", 2, ["f1", "f2"]), message("m2", 1)],
  deliveries: [delivery("d1", "m1"), delivery("d2", "m2", "failed")],
  drafts: [{ ...file("draft-1"), createdAt: at(3) }],
  generatedAttachments: [made],
  pausedAgentIds: ["alpha", "é"],
  idempotency: { "key:é": "m1", key: "m2" },
  reactions: [
    { agentId: "alpha", messageId: "m1", emoji: "👍", actor: { kind: "user" }, updatedAt: at(4) },
    { agentId: "alpha", messageId: "m1", emoji: "🎉", actor: { kind: "agent", agentId: "beta" }, updatedAt: at(4) },
  ],
});

export const persistence: Part = async (context) => {
  const s = new Session(context, "persistence");
  await s.step("open", () => s.run(s.database.initialize()));
  const { savedRows, saveRows } = context.stores;
  const act = async (label: string, run: () => unknown) => {
    await s.step(label, run);
    await s.rows(label);
    await s.step(`${label} state`, () => savedRows(s.database));
  };
  const save = (write: MailboxRowsWrite) => saveRows(s.database, write);
  const saveWith = (write: MailboxRowsWrite, work: () => unknown) =>
    withTransaction(s.database.connection, () => {
      save(write);
      return work();
    });
  const saveBoth = (snapshot: ConversationSnapshot, detail: unknown, rows = full) =>
    saveWith({ rows, eventType: "mailbox.both" }, () =>
      s.database.persistConversation(snapshot, "conversation.updated", detail),
    );
  const eventType = "mailbox.saved";
  await act("empty", () => undefined);
  await act("replace", () =>
    save({ commandId: "one", rows: full, eventType, fileDeletions: ["/x/1", "/x/1", "/x/é"] }),
  );
  await act("replace with same command", () => save({ commandId: "one", rows: mailboxRows(), eventType }));
  await act("replace with same state", () => save({ commandId: "two", rows: full, eventType }));
  const next = mailboxRows({
    ...full,
    messages: [message("m1", 2, ["f2"], "changed"), message("m3", 5, ["f3"])],
    deliveries: [delivery("d1", "m1", "running"), delivery("d3", "m3")],
    drafts: [],
    pausedAgentIds: ["é"],
    idempotency: { key: "m3" },
    reactions: [{ agentId: "alpha", messageId: "m1", emoji: "❤️", actor: { kind: "user" }, updatedAt: at(5) }],
  });
  await act("change nothing", () =>
    save({ commandId: "three", rows: next, changes: {}, eventType: "mailbox.nothing" }),
  );
  await act("change with same command", () =>
    save({ commandId: "three", rows: next, changes: { messages: ["m1"] }, eventType: "mailbox.nothing" }),
  );
  await act("change some", () =>
    save({
      commandId: "four",
      rows: next,
      changes: {
        messages: ["m1", "m2", "m3", "unknown"],
        deliveries: ["d1", "d2", "d3", "unknown"],
        drafts: ["draft-1"],
        generated: ["made-1", "unknown"],
        savedKeys: { key: "m3" },
        deletedKeys: ["key:é"],
      },
      eventType: "mailbox.changed",
      fileDeletions: ["/x/2"],
    }),
  );
  await act("persist with write", () =>
    saveWith(
      {
        rows: { ...next, messages: [...next.messages, message("m4", 6)] },
        changes: { messages: ["m4"] },
        eventType: "mailbox.with",
      },
      () => "written",
    ),
  );
  await act("persist with failed write", () =>
    saveWith(
      {
        rows: { ...next, messages: [message("m5", 7)] },
        changes: { messages: ["m1", "m5"] },
        eventType: "mailbox.with",
      },
      () => {
        throw new Error("The write failed é.");
      },
    ),
  );
  await act("persist conversation of unknown agent", () => saveBoth(conversation(TEXT), null));
  await act("save agents", () => s.saveAgents());
  await act("persist conversation", () => saveBoth(conversation(TEXT), { é: 1 }));
  s.reject("orchestration_events", "INSERT");
  await act("persist conversation refused", () => saveBoth(conversation("New"), null, next));
  s.accept();
  await act("persist conversation without thread", () => saveBoth(conversation("New", null), null, next));
  await s.step("thread messages", () =>
    s.database.connection.prepare("SELECT * FROM projection_thread_messages ORDER BY rowid").all(),
  );
  await act("replace with nothing", () => save({ commandId: "last", rows: mailboxRows(), eventType }));
  s.close();
};
