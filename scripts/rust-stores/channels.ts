import { DatabaseSync } from "node:sqlite";
import type { ChannelMessage, ChannelTask, ConversationMessage } from "@openbot/contracts/ipc";
import { type ChannelAssignment, ChannelStore } from "../../src/backend/channel-store";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";
import { type Scenario, unordered } from "./recorder";

export interface Stores {
  readonly channels: ChannelStore;
  readonly second: ChannelStore;
  readonly refusing: ChannelStore;
  readonly folderChanges: string[][];
}

export function stores(database: OpenBotDatabase): Stores {
  const folderChanges: string[][] = [];
  const channels = new ChannelStore(database, (agentIds) => folderChanges.push([...agentIds]));
  const refusing = new ChannelStore(database, () => {
    throw new Error(`Folder change refused, transaction: ${database.connection.isTransaction}`);
  });
  return { channels, second: new ChannelStore(database), refusing, folderChanges };
}

type MessageFields = Partial<Omit<ChannelMessage, "message">> & { readonly message?: Partial<ConversationMessage> };

const at = (minute: number) => `2026-01-02T03:${String(minute).padStart(2, "0")}:00.000Z`;

function entry(channelId: string, id: string, text: string, fields: MessageFields = {}): ChannelMessage {
  const { message, ...rest } = fields;
  return {
    id,
    channelId,
    sequence: 0,
    author: { kind: "member", id: "m1", name: "María 😀" },
    taskId: null,
    superseded: false,
    ...rest,
    message: { id, author: "user", text, createdAt: at(1), status: "completed", ...message },
  };
}

function work(
  channelId: string,
  id: string,
  state: ChannelTask["state"],
  fields: Partial<ChannelTask> = {},
): ChannelTask {
  return {
    id,
    channelId,
    parentTaskId: null,
    rootTaskId: id,
    ownerAgentId: "a1",
    requestMessageId: "m-1",
    instruction: "Revisión “final” 🚀",
    attachmentDraftIds: [],
    expectedResult: "ok",
    sourceMessageIds: ["m-1"],
    dependencies: [],
    resources: ["host"],
    state,
    revision: 1,
    assignmentCount: 0,
    error: null,
    ...fields,
  };
}

function assigned(
  channelId: string,
  id: string,
  taskId: string,
  state: ChannelAssignment["state"],
  fields: Partial<ChannelAssignment> = {},
): ChannelAssignment {
  return {
    id,
    channelId,
    taskId,
    agentId: "a1",
    taskRevision: 1,
    requestMessageId: "m-1",
    resources: ["host"],
    awaitedTaskIds: [],
    pendingRevision: null,
    pendingOutcome: null,
    throughSequence: 0,
    summaryVersion: 0,
    deliveryId: null,
    turnId: null,
    state,
    ...fields,
  };
}

const TEXTS = [
  "Última revisión 🚀 — “comillas”",
  "東京タワーで会議があります",
  "a\u2028b\u2029c",
  "tab\tnew\nline \\ \"q\" 'x'",
  "nul\u0000mark \u007f",
  "half \ud83d emoji",
  "**bold** [link](https://example.com) `code`",
  "",
  "# Title\n\n- one\n- two",
];

type Json = string | number | boolean | null | undefined | readonly Json[] | Fields;

interface Fields {
  readonly [key: string]: Json;
}

const action = { id: "go", label: "Go", style: "primary" };
const confirm = {
  type: "confirm",
  title: "¿Seguro?",
  fields: [{ label: "Zona", select: "zone", options: ["Norte", "Sur"] }],
  actions: [action, { id: "no", label: "No" }],
};
const choice = {
  type: "choice",
  title: "Elige",
  options: [
    { id: "a", label: "A" },
    { id: "b", label: "B" },
  ],
};
const form = {
  type: "form",
  title: "Datos",
  fields: [
    { id: "botId2", kind: "text", label: "Clave", required: true, secret: true },
    { id: "day", kind: "date", label: "Día", value: "2024-02-29" },
  ],
};
const block = (spec: Fields, state: Fields = { status: "pending" }, fields: Fields = {}) => ({
  version: 1,
  blockId: "b.1",
  spec,
  state,
  ...fields,
});
const answered = (actionId: string, values?: Fields) => ({ status: "answered", response: { actionId, values } });

const CONTRACT_FIELDS: Readonly<Record<string, Fields>> = {
  "form without fields": { uiBlock: block({ type: "form", title: "T", fields: [] }) },
  form: { uiBlock: block(form, answered("submit", { day: "2025-01-01" })) },
  "form with a day that does not exist": { uiBlock: block(form, answered("submit", { day: "2025-02-29" })) },
  "form with a legacy value key": {
    uiBlock: block(
      { ...form, fields: [{ id: "agentId", kind: "text", label: "Agente" }] },
      answered("submit", { botId: "a1" }),
    ),
  },
  confirm: {
    uiBlock: block(confirm, {
      ...answered("go", { zone: "Sur" }),
      autoAnswer: { actionId: "go", at: "2026-01-01T00:00:00.000Z" },
    }),
  },
  "confirm with an unknown action": { uiBlock: block(confirm, answered("other")) },
  "confirm with a bad time": {
    uiBlock: block(confirm, { status: "pending", autoAnswer: { actionId: "go", at: "x" } }),
  },
  "confirm with the same label": { uiBlock: block({ ...confirm, actions: [action, { id: "no", label: " GO " }] }) },
  choice: { uiBlock: block(choice, answered("submit", { selected: ["a"] })) },
  "choice with two answers": { uiBlock: block(choice, answered("submit", { selected: ["a", "b"] })) },
  "legacy block id": { uiBlock: block(choice, undefined, { blockId: "botId" }) },
  "answered without an answer": { uiBlock: block(choice, { status: "answered" }) },
  "vault request without a form": { uiBlock: block(choice, undefined, { vault: { kind: "card" } }) },
  "no block": { uiBlock: null },
  "word reaction": { reaction: "thumbs" },
  "empty reaction": { reaction: "" },
  "no reaction": { reaction: null },
  "skin tone reaction": { reaction: "👍🏽" },
  "family reaction": { reaction: "👨‍👩‍👧‍👦" },
  "keycap reaction": { reaction: "1️⃣" },
  "digit reaction": { reaction: "1" },
  "two reactions in one": { reaction: "👍👍" },
  "reaction with text": { reaction: "👍 " },
  reactions: { reactions: [{ emoji: "🇪🇸", actor: { kind: "user" } }] },
  "word in reactions": { reactions: [{ emoji: "ok", actor: { kind: "user" } }] },
  "legacy reaction actor": { reactions: [{ emoji: "🎉", actor: { kind: "bot", botId: "a1" } }] },
  "null legacy sender": { senderBotId: null },
  "empty legacy sender": { senderBotId: "" },
  "legacy sender": { senderBotId: "a1" },
  "null legacy sender and empty reply": { senderBotId: null, replyToMessageId: "" },
  "legacy sender and empty reply": { senderBotId: "a1", replyToMessageId: "" },
};

export const scenario: Scenario<Stores> = async ({
  database,
  stores: { channels, second, refusing, folderChanges },
  step,
}) => {
  const { connection } = database;
  const none = { messages: [], tasks: [], assignments: [] };
  const count = (table: string) => connection.prepare(`SELECT COUNT(*) AS rows FROM ${table}`).get();
  const inTransaction = <Value>(run: () => Value): Value => {
    connection.exec("BEGIN IMMEDIATE");
    try {
      return run();
    } finally {
      connection.exec("ROLLBACK");
    }
  };
  const say = (operationId: string, channelId: string, ...messages: ChannelMessage[]) =>
    channels.commit(operationId, { ...none, channel: channels.get(channelId), messages });
  const draft = {
    name: "Operación 😀",
    title: "Título",
    instructions: "Línea 1\nLínea 2\u2028fin",
    members: [{ agentId: "a1" }, { agentId: "a2" }],
    leadAgentId: "a1",
  };

  await step("list before any channel", () => channels.list("m1"));
  await step("ids before any channel", () => channels.ids());
  await step("get missing", () => channels.get("nope"));
  await step("exists missing", () => channels.exists("nope"));
  await step("folders before any channel", () => channels.memberFolders("a1"));
  await step("create", () => channels.create("c1", draft));
  await step("commit c1", () => channels.commit("create-c1", { ...none, channel: channels.create("c1", draft) }));
  await step("commit c1 again", () =>
    channels.commit("create-c1", { ...none, channel: channels.create("c1", { ...draft, name: "Other" }) }),
  );
  await step("commit c2", () =>
    channels.update(
      {
        ...channels.create("c2", { ...draft, name: "Beta", icon: { name: "globe", hue: 120 }, isolated: true }),
        folders: ["/work/uno", "/work/dos"],
        imageUrl: null,
      },
      {},
      "create-c2",
    ),
  );
  await step("commit c3 with a browser agent that is no member", () =>
    channels.update(
      channels.create("c3", { ...draft, name: "Gamma", browser: { kind: "member", agentId: "a9" } }),
      { tasks: [], messages: [] },
      "create-c3",
    ),
  );
  await step("commit c4 half emoji name", () =>
    channels.update(
      {
        ...channels.create("c4", {
          name: "half \ud83d",
          title: "",
          instructions: "",
          members: [{ agentId: "a3" }],
          leadAgentId: null,
          browser: { kind: "member", agentId: "a3" },
        }),
        folders: ["/work/tres"],
      },
      {},
      "create-c4",
    ),
  );
  await step("commit c4 again", () => channels.update(channels.get("c4"), {}, "create-c4"));
  await step("get c4", () => channels.get("c4"));
  await step("folder changes", () => folderChanges.splice(0));
  await step("ids", () => channels.ids());
  await step("exists", () => channels.exists("c1"));
  await step("folders a1", () => channels.memberFolders("a1"));
  await step("folders a3", () => channels.memberFolders("a3"));
  await step("folders a9", () => channels.memberFolders("a9"));

  for (const [index, text] of TEXTS.entries()) {
    const fields = { author: { kind: "agent" as const, id: "a1", name: "Ann" }, message: { createdAt: at(index + 2) } };
    await step(`message ${index}`, () => say(`text-${index}`, "c1", entry("c1", `t-${index}`, text, fields)));
    await step(`list ${index}`, () => channels.list("m1").map((item) => item.lastMessage));
  }
  await step("message large", () =>
    say("large", "c1", entry("c1", "large", `${"ñ".repeat(159)}😀${"x".repeat(60_000)}`)),
  );
  await step("list large", () => channels.list("m1")[0]);
  await step("message large emoji on read limit", () => say("cut", "c1", entry("c1", "cut", `${"ñ".repeat(2559)}😀`)));
  await step("list emoji on read limit", () => channels.list("m1")[0]?.lastMessage);
  await step("message question", () =>
    say(
      "question",
      "c1",
      entry("c1", "question", "", { message: { questionPrompt: { requestId: "r", questions: [], resolution: null } } }),
    ),
  );
  await step("list question", () => channels.list("m1")[0]?.lastMessage);
  const attachment = {
    id: "f-1",
    name: "añ.png",
    size: 12,
    kind: "image" as const,
    mimeType: "image/png",
    previewKind: "image" as const,
    previewUrl: null,
  };
  await step("message attachment", () =>
    say("attachment", "c1", entry("c1", "attachment", "", { message: { attachments: [attachment] } })),
  );
  await step("list attachment", () => channels.list("m1")[0]?.lastMessage);
  for (const itemType of [
    "plan",
    "subagents",
    "commentary",
    "channel-change",
    "context-reset",
    "channel-routing-event:x",
    "mcp-sign-in:x",
    "setting-link:x",
    "other",
  ]) {
    const id = `item-${itemType}`;
    const fields = { author: { kind: "coordinator" as const, id: "lead", name: "Lead" }, message: { itemType } };
    await step(`message ${itemType}`, () => say(id, "c1", entry("c1", id, `Item ${itemType}`, fields)));
    await step(`counts ${itemType}`, () => {
      const summary = channels.list("m1")[0];
      return [summary?.unreadCount, summary?.lastMessage?.text];
    });
  }
  await step("own message is read", () => say("own", "c1", entry("c1", "own", "mine")));
  await step("list own", () => channels.list("m1"));
  await step("list agent", () => channels.list("a1").map((item) => item.unreadCount));
  await step("list signed out", () => channels.list("m1", true).map((item) => item.unreadCount));
  await step("second store list", () => second.list("m1").map((item) => item.unreadCount));

  await step("messages all", () => channels.messages("c1").map((item) => [item.id, item.sequence]));
  await step("messages page", () => channels.messages("c1", 5, 2));
  await step("messages before first", () => channels.messages("c1", 1));
  await step("messages limit 0", () => channels.messages("c1", 9, 0));
  await step("messages missing channel", () => channels.messages("nope"));
  await step("messages after", () => channels.messagesAfter("c1", 18).map((item) => item.id));
  await step("messages after end", () => channels.messagesAfter("c1", 999));
  await step("message", () => channels.message("c1", "t-5"));
  await step("message missing", () => channels.message("c1", "nope"));
  await step("message other channel", () => channels.message("c2", "t-5"));
  await step("messages by id", () => unordered(channels.messagesById("c1", ["t-1", "nope", "t-0", "t-1"])));
  await step("messages by no id", () => channels.messagesById("c1", []));
  for (const values of [
    [],
    ["東京"],
    ["comillas”"],
    ['new\nline \\ "q"'],
    ["🚀"],
    ["revisión 🚀 — “comillas”"],
    ["東京", "bold"],
    ["\n", "nothing-here"],
    [""],
  ])
    await step(`mentions ${JSON.stringify(values)}`, () =>
      channels.messagesMentioning("c1", 0, values).map((item) => item.id),
    );
  await step("mentions after", () => channels.messagesMentioning("c1", 2, ["東京"]));

  await step("streaming message", () =>
    say("stream-1", "c1", entry("c1", "stream", "Hel", { message: { status: "streaming" } })),
  );
  await step("changes while streaming", () => channels.completedMessageChanges("c1"));
  await step("streaming grows", () =>
    say("stream-2", "c1", entry("c1", "stream", "Hello", { message: { status: "streaming" } })),
  );
  await step("changes after streaming", () => channels.completedMessageChanges("c1"));
  await step("summary empty", () => channels.summary("c1"));
  await step("save summary", () =>
    channels.saveSummary("c1", { version: 3, throughSequence: 26, text: "Resumen 😀 \ud83d\u2028" }),
  );
  await step("save summary again", () => channels.saveSummary("c1", { version: 3, throughSequence: 1, text: "other" }));
  await step("summary", () => channels.summary("c1"));
  await step("summary missing channel", () =>
    channels.saveSummary("nope", { version: 1, throughSequence: 1, text: "x" }),
  );
  const context = await step("context", () => channels.context("c1", "a1"));
  await step("context again", () => channels.context("c1", "a1"));
  await step("context a2", () => channels.context("c1", "a2"));
  await step("context c2", () => channels.context("c2", "a1"));
  await step("context missing channel", () => channels.context("nope", "a1"));
  await step("accept", () => channels.acceptContext("c1", "a1", "s1", 26, 3));
  await step("accept same", () => channels.acceptContext("c1", "a1", "s1", 26, 3));
  await step("accept a2", () => channels.acceptContext("c1", "a2", "s1", 4, 3));
  await step("accept no context", () => channels.acceptContext("c3", "a1", "s1", 4, 3));
  await step("context accepted", () => channels.context("c1", "a1"));
  await step("streaming completes", () => say("stream-3", "c1", entry("c1", "stream", "Hello", {})));
  await step("changes same content", () => channels.completedMessageChanges("c1"));
  await step("summary kept", () => channels.summary("c1"));
  await step("completed message changes", () => say("edit", "c1", entry("c1", "stream", "Hello!", {})));
  await step("changes edited", () => channels.completedMessageChanges("c1"));
  await step("changes of the second store", () => second.completedMessageChanges("c1"));
  await step("changes of another channel", () => channels.completedMessageChanges("c2"));
  await step("summary dropped", () => channels.summary("c1"));
  await step("context dropped", () => [channels.context("c1", "a1"), channels.context("c1", "a2")]);
  await step("null reply is a change", () =>
    say("reply", "c1", entry("c1", "stream", "Hello!", { message: { replyToMessageId: null } })),
  );
  await step("sequence and superseded are no change", () =>
    say(
      "superseded",
      "c1",
      entry("c1", "stream", "Hello!", { sequence: 77, superseded: true, message: { replyToMessageId: null } }),
    ),
  );
  await step("changes after reply", () => channels.completedMessageChanges("c1"));
  await step("two new messages in one commit", () =>
    say("two", "c2", entry("c2", "two-b", "B"), entry("c2", "two-a", "A"), entry("c2", "two-b", "B2")),
  );
  await step("messages c2", () => channels.messages("c2"));
  await step("rolled back message", () =>
    inTransaction(() => {
      say("rolled", "c2", entry("c2", "rolled", "x", { author: { kind: "agent", id: "a1", name: "Ann" } }));
      return channels.list("m1").map((item) => item.unreadCount);
    }),
  );
  await step("list after rollback", () => channels.list("m1").map((item) => item.unreadCount));
  await step("changes after rollback", () => channels.completedMessageChanges("c2"));

  await step("bad task", () => channels.update(channels.get("c1"), { tasks: [work("c1", "", "queued")] }, "bad-task"));
  for (const [name, fields] of Object.entries<Partial<ChannelTask>>({
    "resources over limit": { resources: Array.from({ length: 65 }, () => "x") },
    "duplicate dependency": { dependencies: ["x", "x"] },
    "fraction revision": { revision: 1.5 },
    "negative count": { assignmentCount: -1 },
    "long identifier": { requestMessageId: "x".repeat(129) },
    "long text": { instruction: "😀".repeat(50_001) },
    "long error": { error: "x".repeat(100_001) },
    "too many ids": { sourceMessageIds: Array.from({ length: 101 }, (_, index) => `s${index}`) },
  }))
    await step(`bad task ${name}`, () =>
      channels.update(channels.get("c1"), { tasks: [work("c1", "bad", "queued", fields)] }, `bad ${name}`),
    );
  await step("failure keeps no row", () => count("projection_channel_tasks"));
  await step("tasks", () =>
    channels.update(
      channels.get("c1"),
      {
        tasks: [
          work("c1", "k3", "running", { error: "half \ud83d" }),
          work("c1", "k1", "queued", { seenDependencies: [], resources: ["host", "ñ"] }),
          work("c1", "k2", "waiting", { dependencies: ["k1", "k3", "k4"], parentTaskId: "k1", ownerAgentId: null }),
          work("c1", "k4", "completed"),
        ],
      },
      "tasks-1",
    ),
  );
  await step("list tasks", () => channels.list("m1").map((item) => [item.activeTasks, item.openTasks]));
  await step("task", () => channels.task("c1", "k3"));
  await step("task missing", () => channels.task("c1", "nope"));
  await step("task other channel", () => channels.task("c2", "k3"));
  await step("all tasks", () => channels.tasks("c1"));
  await step("all tasks empty", () => channels.tasks("c2"));
  await step("tasks in states", () => channels.tasksInStates("c1", ["queued", "running"]).map((task) => task.id));
  await step("tasks in no state", () => channels.tasksInStates("c1", []));
  await step("tasks in unused state", () => channels.tasksInStates("c1", ["paused"]));
  await step("has task", () => [
    channels.hasTaskInState(["waiting"]),
    channels.hasTaskInState(["paused", "failed"]),
    channels.hasTaskInState([]),
  ]);
  await step("assignment without task", () =>
    channels.update(channels.get("c1"), { assignments: [assigned("c1", "x", "nope", "queued")] }, "no-task"),
  );
  await step("assignments", () =>
    channels.update(
      channels.get("c1"),
      {
        assignments: [
          assigned("c1", "g1", "k1", "completed", { deliveryId: "d1", turnId: "t1", pendingOutcome: "café \ud83d" }),
          assigned("c1", "g2", "k3", "running", { deliveryId: "d2", awaitedTaskIds: ["k1"], pendingRevision: 2 }),
          assigned("c1", "g3", "k2", "queued", { agentId: "a2", awaitedTaskIds: ["k1", "k3", "k4"] }),
          assigned("c1", "g4", "k3", "starting", { requestMessageId: null }),
        ],
      },
      "assignments-1",
    ),
  );
  await step("assignment same delivery", () =>
    channels.update(
      channels.get("c1"),
      { assignments: [assigned("c1", "g5", "k1", "queued", { deliveryId: "d1" })] },
      "same-delivery",
    ),
  );
  await step("c2 work", () =>
    channels.update(
      channels.get("c2"),
      {
        tasks: [work("c2", "z1", "running")],
        assignments: [assigned("c2", "h1", "z1", "queued"), assigned("c2", "h2", "z1", "running")],
      },
      "c2-work",
    ),
  );
  connection.prepare("INSERT INTO projection_channel_assignments VALUES ('old', 'c1', 'k4', NULL, ?)").run(
    JSON.stringify({
      ...assigned("c1", "old", "k4", "failed", { agentId: "a5" }),
      requestMessageId: 7,
      resources: [1],
      extra: true,
    }),
  );
  await step("all assignments", () => channels.assignments("c1"));
  await step("all assignments empty", () => channels.assignments("c3"));
  await step("assignment", () => channels.assignment("c1", "g1"));
  await step("assignment missing", () => channels.assignment("c1", "nope"));
  await step("agent assignments", () => channels.agentAssignments("c1", "a1").map((item) => item.id));
  await step("agent assignments old", () => channels.agentAssignments("c1", "a5"));
  await step("assignments in states", () =>
    channels.assignmentsInStates("c1", ["running", "starting", "queued"]).map((item) => item.id),
  );
  await step("assignments in no state", () => channels.assignmentsInStates("c1", []));
  await step("assignment for delivery", () => channels.assignmentForDelivery("d2"));
  await step("assignment for unknown delivery", () => channels.assignmentForDelivery("nope"));
  await step("has assignment", () => [
    channels.hasAssignmentInState(["interrupted"]),
    channels.hasAssignmentInState(["interrupted", "failed"]),
    channels.hasAssignmentInState([]),
    channels.hasAgentAssignmentInState("a2", ["queued"]),
    channels.hasAgentAssignmentInState("a2", ["running"]),
    channels.hasAgentAssignmentInState("a2", []),
  ]);
  await step("agent work", () => channels.agentWork("a1", ["running", "starting", "queued"]));
  await step("agent work other ranking", () =>
    channels.agentWork("a1", ["queued", "running"]).map((item) => item.assignment.id),
  );
  await step("agent work no state", () => channels.agentWork("a1", []));
  await step("seen dependencies", () => channels.withSeenDependencies("c1", channels.tasks("c1")));
  await step("seen dependencies none waiting", () => {
    const tasks = channels.tasksInStates("c1", ["queued"]);
    return channels.withSeenDependencies("c1", tasks) === tasks;
  });
  connection.prepare("INSERT INTO projection_channel_tasks VALUES ('broken', 'c3', '{\"id\":\"broken\"}')").run();
  await step("broken task", () => channels.tasks("c3"));
  connection.prepare("INSERT INTO projection_channel_assignments VALUES ('broken', 'c3', 'broken', NULL, '{}')").run();
  await step("broken assignment", () => channels.assignments("c3"));
  connection.prepare("INSERT INTO projection_channel_messages VALUES ('c3', 'broken', 1, '{\"id\":\"broken\"}')").run();
  await step("broken message", () => channels.messages("c3"));
  await step("broken message in the list", () => channels.list("m1")[2]);
  await step("write over a broken message", () => say("repair", "c3", entry("c3", "broken", "ok")));
  await step("changes after a broken message", () => channels.completedMessageChanges("c3"));
  connection.exec("DELETE FROM projection_channel_assignments WHERE channel_id = 'c3'");
  connection.exec("DELETE FROM projection_channel_tasks WHERE channel_id = 'c3'");

  await step("page", () => channels.page("c1", undefined, 3));
  await step("page before", () => channels.page("c1", 9, 2).messages.map((item) => item.id));
  await step("page all", () => channels.page("c1", 5));
  await step("page without extent", () => channels.pageWithoutExtent("c1", 6, 2));
  await step("page empty channel", () => channels.page("c4"));
  await step("page missing channel", () => channels.page("nope"));
  await step("older extent", () => channels.olderExtent("c1", 10));
  await step("older extent none", () => channels.olderExtent("c1", 1));
  await step("older extent missing", () => channels.olderExtent("nope", 9));

  await step("messages after read", () => channels.messagesAfterRead("c1", "m1", 100));
  await step("mark read", () => channels.markRead("c1", "m1", 10, "r1"));
  await step("mark read again", () => channels.markRead("c1", "m1", 10, "r1"));
  await step("mark read lower", () => channels.markRead("c1", "m1", 4, "r2"));
  await step("mark read over the end", () => channels.markRead("c1", "a1", Number.MAX_SAFE_INTEGER, "r3"));
  await step("mark read used operation", () => channels.markRead("c1", "m1", 12, "r1"));
  await step("mark read fraction", () => channels.markRead("c1", "m2", 2.5, "r4"));
  await step("mark read empty channel", () => channels.markRead("c4", "m1", 1, "r5"));
  await step("mark read missing channel", () => channels.markRead("nope", "m1", 1, "r6"));
  await step("messages after read limit", () => channels.messagesAfterRead("c1", "m1", 3));
  await step("list after read", () => channels.list("m1").map((item) => item.unreadCount));
  await step("read rolled back", () =>
    inTransaction(() => {
      channels.markRead("c1", "m1", 20, "r7");
      return channels.list("m1").map((item) => item.unreadCount);
    }),
  );
  await step("list after read rollback", () => channels.list("m1").map((item) => item.unreadCount));
  await step("adopt same", () => channels.adoptReads("m1", "m1"));
  await step("mark read c2", () => channels.markRead("c2", "m1", 1, "r8"));
  await step("adopt", () => channels.adoptReads("m1", "a1"));
  await step("adopt all", () => channels.adoptReads("m1", "m3"));
  await step("adopt again", () => channels.adoptReads("m1", "m3"));
  await step("reads", () => connection.prepare("SELECT * FROM projection_channel_reads ORDER BY rowid").all());

  await step("capture new", () => channels.captureMessage(channels.get("c1"), entry("c1", 'cap "1"', "uno")));
  for (const text of ["dos", "tres", "cuatro"])
    await step(`capture ${text}`, () =>
      channels.captureMessage(channels.get("c1"), entry("c1", 'cap "1"', text, { message: { status: "streaming" } })),
    );
  await step("capture events", () =>
    connection
      .prepare(
        "SELECT sequence, command_id FROM orchestration_events WHERE command_id LIKE '%capture%' ORDER BY sequence",
      )
      .all(),
  );
  await step("capture receipts", () =>
    connection
      .prepare(
        "SELECT command_id FROM orchestration_command_receipts WHERE command_id LIKE '%capture%' ORDER BY first_sequence",
      )
      .all(),
  );
  await step("capture rolled back", () =>
    inTransaction(() => channels.captureMessage(channels.get("c1"), entry("c1", 'cap "1"', "cinco"))),
  );
  await step("captured", () => channels.message("c1", 'cap "1"'));
  for (let index = 0; index < 3; index++)
    await step(`channel only change ${index}`, () =>
      channels.update({ ...channels.get("c2"), title: `Title ${index}` }, {}, `title-${index}`),
    );

  const target = (id: string): ChannelMessage => {
    const found = channels.message("c1", id);
    if (!found) throw new Error(`No message ${id}`);
    return found;
  };
  await step("delete message", () => channels.deleteMessage(channels.get("c1"), target("t-0")));
  await step("deleted message", () => channels.message("c1", "t-0"));
  await step("deleted message by id", () => channels.messagesById("c1", ["t-0", "t-1"]).map((item) => item.id));
  await step("write a deleted message", () => say("back", "c1", entry("c1", "t-0", "back")));
  await step("write a deleted message as deleted", () =>
    say("back-deleted", "c1", { ...entry("c1", "t-0", "again"), ...{ deleted: true } }),
  );
  await step("deleted row", () =>
    connection.prepare("SELECT message_json FROM projection_channel_messages WHERE message_id = 't-0'").get(),
  );
  await step("delete half emoji message", () => channels.deleteMessage(channels.get("c1"), target("t-5")));
  await step("delete quoted message", () => channels.deleteMessage(channels.get("c1"), target('cap "1"')));
  await step("delete unknown message", () => channels.deleteMessage(channels.get("c1"), entry("c1", "new", "secret")));
  await step("delete attachment message", () => channels.deleteMessage(channels.get("c1"), target("attachment")));
  await step("changes after delete", () => channels.completedMessageChanges("c1"));
  await step("reset marker", () =>
    say(
      "marker",
      "c1",
      entry("c1", "context-reset-1", "Cleared", {
        message: { author: "system", source: "system", itemType: "context-reset" },
      }),
    ),
  );
  await step("reset sequence", () => channels.contextResetSequence("c1"));
  await step("reset sequence none", () => channels.contextResetSequence("c2"));

  await step("execution threads", () => unordered(channels.executionThreads()));
  await step("context threads", () => channels.contextThreads("c1"));
  await step("contexts", () => channels.contexts("c1"));
  await step("contexts empty", () => channels.contexts("c4"));
  await step("threads for agent", () => channels.contextThreadsForAgent("a1"));
  await step("threads for unknown agent", () => channels.contextThreadsForAgent("nope"));
  await step("all threads", () => unordered(channels.allContextThreads()));
  await step("channel for thread", () => channels.channelForThread(context.threadId));
  await step("channel for unknown thread", () => channels.channelForThread("nope"));
  await step("list threads", () => channels.list("m1").map((item) => item.threads));
  await step("accept for reset", () => channels.acceptContext("c1", "a1", "s2", 8, 1));
  await step("accept for reset c2", () => channels.acceptContext("c2", "a1", "s2", 2, 0));
  await step("reset session", () => channels.resetContextsForSession("s2"));
  await step("reset session again", () => channels.resetContextsForSession("s2"));
  await step("context after reset", () => [channels.context("c1", "a1"), channels.context("c2", "a1")]);

  const attach = connection.prepare(
    "INSERT INTO projection_attachments VALUES (?, 'thread-message', ?, 'n', 'p', '{}', 'x', 1)",
  );
  const threadEvent = connection.prepare(
    `INSERT INTO orchestration_events(event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json)
     VALUES (?, ?, ?, ?, 'x', '2026-01-01T00:00:00.000Z', ?)`,
  );
  const receipt = connection.prepare(
    "INSERT INTO orchestration_command_receipts VALUES (?, '2026-01-01T00:00:00.000Z', 0, 0, 'null')",
  );
  const thread = channels.contextThreads("c1")[1] ?? "";
  await step("thread records", () => {
    attach.run("at-1", `${thread}:m1`);
    attach.run("at-2", "other:m1");
    attach.run("at-3", `${context.threadId}:m1`);
    for (const [index, [type, id, payload]] of [
      ["thread", thread, {}],
      ["thread", context.threadId, {}],
      ["channel-routine", "q1", { ownerId: "c1" }],
      ["channel-routine", "q-gone", { ownerId: "c1" }],
      ["channel-routine", "q-other", { ownerId: "c2" }],
      ["channel-routine-run", "q1", { ownerId: "c1" }],
      ["channel-memory", "y1", {}],
    ].entries()) {
      threadEvent.run(`e-${index}`, `extra-${index}`, String(type), String(id), JSON.stringify(payload));
      receipt.run(`extra-${index}`);
    }
  });
  await step("clear agent contexts", () => channels.clearAgentContexts("a2"));
  await step("clear agent contexts none", () => channels.clearAgentContexts("nope"));
  await step("contexts after clear", () => channels.contexts("c1"));

  await step("change folders", () =>
    channels.update({ ...channels.get("c2"), folders: ["/work/dos", "/work/cuatro"] }, {}, "folders-1"),
  );
  await step("same folders", () => channels.update(channels.get("c2"), {}, "folders-2"));
  await step("folders of c1", () =>
    channels.update(
      { ...channels.get("c1"), folders: ["/work/dos", "/x"], members: [{ agentId: "a1" }] },
      {},
      "folders-3",
    ),
  );
  await step("folders after change", () => [channels.memberFolders("a1"), channels.memberFolders("a2")]);
  await step("folders rolled back", () =>
    inTransaction(() => {
      channels.update({ ...channels.get("c1"), folders: [] }, {}, "folders-4");
      return channels.memberFolders("a1");
    }),
  );
  await step("folders after rollback", () => channels.memberFolders("a1"));
  await step("archive c2", () => channels.update({ ...channels.get("c2"), archived: true }, {}, "archive"));
  await step("folders after archive", () => [channels.memberFolders("a1"), channels.memberFolders("a2")]);
  await step("archived ids", () => channels.archivedIds());
  await step("agent work without archived", () =>
    channels.agentWork("a1", ["queued", "running"]).map((x) => x.channel.id),
  );
  await step("folder change calls", () => folderChanges.splice(0));

  const legacy = (id: string, json: string) =>
    connection.prepare("INSERT INTO projection_channels VALUES (?, ?)").run(id, json);
  const saved = { id: "l1", name: "Old", archived: false, revision: 4, createdAt: at(0) };
  legacy(
    "l1",
    JSON.stringify({
      ...saved,
      purpose: "Do the work",
      members: [{ agentId: "a1" }, { agentId: "a2" }],
      leadAgentId: "gone",
      icon: { name: "Bad Icon", hue: 3 },
      browser: { kind: "member", agentId: "a7" },
    }),
  );
  await step("legacy channel", () => channels.get("l1"));
  await step("legacy context", () => channels.context("l1", "a1"));
  await step("legacy message", () => say("legacy", "l1", entry("l1", "lm", "hi")));
  await step("legacy read", () => channels.markRead("l1", "m1", 1, "legacy"));
  await step("legacy in the list", () => channels.list("m1").find((item) => item.id === "l1"));
  for (const [name, value] of Object.entries<object>({
    empty: {},
    "blank name": { ...channels.get("c1"), name: " \u00a0" },
    "long title": { ...channels.get("c1"), title: "x".repeat(121) },
    "same member": { ...channels.get("c1"), members: [{ agentId: "a1" }, { agentId: "a1" }] },
    "bad folder": { ...channels.get("c1"), folders: [""] },
    "bad revision": { ...channels.get("c1"), revision: -1 },
    "bad browser": { ...channels.get("c1"), browser: { kind: "none", more: 1 }, icon: null, leadAgentId: null },
  })) {
    legacy("bad", JSON.stringify(value));
    await step(`stored channel ${name}`, () => channels.get("bad"));
    connection.exec("DELETE FROM projection_channels WHERE channel_id = 'bad'");
  }

  await step("rebuild", () => channels.rebuild("c2"));
  await step("rebuild calls", () => folderChanges.splice(0));
  await step("rebuilt", () => [channels.page("c2"), channels.assignments("c2"), channels.contexts("c2")]);
  await step("rebuild missing", () => channels.rebuild("nope"));
  threadEvent.run("e-bad", "extra-bad", "channel", "c4", "{}");
  await step("rebuild unknown event", () => channels.rebuild("c4"));
  await step("rebuild failure keeps rows", () => channels.get("c4"));
  connection.exec("DELETE FROM orchestration_events WHERE event_id = 'e-bad'");

  await step("delete history empty", () => channels.deleteHistory(channels.get("c4")));
  await step("summary before delete history", () =>
    channels.saveSummary("c1", { version: 9, throughSequence: 12, text: "Secreto" }),
  );
  await step("delete history", () => channels.deleteHistory(channels.get("c1")));
  await step("history after delete", () => [channels.messages("c1"), channels.summary("c1"), channels.get("c1")]);
  await step("list after delete history", () => channels.list("m9"));
  await step("deleted texts in events", () =>
    connection
      .prepare(
        "SELECT sequence FROM orchestration_events WHERE instr(payload_json, 'Secreto') OR instr(payload_json, '東京')",
      )
      .all(),
  );
  await step("half emoji text in events", () =>
    connection.prepare("SELECT sequence FROM orchestration_events WHERE instr(payload_json, 'half ')").all(),
  );
  await step("delete history again", () => channels.deleteHistory(channels.get("c1")));
  await step("new message after delete history", () => say("after", "c1", entry("c1", "after", "nuevo")));

  await step("channel records", () => {
    connection.exec(`
      INSERT INTO projection_channel_memories VALUES ('y1', 'c1', 'Té', 'té', 'manual', NULL, 'x', 'x', 1);
      INSERT INTO projection_channel_routines(routine_id, channel_id, name, instruction, active, timezone, created_at,
        updated_at, last_event_sequence)
        VALUES ('q1', 'c1', 'n', 'i', 1, 'UTC', 'x', 'x', 1), ('q-other', 'c2', 'n', 'i', 1, 'UTC', 'x', 'x', 1);
      INSERT INTO projection_channel_routine_triggers VALUES ('v1', 'q1', '{}', 'x', 'x', 'x', 1),
        ('v2', 'q-other', '{}', 'x', 'x', 'x', 1);
      INSERT INTO projection_channel_routine_webhooks VALUES ('q1', 'route-1', NULL, '[]', 's', NULL, 'x', 'x', 1),
        ('q-other', 'route-2', NULL, '[]', 's', NULL, 'x', 'x', 1);
      INSERT INTO projection_channel_routine_runs(run_id, routine_id, channel_id, run_kind, scheduled_for, routine_name,
        instruction, status, created_at, updated_at, last_event_sequence)
        VALUES ('w1', 'q1', 'c1', 'manual', 'x', 'n', 'i', 'queued', 'x', 'x', 1);
      INSERT INTO projection_webhook_receipts(receipt_id, owner_kind, routine_id, delivery_id, event_type, status, reason,
        run_id, received_at) VALUES ('p1', 'channel', 'q1', 'd', 'e', 'ignored', NULL, NULL, 'x'),
        ('p2', 'agent', 'q1', 'd', 'e', 'ignored', NULL, NULL, 'x');
    `);
  });
  await step("delete rolled back", () =>
    inTransaction(() => {
      channels.delete("c1", "gone");
      return channels.ids();
    }),
  );
  await step("ids after delete rollback", () => channels.ids());
  await step("list after delete rollback", () => channels.list("m1"));
  folderChanges.splice(0);
  await step("delete", () => channels.delete("c1", "gone"));
  await step("delete again", () => channels.delete("c1", "gone"));
  await step("delete c4", () => channels.delete("c4"));
  await step("delete folder calls", () => folderChanges.splice(0));
  await step("ids after delete", () => channels.ids());
  await step("folders after delete", () => channels.memberFolders("a1"));
  await step("get deleted", () => channels.get("c1"));
  await step("same id after delete", () =>
    channels.update(channels.create("c1", { ...draft, browser: { kind: "none" } }), {}, "create-c1"),
  );
  folderChanges.splice(0);
  const withFolder = (id: string) => ({ ...channels.create(id, draft), folders: ["/refused"] });
  await step("failed commit still reports the folders", () =>
    channels.update(withFolder("v0"), { assignments: [assigned("v0", "x", "nope", "queued")] }, "failed-folders"),
  );
  await step("folder calls of the failed commit", () => folderChanges.splice(0));
  await step("folder error stops the commit", () => refusing.update(withFolder("v0"), {}, "refused"));
  await step("nothing of the refused commit is saved", () => [
    channels.exists("v0"),
    channels.memberFolders("a1"),
    count("orchestration_command_receipts"),
    connection.isTransaction,
  ]);
  await step("refused commit with another store", () => channels.update(withFolder("v0"), {}, "refused"));
  await step("folder error stops the delete", () => refusing.delete("v0", "refused-delete"));
  await step("folder error stops the rebuild", () => refusing.rebuild("v0"));
  await step("channel after the refused delete", () => [channels.get("v0"), channels.memberFolders("a1")]);
  await step("folder calls after the refused commit", () => folderChanges.splice(0));
  await step("page with a negative limit on an empty channel", () => channels.page("v0", undefined, -1));

  await step("checked channel", () => channels.update(channels.create("v1", draft), {}, "create-v1"));
  const store = connection.prepare("INSERT OR REPLACE INTO projection_channel_messages VALUES ('v1', 'm', 1, ?)");
  const event = connection.prepare(
    "UPDATE orchestration_events SET payload_json = json_set(payload_json, '$.messages', json_array(json(?))) WHERE command_id = 'channels:create-v1'",
  );
  for (const [name, fields] of Object.entries(CONTRACT_FIELDS)) {
    const plain = entry("v1", "m", "Secreto", { sequence: 1 });
    const json = JSON.stringify({ ...plain, message: { ...plain.message, ...fields } });
    store.run(json);
    await step(`stored ${name}: read`, () => channels.messages("v1").length);
    await step(`stored ${name}: list`, () => channels.list("m1").find((item) => item.id === "v1")?.lastMessage);
    await step(`stored ${name}: same content`, () => {
      connection
        .prepare(
          "INSERT OR REPLACE INTO projection_channel_summaries(channel_id, version, through_sequence, text) VALUES ('v1', 1, 1, ?)",
        )
        .run(name);
      const before = channels.completedMessageChanges("v1");
      say(`same ${name}`, "v1", plain);
      return [channels.completedMessageChanges("v1") - before, channels.summary("v1").text];
    });
    store.run(json);
    await step(`stored ${name}: delete history`, () => channels.deleteHistory(channels.get("v1")));
    await step(`stored ${name}: row`, () =>
      connection.prepare("SELECT message_json FROM projection_channel_messages WHERE channel_id = 'v1'").get(),
    );
    await step(`stored ${name}: rebuild`, () => {
      connection.exec(
        "DELETE FROM orchestration_events WHERE aggregate_id = 'v1' AND command_id <> 'channels:create-v1'",
      );
      event.run(json);
      channels.rebuild("v1");
      return connection.prepare("SELECT message_json FROM projection_channel_messages WHERE channel_id = 'v1'").get();
    });
  }
  await step("newest message", () => {
    connection.exec("DELETE FROM projection_channel_messages WHERE channel_id = 'v1'");
    say("newest-1", "v1", entry("v1", "n1", "uno"), entry("v1", "n2", "dos"), entry("v1", "n3", "tres"));
  });
  for (const limit of [-3, -2, -1, 0, 1, 1.5, 3])
    await step(`page limit ${limit}`, () => {
      const page = channels.page("v1", undefined, limit);
      return [page.messages.map((item) => item.id), page.olderCursor, page.olderCount, page.throughSequence];
    });
  connection.exec(
    "UPDATE projection_channel_messages SET message_json = json_set(message_json, '$.message.reaction', 'thumbs') WHERE message_id = 'n3'",
  );
  await step("page before a broken newest message", () => channels.page("v1", 3));
  await step("list at the end", () => channels.list("m1"));
  const outside = new DatabaseSync(database.path);
  await step("change from another connection", () => {
    const before = channels.list("m3").map((item) => item.unreadCount);
    outside.exec("DELETE FROM projection_channel_reads WHERE channel_id = 'c2' AND member_id = 'm3'");
    outside.exec("UPDATE projection_channel_tasks SET task_json = json_set(task_json, '$.state', 'failed')");
    return [before, channels.list("m3").map((item) => [item.unreadCount, item.activeTasks])];
  });
  outside.close();
  await step("failure leaves no open transaction", () => connection.isTransaction);
};
