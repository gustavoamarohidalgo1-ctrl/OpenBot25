import type { ConversationSnapshot } from "@openbot/contracts/ipc";
import type {
  MailboxProjectionChanges,
  MailboxProjectionState,
} from "../../../src/backend/database/mailbox-projection";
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

const state = (extra: Partial<MailboxProjectionState> = {}): MailboxProjectionState => ({
  messages: [],
  deliveries: [],
  drafts: [],
  generatedAttachments: [],
  pausedAgentIds: [],
  idempotency: {},
  reactions: [],
  ...extra,
});

const changes = (extra: Partial<MailboxProjectionChanges> = {}): MailboxProjectionChanges => ({
  messageIds: new Set(),
  deliveryIds: new Set(),
  draftIds: new Set(),
  generatedAttachmentIds: new Set(),
  reactionKeys: new Set(),
  idempotencyUpserts: new Map(),
  idempotencyDeletes: new Set(),
  ...extra,
});

const conversation = (text: string, threadId: string | null = "thread-alpha"): ConversationSnapshot => ({
  agentId: "alpha",
  threadId,
  activeTurnId: null,
  revision: 0,
  messages: [{ id: "said-1", author: "assistant", text, createdAt: at(0), status: "completed" }],
});

const made = { ...file("made-1"), previewUrl: null, ownerAgentId: "alpha", ownerThreadId: null };

const full = state({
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
  const act = async (label: string, run: () => unknown) => {
    await s.step(label, run);
    await s.rows(label);
    await s.step(`${label} state`, () => s.database.readMailboxState());
  };
  await act("empty", () => undefined);
  await act("replace", () => s.database.replaceMailboxState("one", full, "mailbox.saved", ["/x/1", "/x/1", "/x/é"]));
  await act("replace with same command", () => s.database.replaceMailboxState("one", state(), "mailbox.saved"));
  await act("replace with same state", () => s.database.replaceMailboxState("two", full, "mailbox.saved", [], true));
  const next = state({
    ...full,
    messages: [message("m1", 2, ["f2"], "changed"), message("m3", 5, ["f3"])],
    deliveries: [delivery("d1", "m1", "running"), delivery("d3", "m3")],
    drafts: [],
    pausedAgentIds: ["é"],
    idempotency: { key: "m3" },
    reactions: [{ agentId: "alpha", messageId: "m1", emoji: "❤️", actor: { kind: "user" }, updatedAt: at(5) }],
  });
  await act("change nothing", () => s.database.applyMailboxChanges("three", next, changes(), "mailbox.nothing"));
  await act("change with same command", () =>
    s.database.applyMailboxChanges("three", next, changes({ messageIds: new Set(["m1"]) }), "mailbox.nothing"),
  );
  await act("change some", () =>
    s.database.applyMailboxChanges(
      "four",
      next,
      changes({
        messageIds: new Set(["m1", "m2", "m3", "unknown"]),
        deliveryIds: new Set(["d1", "d2", "d3", "unknown"]),
        draftIds: new Set(["draft-1"]),
        generatedAttachmentIds: new Set(["made-1", "unknown"]),
        idempotencyUpserts: new Map([["key", "m3"]]),
        idempotencyDeletes: new Set(["key:é"]),
        rowLookup: {
          message: (id) => next.messages.find((row) => row.id === id),
          delivery: (id) => next.deliveries.find((row) => row.id === id),
        },
      }),
      "mailbox.changed",
      ["/x/2"],
    ),
  );
  await act("persist with write", () =>
    s.database.persistMailboxChangesWith(
      { ...next, messages: [...next.messages, message("m4", 6)] },
      changes({ messageIds: new Set(["m4"]) }),
      "mailbox.with",
      () => "written",
    ),
  );
  await act("persist with failed write", () =>
    s.database.persistMailboxChangesWith(
      { ...next, messages: [message("m5", 7)] },
      changes({ messageIds: new Set(["m1", "m5"]) }),
      "mailbox.with",
      () => {
        throw new Error("The write failed é.");
      },
    ),
  );
  await act("persist conversation of unknown agent", () =>
    s.database.persistConversationAndMailbox(conversation(TEXT), "conversation.updated", null, full, "mailbox.both"),
  );
  await act("save agents", () => s.saveAgents());
  await act("persist conversation", () =>
    s.database.persistConversationAndMailbox(
      conversation(TEXT),
      "conversation.updated",
      { é: 1 },
      full,
      "mailbox.both",
    ),
  );
  s.reject("orchestration_events", "INSERT");
  await act("persist conversation refused", () =>
    s.database.persistConversationAndMailbox(conversation("New"), "conversation.updated", null, next, "mailbox.both"),
  );
  s.accept();
  await act("persist conversation without thread", () =>
    s.database.persistConversationAndMailbox(
      conversation("New", null),
      "conversation.updated",
      null,
      next,
      "mailbox.both",
    ),
  );
  await s.step("thread messages", () =>
    s.database.connection.prepare("SELECT * FROM projection_thread_messages ORDER BY rowid").all(),
  );
  await act("replace with nothing", () => s.database.replaceMailboxState("last", state(), "mailbox.saved"));
  s.close();
};
