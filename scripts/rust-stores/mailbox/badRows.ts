import { AT, deliveryRow, fileRow, legacyState, messageRow, writeLegacy } from "./legacy";
import type { Answer } from "./reads";
import { agent, type Part, routine, Session, USER } from "./session";

const GONE = Symbol("gone");
type Patch = readonly [path: string, value: Answer | typeof GONE];
type Patches = Readonly<Record<string, Patch>>;

const LONG = "x".repeat(201);
const patches = (path: string, values: readonly (Answer | typeof GONE)[]): readonly (readonly [string, Patch])[] =>
  values.map((value) => [`${path} ${value === GONE ? "gone" : JSON.stringify(value).slice(0, 60)}`, [path, value]]);
const table = (fields: Readonly<Record<string, readonly (Answer | typeof GONE)[]>>): Patches =>
  Object.fromEntries(Object.entries(fields).flatMap(([path, values]) => patches(path, values)));

const FILE_FIELDS = {
  id: [GONE, null, 1, ""],
  name: [GONE, null, 1, ""],
  size: [GONE, null, "4", -1, 1.5, 1e300],
  kind: [GONE, null, "folder", "image", "video"],
  mimeType: [GONE, null, 1, "", "odd type"],
  previewKind: [GONE, null, "image", "pdf", "none", "video"],
  previewUrl: [null, 1, "", "openbot-attachment://file/x", "https://example.com/x"],
  path: [GONE, null, 1, ""],
  sha256: [GONE, null, 1, ""],
  deletedAt: [null, 1, "", "not a date", AT],
  unknown: [{ kept: [1, 2.5] }],
} as const;
const nested = (prefix: string, fields: Readonly<Record<string, readonly (Answer | typeof GONE)[]>>) =>
  Object.fromEntries(Object.entries(fields).map(([field, values]) => [`${prefix}.${field}`, values]));

const MESSAGES = table({
  id: [GONE, null, 1, ""],
  sender: [
    GONE,
    null,
    "user",
    {},
    { kind: "bot", botId: "alpha" },
    { kind: "robot" },
    USER,
    agent("beta"),
    routine("run-1"),
  ],
  text: [GONE, null, 1, ""],
  attachments: [GONE, null, {}, [null], [1]],
  ...nested("attachments[0]", FILE_FIELDS),
  voiceRecording: [null, 1, {}, fileRow("voice")],
  replyToMessageId: [GONE, 1, "", "m0"],
  createdAt: [GONE, null, 1, "", "not a date"],
  expectsReply: [null, true, false, 0],
  welcome: [null, true, false, 1],
  agentSetup: [null, true, false, 1],
  channelId: [null, 1, "", "channel-1"],
  taskId: [null, 1, "", "task-1"],
  senderTaskId: [null, 1, "", "task-1"],
  heldRequestIds: [null, "m0", [], ["m0"], [1], ["m0", null]],
  requesterIds: [null, "m0", [], ["alpha"], [1], ["alpha", null]],
  senderMember: [
    null,
    1,
    {},
    { id: "member", name: "Zoë" },
    { id: "", name: "Zoë" },
    { id: "member", name: "" },
    { id: "member", name: 1 },
    { id: LONG, name: "Zoë" },
    { id: "member", name: LONG },
    { id: "member", name: "Zoë", extra: true },
  ],
  messaging: [null, 1, {}, { linkId: "link", authorId: "a", authorName: "A", platformMessageId: "p" }],
  messagingReturn: [null, 1, {}, { linkId: "link", authorId: "a", authorName: "A", platformMessageId: "p" }],
  unknown: ["kept"],
});

const ROUTINES = table({
  "sender.routineId": [GONE, null, 1, ""],
  "sender.runId": [GONE, null, 1, ""],
  "sender.routineName": [GONE, null, 1, "", LONG],
  "sender.scheduledFor": [GONE, null, 1, "", "not a date"],
  "sender.extra": [true],
});

const AGENTS = table({ "sender.agentId": [GONE, null, 1, ""], "sender.kind": [GONE, "user"], "sender.extra": [true] });

const ORIGINS = table({
  "messaging.linkId": [GONE, null, 1, ""],
  "messaging.authorId": [GONE, null, 1, ""],
  "messaging.authorName": [GONE, null, 1, ""],
  "messaging.platformMessageId": [GONE, null, 1, ""],
  "messaging.mentioned": [null, true, false, 1],
  "messaging.replyTo": [null, 1, {}, { authorName: "B", text: "Before", sentAt: AT }],
  "messaging.replyTo.authorName": [GONE, null, 1, ""],
  "messaging.replyTo.text": [GONE, null, 1, ""],
  "messaging.replyTo.sentAt": [GONE, null, 1, "", "not a date"],
  "messaging.unknown": ["kept"],
  "messagingReturn.linkId": [GONE, 1],
});

const DELIVERIES = table({
  id: [GONE, null, 1, ""],
  messageId: [GONE, null, 1, ""],
  recipientAgentId: [GONE, null, 1, ""],
  recipientBotId: ["beta"],
  queueOrder: [GONE, null, "1", -1, 1.5, 1e300],
  status: [GONE, null, "lost", "queued", "starting", "running", "completed", "failed", "interrupted", "cancelled"],
  turnId: [GONE, 1, "", "alpha-1"],
  error: [GONE, 1, "", "No é"],
  createdAt: [GONE, null, 1, "", "not a date"],
  steeredAt: [null, 1, "", "not a date", AT, "2026-03-04"],
  steerFallback: [null, 1, "steer-failed", "unknown"],
  editId: [null, 1, "", "edit-1"],
  finishedEditOutcomes: [
    null,
    [],
    {},
    { "edit-1": null },
    { "edit-1": {} },
    { "edit-1": { action: "cancel" } },
    { "edit-1": { action: "save" } },
    { "edit-1": { action: "save", saveHash: "h" } },
    { "edit-1": { action: "save", saveHash: 1 } },
    { "edit-1": { action: "drop" } },
    { "edit-1": { action: "cancel" }, "edit-2": { action: "drop" } },
    { "10": { action: "cancel" }, "9": { action: "cancel" } },
  ],
  resumeAfterUsageLimit: [
    null,
    1,
    {},
    { turnId: "t", workSteps: "", previousTurnIds: [] },
    { turnId: "t", workSteps: "s", previousTurnIds: ["u"] },
    { turnId: 1, workSteps: "s", previousTurnIds: [] },
    { turnId: "t", workSteps: 1, previousTurnIds: [] },
    { turnId: "t", workSteps: "s" },
    { turnId: "t", workSteps: "s", previousTurnIds: [1] },
    { turnId: "", workSteps: "s", previousTurnIds: [""] },
  ],
  planContinuation: [
    null,
    1,
    {},
    { turnIds: [] },
    { turnIds: ["t"] },
    { turnIds: ["t"], queued: true },
    { turnIds: ["t"], queued: false },
    { turnIds: [1] },
    { turnIds: "t" },
  ],
  unknown: [{ kept: true }],
});

const DRAFTS = table({
  ...FILE_FIELDS,
  createdAt: [GONE, null, 1, "", "not a date"],
  ownerEditId: [GONE, null, 1, "", "edit-2"],
  preserveOnRestart: [null, true, false, 1],
});

const GENERATED = table({
  ...FILE_FIELDS,
  ownerAgentId: [GONE, null, 1, ""],
  ownerBotId: ["beta"],
  ownerThreadId: [GONE, null, 1, ""],
});

export const badRows: Part = async (context) => {
  await messages(context, "messages", MESSAGES, { attachments: [fileRow("file")] });
  await messages(context, "routines", ROUTINES, { sender: routine("run-1") });
  await messages(context, "agents", AGENTS, { sender: agent("beta") });
  const origin = {
    linkId: "link",
    authorId: "a",
    authorName: "A",
    platformMessageId: "p",
    replyTo: { authorName: "B", text: "Before", sentAt: AT },
  };
  await messages(context, "origins", ORIGINS, { messaging: origin, messagingReturn: origin });
  await deliveries(context);
  await fileRows(context, "drafts", DRAFTS, { ownerEditId: "edit-1", createdAt: AT });
  await fileRows(context, "generated", GENERATED, { ownerAgentId: "alpha", ownerThreadId: "thread-1" });
  await reactions(context);
  await badLegacy(context);
};

function patch(s: Session, tableName: string, column: string, idColumn: string, rows: Patches, prefix: string): void {
  for (const [index, [path, value]] of Object.values(rows).entries()) {
    const id = `${prefix}${index}`;
    const connection = s.database.connection;
    if (value === GONE)
      connection
        .prepare(`UPDATE ${tableName} SET ${column} = json_remove(${column}, ?) WHERE ${idColumn} = ?`)
        .run(`$.${path}`, id);
    else
      connection
        .prepare(`UPDATE ${tableName} SET ${column} = json_set(${column}, ?, json(?)) WHERE ${idColumn} = ?`)
        .run(`$.${path}`, JSON.stringify(value), id);
  }
}

async function answers(s: Session, rows: Patches, read: (index: number) => Answer): Promise<void> {
  for (const [index, label] of Object.keys(rows).entries()) await s.ask(label, () => read(index));
}

const stored = (s: Session, tableName: string, column: string) =>
  s.database.connection
    .prepare(`SELECT ${column} FROM ${tableName} ORDER BY rowid`)
    .all()
    .flatMap((row) => Object.values(row).map(String));

async function afterwards(s: Session, tableName: string, column: string): Promise<void> {
  await s.rows("opened");
  await s.send("next");
  await s.effect("write everything", (mailbox) => mailbox.deleteAgentData("nobody"));
  await s.ask("kept rows", () => stored(s, tableName, column));
  await s.reopen("open again", () => {}, "light");
  s.close();
}

async function messages(
  context: Parameters<Part>[0],
  name: string,
  rows: Patches,
  more: Readonly<Record<string, Answer>>,
): Promise<void> {
  const s = new Session(context, `bad ${name}`, true);
  const ids = Object.keys(rows).map((_label, index) => index);
  writeLegacy(
    s,
    legacyState({
      messages: ids.map((id) => messageRow(`m${id}`, more)),
      deliveries: ids.map((id) => deliveryRow(`d${id}`, `m${id}`, { queueOrder: id })),
    }),
  );
  await s.open("none");
  await s.reopen(
    "open bad rows",
    () => patch(s, "projection_mailbox_messages", "message_json", "message_id", rows, "m"),
    "none",
  );
  await answers(s, rows, (index) => s.mailbox.getDelivery(`d${index}`) ?? null);
  await afterwards(s, "projection_mailbox_messages", "message_id");
}

async function deliveries(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "bad deliveries", true);
  const ids = Object.keys(DELIVERIES).map((_label, index) => index);
  writeLegacy(
    s,
    legacyState({
      messages: ids.map((id) => messageRow(`m${id}`)),
      deliveries: ids.map((id) => deliveryRow(`d${id}`, `m${id}`, { queueOrder: id })),
    }),
  );
  await s.open("none");
  await s.reopen(
    "open bad rows",
    () => patch(s, "projection_deliveries", "delivery_json", "delivery_id", DELIVERIES, "d"),
    "none",
  );
  await answers(s, DELIVERIES, (index) => s.mailbox.getDelivery(`d${index}`)?.delivery ?? null);
  await afterwards(s, "projection_deliveries", "delivery_id");
}

async function fileRows(
  context: Parameters<Part>[0],
  name: "drafts" | "generated",
  rows: Patches,
  more: Readonly<Record<string, Answer>>,
): Promise<void> {
  const s = new Session(context, `bad ${name}`, true);
  const files = Object.keys(rows).map((_label, index) => fileRow(`f${index}`, more));
  writeLegacy(
    s,
    legacyState({
      messages: [messageRow("m1"), messageRow("m2")],
      deliveries: [
        deliveryRow("d1", "m1", { queueOrder: 0, editId: "edit-1" }),
        deliveryRow("d2", "m2", { queueOrder: 1, editId: "edit-2" }),
      ],
      ...(name === "drafts" ? { drafts: files } : { generatedAttachments: files }),
    }),
  );
  await s.open("none");
  await s.reopen(
    "open bad rows",
    () => patch(s, "projection_attachments", "metadata_json", "attachment_id", rows, "f"),
    "none",
  );
  await answers(s, rows, (index) => ({
    draft: s.mailbox.draftName(`f${index}`),
    stored: s.mailbox.listStoredFiles().find(({ attachment }) => attachment.id === `f${index}`) ?? null,
  }));
  await afterwards(s, "projection_attachments", "attachment_id");
}

async function reactions(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "bad reactions", true);
  await s.open("none");
  const rows: readonly (readonly [string, string, string, string, string, string])[] = [
    ["alpha", "good", "👍", "user", "", AT],
    ["alpha", "agent", "👍", "agent", "beta", AT],
    ["alpha", "agent without id", "👍", "agent", "", AT],
    ["alpha", "user with id", "👍", "user", "beta", AT],
    ["alpha", "words", "words", "user", "", AT],
    ["alpha", "no emoji", "", "user", "", AT],
    ["alpha", "two emojis", "👍👍", "user", "", AT],
    ["alpha", "flag", "🇪🇸", "user", "", AT],
    ["alpha", "family", "👨‍👩‍👧‍👦", "user", "", AT],
    ["alpha", "heart", "❤️", "user", "", AT],
    ["alpha", "digit", "1", "user", "", AT],
    ["alpha", "bad date", "👍", "user", "", "not a date"],
    ["alpha", "no date", "👍", "user", "", ""],
    ["", "no agent", "👍", "user", "", AT],
    ["alpha", "", "👍", "user", "", AT],
    ["alpha", "actors", "👍", "agent", "zeta", AT],
    ["alpha", "actors", "🎉", "agent", "Beta", AT],
    ["alpha", "actors", "👀", "user", "", AT],
    ["alpha", "actors", "👍", "agent", "é", AT],
    ["alpha", "actors", "🎉", "agent", "alpha", AT],
  ];
  await s.reopen(
    "open bad rows",
    () => {
      for (const row of rows)
        s.database.connection
          .prepare(
            "INSERT INTO projection_reactions (agent_id, message_id, emoji, actor_kind, actor_agent_id, updated_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, 1)",
          )
          .run(...row);
    },
    "none",
  );
  await s.ask("reactions", () => [...s.mailbox.reactionsFor("alpha")]);
  await s.ask("reactions without agent", () => [...s.mailbox.reactionsFor("")]);
  await afterwards(s, "projection_reactions", "message_id || ' ' || actor_agent_id AS reaction");
}

async function badLegacy(context: Parameters<Part>[0]): Promise<void> {
  const delivery = deliveryRow("d1", "m1", { queueOrder: 0 });
  const message = messageRow("m1");
  const states: Readonly<Record<string, Readonly<Record<string, Answer>>>> = {
    "bad delivery": { messages: [message], deliveries: [{ ...delivery, status: "lost" }] },
    "bad draft": { drafts: [fileRow("f1")] },
    "bad generated": { generatedAttachments: [fileRow("f1", { ownerAgentId: 1 })] },
    "bad reaction": { reactions: [{ agentId: "alpha", messageId: "m1", emoji: "words", updatedAt: AT }] },
    "bad paused": { pausedAgentIds: [1] },
    "bad keys": { messages: [message], idempotency: { one: 1 } },
    "keys as list": { idempotency: ["one"] },
    "no lists": { drafts: undefined, generatedAttachments: undefined, pausedAgentIds: undefined, reactions: undefined },
    "no keys": { idempotency: undefined },
    "no messages": { messages: null },
    "row is null": { messages: [null] },
  };
  for (const [name, state] of Object.entries(states)) {
    const s = new Session(context, `legacy ${name}`, true);
    writeLegacy(s, legacyState(state));
    await s.open("light");
    s.close();
  }
}
