import { resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { AgentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { MailboxProjectionChanges, MailboxProjectionState } from "../../src/backend/database/mailbox-projection";
import { OpenBotDatabase } from "../../src/backend/openbot-database";
import type { Scenario } from "./recorder";

export interface Stores {
  readonly run: <Value>(effect: Effect.Effect<Value, Error>) => Promise<Value>;
  readonly withProcesses: () => OpenBotDatabase;
}

const program = (name: string) =>
  resolve(import.meta.dirname, "../../native/target/release", process.platform === "win32" ? `${name}.exe` : name);

export const stores = (database: OpenBotDatabase): Stores => ({
  run: Effect.runPromise,
  withProcesses: () =>
    new OpenBotDatabase(
      database.userDataPath,
      undefined,
      undefined,
      undefined,
      program("openbot-provider-sessions"),
      program("openbot-conversation-writer"),
    ),
});

const TIME = Date.parse("2026-01-02T03:04:05.000Z");
const at = (seconds: number) => new Date(TIME + seconds * 1_000).toISOString();
const TEXT = "Última revisión 🚀 a\u2028b\u2029c 東京 \u0000 \\ \"q\" 'x' </script>\n\t";

const agentOf = (id: string, extra: Partial<AgentSummary> = {}): AgentSummary => ({
  id,
  provider: "codex",
  name: `Name ${id} é🚀`,
  title: "Coordinator",
  description: TEXT,
  notifications: true,
  model: "gpt-5.6-luna",
  reasoningEffort: "medium",
  threadId: `thread-${id}`,
  workspacePath: "/w",
  preview: "",
  updatedAt: at(0),
  avatarSeed: id,
  avatarHue: null,
  avatarUrl: null,
  ...extra,
});

const messageOf = (id: string, second: number, extra: Partial<ConversationMessage> = {}): ConversationMessage => ({
  id,
  author: "assistant",
  text: `Text ${id}`,
  createdAt: at(second),
  status: "completed",
  ...extra,
});

const fileOf = (id: string, name = `${id}.txt`) => ({
  id,
  name,
  size: 12,
  mimeType: "text/plain",
  kind: "file" as const,
  previewKind: "none" as const,
  previewUrl: null,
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

const letter = (
  id: string,
  second: number,
  files: string[] = [],
  extra: Partial<MailboxProjectionState["messages"][number]> = {},
): MailboxProjectionState["messages"][number] => ({
  id,
  sender: { kind: "agent", agentId: "a1" },
  text: `Letter ${id} ${TEXT}`,
  replyToMessageId: null,
  createdAt: at(second),
  attachments: files.map((file) => ({ id: file, name: `${file}.txt`, path: `/files/${file}` })),
  ...extra,
});

const delivery = (id: string, messageId: string, status = "queued"): MailboxProjectionState["deliveries"][number] => ({
  id,
  messageId,
  recipientAgentId: "a2",
  status,
  turnId: status === "running" ? `turn-${id}` : null,
  error: status === "failed" ? TEXT : null,
  createdAt: at(1),
});

const changesOf = (extra: Partial<MailboxProjectionChanges> = {}): MailboxProjectionChanges => ({
  messageIds: new Set(),
  deliveryIds: new Set(),
  draftIds: new Set(),
  generatedAttachmentIds: new Set(),
  reactionKeys: new Set(),
  idempotencyUpserts: new Map(),
  idempotencyDeletes: new Set(),
  ...extra,
});

const reactionKey = (agentId: string, messageId: string, kind: string, actorId = "") =>
  JSON.stringify([agentId, messageId, kind, actorId]);

export const scenario: Scenario<Stores> = async (context) => {
  await roster(context);
  await snapshots(context);
  await appends(context);
  await changes(context);
  await streams(context);
  await providerHistory(context);
  await sessions(context);
  await mailbox(context);
  await replay(context);
  await deletions(context);
  await unusualText(context);
  await unusualMessages(context);
  await unusualDates(context);
  await movedTimes(context);
  await replayedMessages(context);
  await lockedDatabase(context);
};

type Part = Scenario<Stores>;
type Changes = Parameters<OpenBotDatabase["persistConversationChanges"]>[0];

const list = (database: OpenBotDatabase, sql: string, ...values: string[]) =>
  database.connection.prepare(sql).all(...values);
const ordered = (database: OpenBotDatabase, threadId: string) =>
  list(
    database,
    `SELECT message_id, turn_id, created_at, ordinal, group_start, group_first, group_id, turn_rank, last_event_sequence
     FROM projection_thread_messages WHERE thread_id = ? ORDER BY ordinal, message_id`,
    threadId,
  );
const stored = (database: OpenBotDatabase, threadId: string, messageId: string) =>
  list(
    database,
    "SELECT message_json FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
    threadId,
    messageId,
  );
const newest = (database: OpenBotDatabase, threadId: string) =>
  list(
    database,
    `SELECT event_type, command_id, occurred_at, payload_json FROM orchestration_events
     WHERE aggregate_type = 'thread' AND aggregate_id = ? ORDER BY sequence DESC LIMIT 1`,
    threadId,
  );
const attached = (database: OpenBotDatabase) =>
  list(database, "SELECT * FROM projection_attachments ORDER BY attachment_id");

const rollback = (database: OpenBotDatabase, work: () => void) => {
  const { connection } = database;
  connection.exec("BEGIN IMMEDIATE");
  work();
  connection.exec("ROLLBACK");
  return connection.isTransaction;
};

const roster: Part = async ({ database, step, stores }) => {
  const a1 = agentOf("a1");
  const a2 = agentOf("a2", { provider: "claude", model: "claude-opus", updatedAt: null });
  const a3 = agentOf("a3", { threadId: null });
  await step("agents empty", () => database.listAgents());
  await step("latest roster empty", () => database.latestRosterAgents());
  await step("unclaimed empty", () => database.unclaimedThreads());
  await step("replace agents", () => database.replaceAgents("agents-1", [a1, a2, a3], "agents.imported"));
  await step("replace agents again", () => database.replaceAgents("agents-1", [], "agents.imported"));
  await step("agents", () => database.listAgents());
  await step("replace same", () => database.replaceAgents("agents-2", [a1, a2, a3], "agents.updated"));
  await step("replace order", () => database.replaceAgents("agents-3", [a2, a1, a3], "agents.updated"));
  await step("replace with model change", () =>
    database.replaceAgents(
      "agents-4",
      [{ ...a2, name: "Dos", model: "claude-sonnet" }, a1, a3, agentOf("a4")],
      "agent.model-changed",
      {
        initiatingAgentId: "a1",
        targetAgentId: "a2",
        previous: { provider: "claude", model: "claude-opus", reasoningEffort: "medium" },
        next: { provider: "claude", model: "claude-sonnet", reasoningEffort: "medium" },
      },
    ),
  );
  await step("model change event", () =>
    list(database, "SELECT payload_json FROM orchestration_events WHERE command_id = 'agents-4'"),
  );
  await step("threads after rename", () => list(database, "SELECT * FROM projection_threads ORDER BY thread_id"));
  await step("replace drops one", () => database.replaceAgents("agents-5", [a1, a2, a3], "agents.updated"));
  await step("unclaimed", () => database.unclaimedThreads());
  await step("duplicate ids", () => database.replaceAgents("agents-6", [a1, a2, a1], "agents.updated"));
  await step("agents after failure", () => database.listAgents().map(({ id }) => id));
  await step("moved thread", () =>
    database.replaceAgents("agents-7", [a1, a2, { ...a3, threadId: "thread-a4" }], "agents.updated"),
  );
  await step("latest roster", () => database.latestRosterAgents());
  await step("agent events", () =>
    list(database, "SELECT command_id, event_type FROM orchestration_events WHERE aggregate_type = 'agents'"),
  );
  await step("agent receipts", () =>
    list(database, "SELECT command_id, result_json FROM orchestration_command_receipts"),
  );
  await step("async roster", () => stores.run(database.replaceAgentsAsync("agents-8", [a1, a2, a3], "agents.updated")));
  await step("nested rollback", () =>
    rollback(database, () => database.replaceAgents("agents-9", [], "agents.updated")),
  );
  await step("agents kept", () => database.listAgents().length);
};

const snapshots: Part = async ({ database, step, stores }) => {
  const snapshot = (messages: ConversationMessage[], extra: Partial<ConversationSnapshot> = {}) => ({
    agentId: "a1",
    threadId: "thread-a1",
    revision: 7,
    activeTurnId: null,
    messages,
    ...extra,
  });
  const user = messageOf("s1", 1, {
    author: "user",
    turnId: "t1",
    text: TEXT,
    attachments: [fileOf("f1"), fileOf("f2")],
  });
  const thought = messageOf("s2", 2, { turnId: "t1", itemType: "commentary" });
  const agentMessage = messageOf("s3", 3, {
    author: "agent",
    senderAgentId: "a2",
    source: "agent",
    exchange: {
      direction: "incoming",
      messageId: "m1",
      senderAgentId: "a2",
      recipientAgentIds: ["a1"],
      replyToMessageId: null,
      deliveries: [],
    },
  });
  const answer = messageOf("s4", 4, { turnId: "t1" });
  const steered = messageOf("s5", 5, { author: "user", turnId: "t1", steered: true });
  await step("snapshot without thread", () => database.persistConversation(snapshot([user], { threadId: null }), "x"));
  await step("snapshot unknown agent", () =>
    database.persistConversation(snapshot([user], { agentId: "nobody" }), "conversation.snapshot"),
  );
  await step("snapshot", () =>
    database.persistConversation(
      snapshot([answer, user, thought, agentMessage, steered], { activeTurnId: "t1" }),
      "conversation.snapshot",
      { note: TEXT },
      "snapshot-1",
    ),
  );
  await step("snapshot rows", () => ordered(database, "thread-a1"));
  await step("snapshot event", () => newest(database, "thread-a1"));
  await step("snapshot repeated", () =>
    database.persistConversation(snapshot([]), "conversation.snapshot", {}, "snapshot-1"),
  );
  await step("snapshot without detail", () =>
    database.persistConversation(snapshot([user, thought, answer], { activeTurnId: "" }), "conversation.snapshot"),
  );
  await step("snapshot prunes", () => newest(database, "thread-a1").length);
  await step("snapshot turn end", () =>
    database.persistConversation(snapshot([user, answer]), "turn.completed", { turnId: "t1", status: "failed" }),
  );
  await step("snapshot turn end without status", () =>
    database.persistConversation(snapshot([user, answer]), "turn.completed", { turnId: "t1" }),
  );
  await step("snapshot restart", () =>
    database.persistConversation(snapshot([user, answer], { activeTurnId: "t2" }), "turn.interrupted-by-restart", {
      turnId: "t1",
    }),
  );
  await step("snapshot reopened turn", () =>
    database.persistConversation(snapshot([user, answer], { activeTurnId: "t1" }), "conversation.snapshot", null),
  );
  await step("turns", () => list(database, "SELECT * FROM projection_turns ORDER BY turn_id"));
  await step("snapshot moves attachments", () =>
    database.persistConversation(
      snapshot([{ ...user, attachments: [fileOf("f2", "renamed.txt"), fileOf("f3")] }, answer]),
      "conversation.snapshot",
      [1, "two"],
    ),
  );
  await step("attachments", () => attached(database));
  await step("async snapshot", () =>
    stores.run(database.persistConversationAsync(snapshot([user, thought, answer]), "conversation.snapshot")),
  );
  await step("async snapshot without thread", () =>
    stores.run(database.persistConversationAsync(snapshot([user], { threadId: null }), "conversation.snapshot")),
  );
  await step(
    "large snapshot",
    () =>
      database.persistConversation(
        snapshot(
          Array.from({ length: 300 }, (_, index) =>
            messageOf(`big-${index}`, 1_000 - (index % 7) * 10, {
              turnId: `turn-${index % 11}`,
              text: "x".repeat(index),
            }),
          ),
          { agentId: "a2", threadId: "thread-a2" },
        ),
        "conversation.snapshot",
      ).messages.length,
  );
  await step("large order", () =>
    list(
      database,
      `SELECT message_id FROM projection_thread_messages WHERE thread_id = 'thread-a2'
       ORDER BY group_start, group_first, group_id, turn_rank, created_at, ordinal, message_id`,
    ).map((row) => Object.values(Object(row))[0]),
  );
  await step("small snapshot over large", () =>
    database.persistConversation(
      snapshot([messageOf("only", 1)], { agentId: "a2", threadId: "thread-a2" }),
      "conversation.snapshot",
    ),
  );
  await step("snapshot nested rollback", () =>
    rollback(database, () => database.persistConversation(snapshot([]), "conversation.snapshot")),
  );
  await step("snapshot rows kept", () => ordered(database, "thread-a1"));
};

const appends: Part = async ({ database, step, stores }) => {
  const append = (message: ConversationMessage, extra: DynamicRecord = {}) =>
    database.appendConversationMessage({
      agentId: "a1",
      threadId: "thread-a1",
      activeTurnId: null,
      message,
      eventType: "conversation.message-appended",
      ...extra,
    });
  await step("append", () =>
    append(messageOf("p1", 10, { turnId: "t3", attachments: [fileOf("f9")] }), { detail: { a: 1.5 } }),
  );
  await step("append event", () => newest(database, "thread-a1"));
  await step("append command", () => append(messageOf("p2", 9), { commandId: "append-1", activeTurnId: "t3" }));
  await step("append command again", () => append(messageOf("p2b", 9), { commandId: "append-1" }));
  await step("append duplicate message", () => append(messageOf("p1", 11)));
  await step("append wrong thread", () => append(messageOf("p3", 11), { threadId: "thread-a2" }));
  await step("append unknown agent", () => append(messageOf("p3", 11), { agentId: "nobody" }));
  await step("append bad time", () => append(messageOf("p4", 11, { createdAt: "not a time" })));
  await step("append async", () =>
    stores.run(
      database.appendConversationMessageAsync({
        agentId: "a1",
        threadId: "thread-a1",
        activeTurnId: "t3",
        message: messageOf("p5", 12, { author: "user", turnId: "t3" }),
        eventType: "conversation.message-appended",
      }),
    ),
  );
  await step("append rows", () => ordered(database, "thread-a1"));
};

const changes: Part = async ({ database, step, stores }) => {
  const input = (changedMessages: ConversationMessage[], extra: Partial<Changes> = {}): Changes => ({
    agentId: "a1",
    threadId: "thread-a1",
    activeTurnId: null,
    changedMessages,
    eventType: "conversation.snapshot-updated",
    ...extra,
  });
  const change = (...values: Parameters<typeof input>) => database.persistConversationChanges(input(...values));
  await step("changes none", () => change([]));
  await step("changes", () =>
    change([
      messageOf("c1", 20, { author: "user", turnId: "t4", delivery: { id: "d1", status: "queued", position: 2 } }),
      messageOf("c2", 21, { turnId: "t4", status: "streaming" }),
      messageOf("c3", 19),
    ]),
  );
  await step("changes supersede", () =>
    change([
      messageOf("c1", 22, { author: "user", delivery: { id: "d1", status: "running", position: null } }),
      messageOf("c2", 25, { turnId: "t4b", text: "more" }),
      messageOf("c3", 19),
    ]),
  );
  await step("merged queued message", () => stored(database, "thread-a1", "c1"));
  await step("merged live message", () => stored(database, "thread-a1", "c2"));
  await step("changes other turn keeps", () => change([messageOf("c2", 25)], { activeTurnId: "t4" }));
  await step("changes narrower keeps", () => change([messageOf("c3", 19)], { activeTurnId: "t4" }));
  await step("changes generated command", () =>
    change([messageOf("c3", 19), messageOf("c2", 25)], {
      activeTurnId: "t4",
      commandId: "conversation:conversation.snapshot-updated:0A1B2C3D-0000-4000-8000-000000000001",
    }),
  );
  await step("changes after upper case command", () =>
    change([messageOf("c3", 19), messageOf("c2", 25)], { activeTurnId: "t4" }),
  );
  await step("changes superseded", () =>
    change([messageOf("c3", 19, { text: "newer" }), messageOf("c2", 25), messageOf("c0", 18)], { activeTurnId: "t4" }),
  );
  await step("changes named command", () =>
    change([messageOf("c4", 26)], { commandId: "change-1", detail: { turnId: "t4" } }),
  );
  await step("changes named command again", () => change([messageOf("c5", 26)], { commandId: "change-1" }));
  await step("changes events", () =>
    list(
      database,
      `SELECT sequence, command_id, payload_json FROM orchestration_events
       WHERE event_type = 'conversation.snapshot-updated' ORDER BY sequence`,
    ),
  );
  await step("changes activities", () =>
    list(
      database,
      "SELECT activity_id, turn_id FROM projection_thread_activities WHERE activity_type = 'conversation.snapshot-updated'",
    ),
  );
  await step("changes removed", () => change([messageOf("c4", 26)], { removedMessageIds: ["c3", "c3", "missing"] }));
  await step("changes turn end", () =>
    change([messageOf("c2", 25, { status: "completed" })], {
      eventType: "turn.completed",
      detail: { turnId: "t4", status: "completed" },
    }),
  );
  await step("changes restart", () =>
    change([], { eventType: "turn.interrupted-by-restart", activeTurnId: "t9", detail: { turnId: "t3" } }),
  );
  await step("changes turns", () => list(database, "SELECT * FROM projection_turns ORDER BY turn_id"));
  await step("changes unknown agent", () => change([messageOf("c6", 27)], { agentId: "nobody" }));
  await step("changes wrong agent", () => change([messageOf("c6", 27)], { agentId: "a2" }));
  await step("changes unknown thread", () => change([messageOf("c6", 27)], { threadId: "thread-none" }));
  await step("changes attachments", () => change([messageOf("c7", 28, { attachments: [fileOf("g1"), fileOf("g2")] })]));
  await step("changes fewer attachments", () => change([messageOf("c7", 28, { attachments: [fileOf("g2")] })]));
  await step("changes trace and times", () =>
    change([
      messageOf("c8", 29, {
        imageGeneration: { resolution: "1024x768", aspectRatio: "landscape", prompt: "uno" },
        trace: { startedAt: at(1), endedAt: null, steps: [], costUsd: 0.1234567890123 },
      }),
    ]),
  );
  database.connection
    .prepare(
      `INSERT INTO projection_thread_reads (thread_id, member_id, through_message_id, updated_at)
       VALUES ('thread-a1', 'person', 'c7', ?), ('thread-a1', 'other', 'c8', ?)`,
    )
    .run(at(1), at(1));
  database.connection
    .prepare(
      `INSERT INTO projection_thread_read_baselines (thread_id, through_message_id, initialized_at)
       VALUES ('thread-a1', 'c7', ?)`,
    )
    .run(at(1));
  await step("pin", () => database.pinThreadMessage("thread-a1", "c7", at(40), { kind: "agent", agentId: "a2" }));
  await step("changes delete", () =>
    change([messageOf("c7", 28), messageOf("c9", 30)], {
      deletedMessageIds: ["c7", 'quo"te', "c7"],
      removedMessageIds: ["c4"],
    }),
  );
  await step("reads after delete", () => list(database, "SELECT * FROM projection_thread_reads ORDER BY member_id"));
  await step("baseline after delete", () => list(database, "SELECT * FROM projection_thread_read_baselines"));
  await step("pins after delete", () => database.pinnedThreadMessageCount("thread-a1"));
  await step("deleted ids", () => database.deletedConversationMessageIds("thread-a1"));
  await step("scrubbed events", () =>
    list(
      database,
      "SELECT payload_json FROM orchestration_events WHERE aggregate_id = 'thread-a1' AND instr(payload_json, 'c7') > 0",
    ),
  );
  await step("change deleted again", () => change([messageOf("c7", 28)]));
  await step("append deleted", () =>
    database.appendConversationMessage({
      agentId: "a1",
      threadId: "thread-a1",
      activeTurnId: null,
      message: messageOf("c7", 28),
      eventType: "conversation.message-appended",
    }),
  );
  await step("snapshot with deleted", () =>
    database.persistConversation(
      {
        agentId: "a1",
        threadId: "thread-a1",
        revision: 1,
        activeTurnId: null,
        messages: [messageOf("c2", 25, { turnId: "t4" }), messageOf("c7", 28), messageOf("c9", 30)],
      },
      "conversation.snapshot",
    ),
  );
  const shown = messageOf("c2", 25, { turnId: "t4", delivery: { id: "d", status: "queued", position: 1 } });
  await step("changed messages", () => {
    const written = [
      messageOf("c9", 30),
      messageOf("c9", 30, { text: "other" }),
      messageOf("c7", 28),
      messageOf("new", 31),
      { ...shown, delivery: { id: "d", status: "queued" as const, position: 4 } },
    ];
    return database
      .changedConversationMessages("thread-a1", written, new Map([["c2", shown]]))
      .map((message) => [written.indexOf(message), message]);
  });
  await step("changed messages none", () => database.changedConversationMessages("thread-a1", []));
  await step("changed messages stored", () => database.changedConversationMessages("thread-a1", [messageOf("c9", 30)]));
  database.connection
    .prepare(
      `UPDATE projection_thread_messages SET message_json = json_object('id', 'c9', 'author', 'agent', 'text', 'old',
       'createdAt', created_at, 'status', 'completed', 'senderBotId', 'a2', 'replyToMessageId', '') WHERE message_id = 'c9'`,
    )
    .run();
  await step("changed legacy message", () =>
    database.changedConversationMessages("thread-a1", [
      messageOf("c9", 30, { author: "agent", text: "old", senderAgentId: "a2", replyToMessageId: null }),
    ]),
  );
  await step("change over legacy message", () => change([messageOf("c9", 31, { author: "agent", text: "new" })]));
  await step("legacy message merged", () => stored(database, "thread-a1", "c9"));
  database.connection
    .prepare(`UPDATE projection_thread_messages SET message_json = '{"id":"c9","text":3}' WHERE message_id = 'c9'`)
    .run();
  await step("change over broken message", () => change([messageOf("c9", 32)]));
  await step("broken message replaced", () => stored(database, "thread-a1", "c9"));
  await step("changes async", () => stores.run(database.persistConversationChangesAsync(input([messageOf("c9", 33)]))));
  await step("changes async supersede kept", () =>
    list(
      database,
      "SELECT COUNT(*) AS events FROM orchestration_events WHERE event_type = 'conversation.snapshot-updated'",
    ),
  );
  await step("changes nested rollback", () =>
    rollback(database, () => void change([messageOf("c10", 34)], { deletedMessageIds: ["c2"] })),
  );
  await step("changes rows", () => ordered(database, "thread-a1"));

  const far = Date.parse("2099-01-01T00:00:00.000Z");
  const later = (millis: number) => new Date(far + millis).toISOString();
  const base = messageOf("z0", 0, { createdAt: later(0) });
  await step("future base", () => change([base], { eventType: "conversation.edited" }));
  const late = [
    messageOf("z1", 40),
    messageOf("z2", 39),
    messageOf("z3", 0, { createdAt: later(5) }),
    messageOf("z0", 41),
    messageOf("z4", 0, { createdAt: "soon" }),
    messageOf("z5", 0, { createdAt: "2099-01-01T01:00:00+01:00" }),
  ];
  await step("keep new", () => {
    database.keepNewMessagesAfterStored("thread-a1", late);
    return late.map(({ id, createdAt }) => [id, createdAt]);
  });
  await step("keep new other thread", () => {
    const other = [messageOf("z9", 1)];
    database.keepNewMessagesAfterStored("thread-a2", other);
    database.keepNewMessagesAfterStored("thread-a2", []);
    return other;
  });
  const moved = messageOf("z6", 50);
  await step("future change", () => [change([moved], { eventType: "conversation.edited" }), moved.createdAt]);
  const appended = messageOf("z7", 51);
  await step("future append", () => [
    database.appendConversationMessage({
      agentId: "a1",
      threadId: "thread-a1",
      activeTurnId: null,
      message: appended,
      eventType: "conversation.message-appended",
    }),
    appended.createdAt,
  ]);
  const streamed = messageOf("z8", 52);
  await step("future stream", () => [
    database.persistStreamingMessage({
      snapshot: { agentId: "a1", threadId: "thread-a1", revision: 0, activeTurnId: null, messages: [streamed] },
      messageId: "z8",
      eventType: "response.delta-flushed",
    }),
    streamed.createdAt,
  ]);
  await step("future removed", () =>
    change([], { eventType: "conversation.edited", removedMessageIds: ["z0", "z6", "z7", "z8"] }),
  );
};

const streams: Part = async ({ database, step, stores }) => {
  const write = (
    message: ConversationMessage | null,
    extra: DynamicRecord = {},
    snapshot: Partial<ConversationSnapshot> = {},
  ) => ({
    snapshot: {
      agentId: "a1",
      threadId: "thread-a1",
      revision: 99,
      activeTurnId: "t5",
      messages: message ? [message] : [],
      ...snapshot,
    },
    messageId: message?.id ?? "gone",
    eventType: "response.delta-flushed",
    ...extra,
  });
  const stream = (...values: Parameters<typeof write>) => database.persistStreamingMessage(write(...values));
  const live = (text: string, extra: Partial<ConversationMessage> = {}) =>
    messageOf("r1", 60, { turnId: "t5", status: "streaming", text, ...extra });
  await step("stream first", () => stream(live("a")));
  await step("stream second", () => stream(live("ab"), { detail: { chars: 2 } }));
  await step("stream other type", () => stream(live("abc"), { eventType: "response.reasoning-flushed" }));
  await step("stream third", () => stream(live("abcd", { attachments: [fileOf("h1")] })));
  await step("stream key change", () => stream(live("abcde", { itemType: "commentary", status: "completed" })));
  await step("stream named", () => stream(live("abcdef"), { commandId: "stream-1" }));
  await step("stream named again", () => stream(live("no"), { commandId: "stream-1" }));
  await step("stream missing message", () => stream(null));
  await step("stream deleted message", () => stream(messageOf("c7", 28)));
  await step("stream no thread", () => stream(live("x"), {}, { threadId: null }));
  await step("stream unknown agent", () => stream(live("x"), {}, { agentId: "nobody" }));
  await step("stream row", () => stored(database, "thread-a1", "r1"));
  await step("stream events", () =>
    list(
      database,
      `SELECT sequence, command_id, event_type, payload_json FROM orchestration_events
       WHERE event_type LIKE 'response.%' ORDER BY sequence`,
    ),
  );
  await step("stream batch", () =>
    database
      .persistStreamingMessages([
        write(live("batch 1")),
        write(messageOf("r2", 61, { turnId: "t5" })),
        write(live("bad"), {}, { agentId: "nobody" }),
        write(null),
        write(live("batch 2")),
      ])
      .map((result) => ("revision" in result ? result : { error: String(result.error) })),
  );
  await step("stream batch empty", () => database.persistStreamingMessages([]));
  await step("stream async", () => stores.run(database.persistStreamingMessageAsync(write(live("async")))));
  await step("stream async failed", () =>
    stores.run(database.persistStreamingMessageAsync(write(live("async"), {}, { agentId: "nobody" }))),
  );
  await step("stream async batch", () =>
    stores.run(database.persistStreamingMessagesAsync([write(live("async 2")), write(messageOf("r3", 62))])),
  );
  await step("stream async empty", () => stores.run(database.persistStreamingMessagesAsync([])));
  await step("stream events left", () =>
    list(
      database,
      `SELECT sequence, event_type, payload_json FROM orchestration_events
       WHERE event_type LIKE 'response.%' ORDER BY sequence`,
    ),
  );
  await step("stream rows", () => ordered(database, "thread-a1"));
};

const providerHistory: Part = async ({ database, step, stores }) => {
  const upsert = (message: ConversationMessage, extra: DynamicRecord = {}) =>
    database.upsertProviderHistoryMessage({ agentId: "a1", threadId: "thread-a1", message, ...extra });
  const full = messageOf("h1", 70, {
    author: "user",
    turnId: "t6",
    source: "user",
    text: "typed",
    senderMember: { id: "person", name: "Ana" },
    delivery: { id: "d6", status: "completed", position: null },
    reactions: [{ emoji: "👍", actor: { kind: "user" } }],
    attachments: [fileOf("k1")],
    imageGeneration: { resolution: "640x480", aspectRatio: "landscape", prompt: "gato" },
    exchange: {
      direction: "outgoing",
      messageId: "m6",
      senderAgentId: "a1",
      recipientAgentIds: ["a2"],
      replyToMessageId: null,
      deliveries: [],
    },
  });
  await step("history new", () => upsert(full));
  await step("history same", () => upsert(full));
  await step("history merge", () =>
    upsert(
      messageOf("h1", 71, {
        author: "assistant",
        turnId: "t7",
        text: "imported",
        imageGeneration: { resolution: "auto", aspectRatio: "square" },
        attachments: [fileOf("k2")],
      }),
      { detail: { from: "codex" } },
    ),
  );
  await step("history merged row", () => stored(database, "thread-a1", "h1"));
  await step("history merge again", () =>
    upsert(messageOf("h1", 75, { text: "imported", imageGeneration: { resolution: "0x0", aspectRatio: "square" } })),
  );
  await step("history merged row again", () => stored(database, "thread-a1", "h1"));
  await step("history turn", () => upsert(messageOf("h2", 72, { turnId: "t6" }), { activeTurnId: "t6" }));
  await step("history turn cleared", () =>
    upsert(messageOf("h2", 72, { turnId: "t6" }), {
      activeTurnId: null,
      eventType: "history.other",
      commandId: "history-1",
    }),
  );
  await step("history command again", () => upsert(messageOf("h3", 72), { commandId: "history-1" }));
  await step("history deleted", () => upsert(messageOf("c7", 28)));
  await step("history unknown agent", () => upsert(messageOf("h4", 73), { agentId: "nobody" }));
  await step("history other agent", () => upsert(messageOf("h4", 73), { agentId: "a2" }));
  await step("history unknown thread", () => upsert(messageOf("h4", 73), { threadId: "thread-none" }));
  await step("history async", () =>
    stores.run(
      database.upsertProviderHistoryMessageAsync({
        agentId: "a1",
        threadId: "thread-a1",
        message: messageOf("h5", 74),
      }),
    ),
  );
  await step("history events", () =>
    list(
      database,
      `SELECT command_id, event_type, occurred_at, payload_json FROM orchestration_events
       WHERE event_type LIKE 'provider-history%' OR event_type = 'history.other' ORDER BY sequence`,
    ),
  );
  await step("history activities", () =>
    list(
      database,
      `SELECT turn_id, payload_json, created_at FROM projection_thread_activities
       WHERE activity_type LIKE 'provider-history%' OR activity_type = 'history.other' ORDER BY last_event_sequence`,
    ),
  );
  await step("history threads", () => list(database, "SELECT * FROM projection_threads ORDER BY thread_id"));
};

const sessions: Part = async ({ database, step, stores }) => {
  const bind = (externalSessionId: string, extra: DynamicRecord = {}) =>
    database.bindProviderSession({
      threadId: "thread-a1",
      provider: "codex",
      externalSessionId,
      model: `model é \ud83d`,
      effort: "medium",
      ...extra,
    });
  await step("sessions empty", () => database.listProviderSessions("thread-a1"));
  await step("deactivate none", () => database.deactivateProviderSessions("thread-a1"));
  const first = await step("bind", () => bind("ext-1"));
  await step("bind next", () => bind("ext-2", { resumeCursor: TEXT }));
  await step("bind same external", () => bind("ext-2"));
  await step("bind unknown thread", () => bind("ext-3", { threadId: "thread-none" }));
  await step("bind claude", () => bind("ext-4", { provider: "claude" }));
  await step("active codex", () => database.activeProviderSession("thread-a1", "codex"));
  await step("active claude", () => database.activeProviderSession("thread-a1", "claude"));
  await step("config", () => database.updateProviderSessionConfig(first.id, "thread-a1", "gpt-x", "high"));
  await step("config unknown", () => database.updateProviderSessionConfig("nothing", "thread-a1", "gpt-x", "high"));
  await step("sessions", () => database.listProviderSessions("thread-a1"));
  await step("session ids", () => database.listProviderSessionIds());
  await step("session ids of", () => database.listProviderSessionIds("ext-2"));
  await step("external ids", () => database.listExternalSessionIds());
  await step("active threads", () => database.activeProviderSessionThreads("a1"));
  await step("active threads none", () => database.activeProviderSessionThreads("a2"));
  await step("snapshot keeps sessions", () => {
    const { revision, messages } = database.persistConversation(
      { ...database.readConversation("a1", "thread-a1"), activeTurnId: "t-live" },
      "conversation.snapshot",
    );
    return [revision > 0, messages.length];
  });
  await step("recovery", () =>
    newest(database, "thread-a1").map((row) => JSON.parse(String(Object(row).payload_json)).recovery),
  );
  await step("deactivate", () => database.deactivateProviderSessions("thread-a1"));
  await step("deactivate again", () => database.deactivateProviderSessions("thread-a1"));
  await step("bind async", () =>
    stores.run(
      database.bindProviderSessionAsync({
        threadId: "thread-a1",
        provider: "opencode",
        externalSessionId: "ext-5",
        model: "m",
        effort: "low",
        resumeCursor: null,
      }),
    ),
  );
  await step("bind async failure", () =>
    stores.run(
      database.bindProviderSessionAsync({
        threadId: "thread-none",
        provider: "opencode",
        externalSessionId: "ext-6",
        model: "m",
        effort: "low",
      }),
    ),
  );
  const last = database.listProviderSessions("thread-a1").at(-1);
  await step("config async", () =>
    stores.run(database.updateProviderSessionConfigAsync(last?.id ?? "", "thread-a1", "n", "max")),
  );
  await step("deactivate async", () => stores.run(database.deactivateProviderSessionsAsync("thread-a1")));
  await step("deactivate async again", () => stores.run(database.deactivateProviderSessionsAsync("thread-a1")));
  await step("session events", () =>
    list(
      database,
      `SELECT command_id, event_type, payload_json FROM orchestration_events
       WHERE event_type LIKE 'provider-session.%' ORDER BY sequence`,
    ),
  );
  database.connection
    .prepare(
      `INSERT INTO projection_provider_sessions SELECT 'future', thread_id, 'later-provider', 'ext-9', model, effort, 'active',
       created_at, updated_at, resume_cursor, last_event_sequence FROM projection_provider_sessions WHERE id = ?`,
    )
    .run(first.id);
  await step("sessions with unknown provider", () => database.listProviderSessions("thread-a1").length);
  await step("deactivate only unknown", () => database.deactivateProviderSessions("thread-a1"));
  await step("session ids with unknown", () => database.listProviderSessionIds("ext-9"));

  const import_ = (messages: ConversationMessage[], extra: DynamicRecord = {}) => ({
    sessionId: first.id,
    turnId: "it1",
    agentId: "a1",
    threadId: "thread-a1",
    messages,
    complete: false,
    detail: { source: "import" },
    ...extra,
  });
  await step("import begins", () => {
    database.ensureProviderHistoryImport({
      sessionId: first.id,
      threadId: "thread-a1",
      provider: "codex",
      externalSessionId: "ext-1",
    });
    database.stageProviderHistoryFragment({
      sessionId: first.id,
      fragment: {
        turnId: "it1",
        status: "completed",
        complete: true,
        items: [
          { type: "agentMessage", id: "i1", text: "uno" },
          { type: "agentMessage", id: "i2", text: "dos" },
        ],
      },
    });
  });
  await step("import part", () =>
    database.importProviderHistoryMessages(import_([messageOf("i1", 80, { turnId: "it1" })], { throughItemIndex: 0 })),
  );
  await step("import staged", () => list(database, "SELECT * FROM provider_history_staging ORDER BY item_index"));
  await step("import fails whole", () =>
    database.importProviderHistoryMessages(
      import_([messageOf("i2", 81), messageOf("i3", 82)], { agentId: "a2", throughItemIndex: 1 }),
    ),
  );
  await step("import rest", () =>
    stores.run(
      database.importProviderHistoryMessagesAsync(
        import_([messageOf("i1", 80, { turnId: "it1" }), messageOf("i2", 81, { turnId: "it1" })], {
          throughItemIndex: 1,
          complete: true,
          compact: true,
        }),
      ),
    ),
  );
  await step("import turns", () => list(database, "SELECT * FROM provider_history_turns"));
  await step("import staged left", () => list(database, "SELECT * FROM provider_history_staging ORDER BY item_index"));
};

const mailbox: Part = async ({ database, step, stores }) => {
  const rows = () => [
    list(database, "SELECT * FROM projection_mailbox_messages ORDER BY rowid"),
    list(database, "SELECT * FROM projection_deliveries ORDER BY rowid"),
    list(database, "SELECT * FROM projection_reactions ORDER BY rowid"),
    list(database, "SELECT * FROM projection_attachments WHERE owner_kind <> 'thread-message' ORDER BY rowid"),
    list(database, "SELECT * FROM projection_mailbox_idempotency ORDER BY rowid"),
    list(database, "SELECT * FROM projection_queue_state ORDER BY rowid"),
  ];
  const full = state({
    messages: [
      letter("m1", 1, ["mf1", "mf2"]),
      letter("m2", 2, [], { sender: { kind: "user" }, replyToMessageId: "m1" }),
      letter("m3", 2, [], {
        sender: { kind: "routine", routineId: "r", runId: "run", routineName: "Diario", scheduledFor: at(3) },
      }),
    ],
    deliveries: [delivery("d1", "m1"), delivery("d2", "m2", "running"), delivery("d3", "m1", "failed")],
    drafts: [{ id: "dr1", name: "é.txt", path: "/d/é", createdAt: at(4) }],
    generatedAttachments: [
      {
        id: "ge1",
        name: "g.png",
        path: "/g",
        size: 3,
        kind: "image",
        mimeType: "image/png",
        previewKind: "image",
        previewUrl: null,
        sha256: "00",
      },
    ],
    pausedAgentIds: ["a1", "a2"],
    idempotency: { "key-é": "m1", zz: "m2" },
    reactions: [
      { agentId: "a1", messageId: "m1", emoji: "👍", actor: { kind: "user" }, updatedAt: at(5) },
      { agentId: "a1", messageId: "m1", emoji: "🎉", actor: { kind: "agent", agentId: 'a"2' }, updatedAt: at(5) },
    ],
  });
  await step("mailbox empty", () => database.readMailboxState());
  await step("mailbox replace", () =>
    database.replaceMailboxState("mail-1", full, "mailbox.saved", ["/x/1", "/x/1", "/x/é"]),
  );
  await step("mailbox replace again", () => database.replaceMailboxState("mail-1", state(), "mailbox.saved"));
  await step("mailbox state", () => database.readMailboxState());
  await step("mailbox rows", rows);
  await step("mailbox outbox", () => database.pendingFileDeletions().map(({ path }) => path));
  await step("mailbox outbox work", () => {
    const [one, two] = database.pendingFileDeletions();
    database.completeFileDeletion(one?.id ?? "");
    database.failFileDeletion(two?.id ?? "", `${"é".repeat(1_999)}😀x`);
    database.failFileDeletion("nothing", "x");
  });
  const replaced = state({
    ...full,
    messages: [letter("m3", 2, ["mf3"]), letter("m1", 1, ["mf2"], { text: "edited" })],
    deliveries: [delivery("d1", "m1", "completed")],
    drafts: [],
    pausedAgentIds: ["a2"],
    idempotency: { zz: "m1", fresh: "m3" },
    reactions: full.reactions.slice(1),
  });
  await step("mailbox replace fewer", () => database.replaceMailboxState("mail-2", replaced, "mailbox.saved"));
  await step("mailbox rows fewer", rows);
  await step("mailbox orphan delivery", () =>
    database.replaceMailboxState("mail-3", { ...replaced, deliveries: [delivery("d9", "nope")] }, "mailbox.saved"),
  );
  const next = state({
    ...replaced,
    messages: [...replaced.messages, letter("m4", 6, ["mf4", "mf5"])],
    deliveries: [delivery("d1", "m1", "failed"), delivery("d4", "m4")],
    drafts: [{ id: "dr2", name: "b", path: "/b", createdAt: at(6) }],
    reactions: [
      { agentId: "a1", messageId: "m4", emoji: "😮", actor: { kind: "user" }, updatedAt: at(7) },
      { agentId: "a1", messageId: "m4", emoji: "👀", actor: { kind: "agent", agentId: "a2" }, updatedAt: at(7) },
    ],
  });
  await step("mailbox changes", () =>
    database.applyMailboxChanges(
      "mail-4",
      next,
      changesOf({
        messageIds: new Set(["m4", "m3", "gone"]),
        deliveryIds: new Set(["d4", "d1", "gone"]),
        draftIds: new Set(["dr2", "gone"]),
        generatedAttachmentIds: new Set(["ge1", "gone"]),
        reactionKeys: new Set([
          reactionKey("a1", "m4", "agent", "a2"),
          reactionKey("a1", "m1", "agent", 'a"2'),
          reactionKey("x", "y", "user"),
        ]),
        idempotencyUpserts: new Map([
          ["new", "m4"],
          ["zz", "m4"],
        ]),
        idempotencyDeletes: new Set(["fresh", "gone"]),
      }),
      "mailbox.changed",
      ["/x/2"],
    ),
  );
  await step("mailbox rows changed", rows);
  await step("mailbox changes again", () =>
    database.applyMailboxChanges("mail-4", next, changesOf(), "mailbox.changed"),
  );
  await step("mailbox changes nothing", () =>
    database.applyMailboxChanges("mail-5", next, changesOf(), "mailbox.changed"),
  );
  const byMessage = new Map(next.messages.map((message) => [message.id, message]));
  const byDelivery = new Map(next.deliveries.map((row) => [row.id, row]));
  await step("mailbox lookup", () =>
    database.applyMailboxChanges(
      "mail-6",
      { ...next, messages: next.messages.filter(({ id }) => id !== "m3") },
      changesOf({
        messageIds: new Set(["m4", "m1", "m3"]),
        deliveryIds: new Set(["d4", "d2", "d1"]),
        rowLookup: {
          message: (id) => {
            const found = byMessage.get(id);
            return id === "m3" || !found
              ? undefined
              : { ...found, text: `${id} looked up`, attachments: found.attachments.slice(1) };
          },
          delivery: (id) => byDelivery.get(id),
        },
      }),
      "mailbox.changed",
    ),
  );
  await step("mailbox rows looked up", rows);
  await step("mailbox bad change", () =>
    database.applyMailboxChanges(
      "mail-7",
      { ...next, deliveries: [delivery("d8", "nope")] },
      changesOf({ messageIds: new Set(["m1"]), deliveryIds: new Set(["d8"]) }),
      "mailbox.changed",
    ),
  );
  await step("mailbox async", () =>
    stores.run(
      database.applyMailboxChangesAsync("mail-8", next, changesOf({ messageIds: new Set(["m1"]) }), "mailbox.changed", [
        "/x/3",
      ]),
    ),
  );
  await step("mailbox async replace", () =>
    stores.run(database.replaceMailboxStateAsync("mail-9", next, "mailbox.saved", ["/x/4"])),
  );
  await step("mailbox receipts", () =>
    list(
      database,
      "SELECT command_id, result_json FROM orchestration_command_receipts WHERE command_id LIKE 'mail%' ORDER BY rowid",
    ),
  );

  const talk = (messages: ConversationMessage[], extra: Partial<ConversationSnapshot> = {}): ConversationSnapshot => ({
    agentId: "a2",
    threadId: "thread-a2",
    revision: 3,
    activeTurnId: null,
    messages,
    ...extra,
  });
  const only = messageOf("only", 1);
  const pair = changesOf({ messageIds: new Set(["m4"]), idempotencyUpserts: new Map([["both", "m4"]]) });
  const both = (snapshot: ConversationSnapshot, changed: ConversationMessage[], box = next) =>
    database.persistConversationChangesAndMailbox(
      snapshot,
      changed,
      "conversation.snapshot-updated",
      { b: 1 },
      box,
      pair,
      "mailbox.changed",
    );
  await step("both snapshot", () =>
    database.persistConversationAndMailbox(talk([only]), "conversation.snapshot", { a: 1 }, next, "mailbox.saved"),
  );
  await step("both snapshot fails", () =>
    database.persistConversationAndMailbox(
      talk([only], { agentId: "nobody" }),
      "conversation.snapshot",
      {},
      state(),
      "mailbox.saved",
    ),
  );
  await step("both snapshot kept", () => database.readMailboxState());
  await step("both snapshot no thread", () =>
    database.persistConversationAndMailbox(
      talk([only], { threadId: null }),
      "conversation.snapshot",
      {},
      next,
      "mailbox.saved",
    ),
  );
  await step("both async snapshot", () =>
    stores.run(
      database.persistConversationAndMailboxAsync(talk([only]), "conversation.snapshot", {}, next, "mailbox.saved"),
    ),
  );
  await step("both changes", () => both(talk([only]), [messageOf("x1", 2)]));
  await step("both changes again", () => both(talk([only]), [messageOf("x1", 2)]));
  await step("both changes no thread", () => both(talk([only], { threadId: null }), [messageOf("x1", 2)]));
  await step("both changes fail", () =>
    both(talk([only], { agentId: "nobody" }), [messageOf("x2", 2)], { ...next, messages: [letter("m4", 6)] }),
  );
  await step("both changes async", () =>
    stores.run(
      database.persistConversationChangesAndMailboxAsync(
        talk([only]),
        [messageOf("x3", 3)],
        "conversation.snapshot-updated",
        {},
        next,
        pair,
        "mailbox.changed",
      ),
    ),
  );
  await step("both events", () =>
    list(
      database,
      `SELECT aggregate_type, command_id, event_type FROM orchestration_events
       WHERE aggregate_type = 'mailbox' OR aggregate_id = 'thread-a2' ORDER BY sequence`,
    ),
  );
  await step("mailbox with work", () => database.persistMailboxChangesWith(next, pair, "mailbox.changed", () => 5));
  await step("mailbox with failed work", () =>
    database.persistMailboxChangesWith(state(), changesOf({ messageIds: new Set(["m1"]) }), "mailbox.changed", () => {
      throw new Error("The work failed.");
    }),
  );
  await step("mailbox rows last", rows);
};

const replay: Part = async ({ database, step }) => {
  await step("replay summary", () => database.saveThreadSummary("thread-a1", "c2", TEXT, 12));
  await step("replay unknown", () => database.rebuildThreadProjection("thread-none"));
  await step("replay without events", () => database.rebuildThreadProjection("thread-a3"));
  await step("replay", () => database.rebuildThreadProjection("thread-a1"));
  await step("replay rows", () => ordered(database, "thread-a1"));
  await step("replay turns", () => list(database, "SELECT * FROM projection_turns ORDER BY turn_id"));
  await step("replay sessions", () =>
    list(database, "SELECT * FROM projection_provider_sessions ORDER BY last_event_sequence, external_session_id"),
  );
  await step("replay summaries", () => list(database, "SELECT * FROM projection_thread_summaries"));
  await step("replay activities", () =>
    list(
      database,
      `SELECT turn_id, activity_type, payload_json, created_at, last_event_sequence FROM projection_thread_activities
       WHERE thread_id = 'thread-a1' ORDER BY last_event_sequence`,
    ),
  );
  await step("replay small thread", () => database.rebuildThreadProjection("thread-a2"));
};

const deletions: Part = async ({ database, step, stores }) => {
  await step("delete history wrong agent", () =>
    database.deleteThreadHistory({ agentId: "a2", threadId: "thread-a1" }),
  );
  await step("delete history unknown", () => database.deleteThreadHistory({ agentId: "a1", threadId: "thread-none" }));
  await step("delete history", () => database.deleteThreadHistory({ agentId: "a1", threadId: "thread-a1" }) > 0);
  await step("delete history events", () =>
    list(
      database,
      `SELECT event_type, payload_json FROM orchestration_events
       WHERE aggregate_type = 'thread' AND aggregate_id = 'thread-a1' ORDER BY sequence`,
    ),
  );
  await step("delete history activities", () =>
    list(
      database,
      "SELECT activity_type, payload_json FROM projection_thread_activities WHERE thread_id = 'thread-a1' ORDER BY last_event_sequence, activity_type, payload_json",
    ),
  );
  await step("delete history rows", () => [ordered(database, "thread-a1"), database.latestThreadSummary("thread-a1")]);
  await step("delete history async", () =>
    stores.run(database.deleteThreadHistoryAsync({ agentId: "a1", threadId: "thread-a1" })),
  );

  const { connection } = database;
  const insert = (table: string, row: Record<string, string | number | null>) => {
    const names = Object.keys(row);
    connection
      .prepare(`INSERT INTO ${table} (${names.join(", ")}) VALUES (${names.map(() => "?").join(", ")})`)
      .run(...Object.values(row));
  };
  const event = (command: string, type: string, id: string, name: string, payload = "{}") => {
    const { lastInsertRowid } = connection
      .prepare(
        `INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json)
         VALUES (?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(`event-${command}-${id}`, command, type, id, name, at(1), payload);
    insert("orchestration_command_receipts", {
      command_id: command,
      accepted_at: at(1),
      first_sequence: Number(lastInsertRowid),
      last_sequence: Number(lastInsertRowid),
      result_json: "null",
    });
  };
  const time = at(1);
  for (const agent of ["a1", "a2"]) {
    insert("projection_agent_memories", {
      memory_id: `mem-${agent}`,
      agent_id: agent,
      text: "x",
      normalized_text: "x",
      origin: "manual",
      created_at: time,
      updated_at: time,
      last_event_sequence: 1,
    });
    for (const index of agent === "a1" ? [1, 2] : [3]) {
      insert("projection_agent_routines", {
        routine_id: `routine-${index}`,
        agent_id: agent,
        name: "Diario",
        instruction: "x",
        active: 1,
        timezone: "UTC",
        created_at: time,
        updated_at: time,
        last_event_sequence: 1,
      });
      insert("projection_routine_webhooks", {
        routine_id: `routine-${index}`,
        route_id: `route-${index}`,
        event_type: null,
        filters_json: "[]",
        secret_ciphertext: "s",
        url: null,
        created_at: time,
        updated_at: time,
        last_event_sequence: 1,
      });
      insert("projection_webhook_receipts", {
        receipt_id: `receipt-${index}`,
        owner_kind: "agent",
        routine_id: `routine-${index}`,
        delivery_id: `delivery-${index}`,
        event_type: "push",
        status: "started",
        reason: null,
        run_id: null,
        received_at: time,
      });
      event(`routine-command-${index}`, "agent-routine", `routine-${index}`, "routine.saved");
      event(`run-command-${index}`, "routine-run", `routine-${index}`, "routine.run");
    }
    event(`usage-command-${agent}`, "agent-usage", agent, "usage.saved");
    event(`memory-command-${agent}`, "agent-memory", `mem-${agent}`, "memory.saved");
    event(
      `site-command-${agent}`,
      "hosted-site-terminal",
      `site-${agent}`,
      "hosted-site.terminal-pending",
      JSON.stringify({ agentId: agent }),
    );
    event(
      `bot-command-${agent}`,
      "hosted-site-terminal",
      `bot-${agent}`,
      "hosted-site.terminal-pending",
      JSON.stringify({ botId: agent }),
    );
    event(`read-command-${agent}`, "thread-read", `thread-${agent}:person`, "thread.read");
    event(`other-command-${agent}`, "agent-settings", agent, "settings.saved");
    insert("routine_flow_positions", { canvas_agent_id: agent, node_key: "n", x: 1, y: 2, updated_at: time });
    insert("routine_flow_positions", {
      canvas_agent_id: "c",
      node_key: `agent:${agent}`,
      x: 1,
      y: 2,
      updated_at: time,
    });
    insert("agent_waits", {
      wait_id: `wait-${agent}`,
      agent_id: agent,
      request_delivery_id: "d",
      request_text: "x",
      note: "x",
      created_at: time,
    });
    insert("workflows", { workflow_id: `flow-${agent}`, title: "Flow", created_at: time, updated_at: time });
    insert("workflow_nodes", {
      workflow_id: `flow-${agent}`,
      node_id: "node",
      position: 0,
      kind: "agent",
      agent_id: agent,
      x: 0,
      y: 0,
      fields_json: JSON.stringify({ title: "é", agentId: agent, text: "x" }),
    });
    insert("workflow_steps", {
      step_id: `step-${agent}`,
      workflow_id: `flow-${agent}`,
      node_id: "node",
      attempt: 1,
      request_id: `request-${agent}`,
      kind: "agent",
      agent_id: agent,
      status: "done",
      created_at: time,
      updated_at: time,
    });
  }
  insert("routine_flow_links", {
    link_id: "link",
    routine_id: "routine-3",
    from_agent_id: "a2",
    to_agent_id: "a1",
    created_at: time,
  });
  const [, a2, a3] = database.listAgents();
  const rest = [a2, a3].filter((agent) => agent !== undefined);
  await step("hard delete nested rollback", () =>
    rollback(database, () => database.hardDeleteAgent("hard-0", "a1", "thread-a1", rest)),
  );
  await step("hard delete", () => database.hardDeleteAgent("hard-1", "a1", "thread-a1", rest));
  await step("hard delete again", () => database.hardDeleteAgent("hard-1", "a2", "thread-a2", []));
  await step("hard delete without thread", () => database.hardDeleteAgent("hard-2", "a3", null, rest.slice(0, 1)));
  await step("agents left", () => database.listAgents().map(({ id }) => id));
  await step("latest left", () => database.latestRosterAgents().length);
  await step("revoked routes", () => list(database, "SELECT * FROM projection_webhook_route_revocations"));
};

const joinAgent = ({ database, step }: Pick<Parameters<Part>[0], "database" | "step">, agent: AgentSummary) =>
  step(`join ${agent.id}`, () =>
    database.replaceAgents(`join-${agent.id}`, [...database.listAgents(), agent], "agents.updated"),
  );
const changed = (
  database: OpenBotDatabase,
  agentId: string,
  changedMessages: ConversationMessage[],
  detail?: DynamicRecord,
) =>
  database.persistConversationChanges({
    agentId,
    threadId: `thread-${agentId}`,
    activeTurnId: null,
    changedMessages,
    eventType: "conversation.edited",
    detail,
  });
const appended = (database: OpenBotDatabase, agentId: string, message: ConversationMessage) =>
  database.appendConversationMessage({
    agentId,
    threadId: `thread-${agentId}`,
    activeTurnId: null,
    message,
    eventType: "message.added",
  });
const streamed = (agentId: string, threadId: string, message: ConversationMessage) => ({
  snapshot: { agentId, threadId, revision: 0, activeTurnId: null, messages: [message] },
  messageId: message.id,
  eventType: "response.delta-flushed",
});
const eventsOf = (database: OpenBotDatabase, threadId: string) =>
  list(
    database,
    "SELECT event_type, payload_json FROM orchestration_events WHERE aggregate_id = ? ORDER BY sequence",
    threadId,
  );
const rowsOf = (database: OpenBotDatabase, threadId: string) =>
  list(
    database,
    `SELECT message_id, turn_id, item_type, created_at, message_json FROM projection_thread_messages
     WHERE thread_id = ? ORDER BY ordinal`,
    threadId,
  );
const withFields = (message: ConversationMessage, json: string): ConversationMessage => ({
  ...message,
  ...JSON.parse(json),
});
const outcome = (work: () => number) => {
  try {
    return typeof work();
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
};
const isStored = (work: () => number) => {
  try {
    return work() > 0;
  } catch {
    return false;
  }
};

const unusualText: Part = async (context) => {
  const { database, step, stores } = context;
  const half = "a\ud83d b\ude80 \ud83d\ude80 \\ud83d \u{10f83d}\u{10ffff}\ue000\uf8ff\ud83d";
  await joinAgent(context, agentOf("half", { name: half, preview: half }));
  await step("half agents", () => database.listAgents().filter(({ id }) => id === "half"));
  await step("half agent row", () =>
    list(database, "SELECT agent_json FROM projection_agents WHERE agent_id = ?", "half"),
  );
  await step("half agent event", () =>
    list(
      database,
      "SELECT payload_json FROM orchestration_events WHERE event_type = 'agents.updated' ORDER BY sequence DESC LIMIT 1",
    ),
  );
  const named = messageOf("half-1", 1, { text: half, turnId: "half-turn", attachments: [fileOf("half-file", half)] });
  await step("half change", () => changed(database, "half", [named], { note: half, [half]: 1 }));
  await step("half append", () => appended(database, "half", messageOf("half-2", 2, { text: half })));
  await step("half stream", () =>
    database.persistStreamingMessage(streamed("half", "thread-half", messageOf("half-3", 3, { text: half }))),
  );
  await step("half stream async", () =>
    stores.run(
      database.persistStreamingMessageAsync(streamed("half", "thread-half", messageOf("half-4", 4, { text: half }))),
    ),
  );
  await step("half rows", () => rowsOf(database, "thread-half"));
  await step("half files", () =>
    list(database, "SELECT * FROM projection_attachments WHERE attachment_id LIKE '%half%'"),
  );
  await step("half save", () => {
    const saved = database.readConversation("half", "thread-half");
    return database.persistConversation(
      { ...saved, messages: [...saved.messages, messageOf("half-5", 5, { text: half })] },
      "conversation.snapshot",
      { note: half },
    );
  });
  await step("half merge", () => changed(database, "half", [messageOf("half-2", 2, { text: `${half} 2` })]));
  await step("half import", () =>
    database.upsertProviderHistoryMessage({
      agentId: "half",
      threadId: "thread-half",
      message: messageOf("half-6", 6, { text: half }),
    }),
  );
  await step("half merged rows", () => rowsOf(database, "thread-half"));
  await step("half events", () => eventsOf(database, "thread-half"));
  await step("half replay", () => database.rebuildThreadProjection("thread-half"));
  await step("half replayed rows", () => rowsOf(database, "thread-half"));
};

const unusualMessages: Part = async (context) => {
  const { database, step } = context;
  await joinAgent(context, agentOf("odd"));
  for (const depth of [120, 130, 400, 900]) {
    const nested = `{"trace":${"[".repeat(depth)}1${"]".repeat(depth)}}`;
    const nestedMessage = (id: string) => withFields(messageOf(`${id}-${depth}`, 1), nested);
    await step(
      `nested change ${depth}`,
      () => typeof changed(database, "odd", [nestedMessage("change")], JSON.parse(nested)),
    );
    await step(`nested append ${depth}`, () => typeof appended(database, "odd", nestedMessage("append")));
    await step(
      `nested stream ${depth}`,
      () => typeof database.persistStreamingMessage(streamed("odd", "thread-odd", nestedMessage("stream"))),
    );
    await step(`nested stored ${depth}`, () =>
      ["change", "append", "stream"].map((id) =>
        JSON.stringify(stored(database, "thread-odd", `${id}-${depth}`)).includes(nested.slice(9, -1)),
      ),
    );
  }
  await step("nested agent", () => {
    const nested = { ...agentOf("odd"), extra: JSON.parse(`${"[".repeat(300)}1${"]".repeat(300)}`) };
    const others = database.listAgents().filter(({ id }) => id !== "odd");
    database.replaceAgents("nested-agent", [...others, nested], "agents.updated");
    return JSON.stringify(database.listAgents()).includes("[".repeat(300));
  });
  for (const fields of [
    '{"turnId":4}',
    '{"turnId":{}}',
    '{"itemType":4}',
    '{"itemType":true}',
    '{"attachments":"x"}',
    '{"attachments":{}}',
    '{"attachments":[null]}',
    '{"text":4}',
    '{"author":null}',
    '{"status":4}',
    '{"createdAt":4}',
  ]) {
    const invalid = (id: string) => withFields(messageOf(`${id}-${fields}`, 2), fields);
    await step(`invalid ${fields}`, () => ({
      change: isStored(() => changed(database, "odd", [invalid("change")])),
      append: isStored(() => appended(database, "odd", invalid("append"))),
      stream: isStored(() => database.persistStreamingMessage(streamed("odd", "thread-odd", invalid("stream")))),
      import: isStored(() =>
        database.upsertProviderHistoryMessage({
          agentId: "odd",
          threadId: "thread-odd",
          message: invalid("import"),
        }),
      ),
    }));
  }
  await step("odd messages", () =>
    list(database, "SELECT message_id FROM projection_thread_messages WHERE thread_id = 'thread-odd' ORDER BY ordinal"),
  );
  const keys = '{"b":1,"10":"x","2":[1],"01":3,"4294967295":1,"4294967294":2,"-1":1}';
  const more = '{"3":1,"zz":2,"2":[2],"b":4}';
  await step("number keys", () => changed(database, "odd", [withFields(messageOf("keys", 3), keys)]));
  await step("number keys merged", () => changed(database, "odd", [withFields(messageOf("keys", 3), more)]));
  await step("number keys row", () => stored(database, "thread-odd", "keys"));
  for (const fields of [keys, more]) {
    await step(`number keys import ${fields}`, () =>
      database.upsertProviderHistoryMessage({
        agentId: "odd",
        threadId: "thread-odd",
        message: withFields(messageOf("keys-import", 4), fields),
      }),
    );
  }
  await step("number keys imported row", () => stored(database, "thread-odd", "keys-import"));
};

const unusualDates: Part = async (context) => {
  const { database, step } = context;
  const dates = [
    "2099-01-02",
    "2099-01-02T00:00",
    "2099-01-02T00:00:00",
    "2099-01-02T00:00:00.123456Z",
    "2099-01-02T00:00:00.1+05:30",
    "2099-01-02 00:00:00Z",
    "Fri, 02 Jan 2099 00:00:00 GMT",
    "+012099-01-02T00:00:00.000Z",
    "2099-02-31T00:00:00.000Z",
    "2099-01-02T24:00:00.000Z",
    "-000001-01-01T00:00:00.000Z",
    "never",
    "",
  ];
  for (const [index, createdAt] of dates.entries()) {
    const id = `date-${index}`;
    await joinAgent(context, agentOf(id));
    await step(`date floor ${createdAt}`, () => changed(database, id, [messageOf("floor", 1, { createdAt })]));
    await step(`date next ${createdAt}`, () => {
      const messages = [messageOf("next-1", 1), messageOf("next-2", 1, { createdAt: "2099-06-01" })];
      const revision = changed(database, id, messages);
      return { revision, times: messages.map((message) => message.createdAt) };
    });
    await step(`date append ${createdAt}`, () => {
      const message = messageOf("next-3", 1, { createdAt });
      return { revision: appended(database, id, message), time: message.createdAt };
    });
    await step(`date rows ${createdAt}`, () => rowsOf(database, `thread-${id}`));
  }
};

const movedTimes: Part = async (context) => {
  const { database, step } = context;
  await joinAgent(context, agentOf("moved"));
  await step("moved floor", () =>
    changed(database, "moved", [messageOf("floor", 1, { createdAt: "2099-01-02T00:00:00.000Z" })]),
  );
  const after = async (name: string, messages: ConversationMessage[], work: () => number) =>
    step(name, () => ({ outcome: outcome(work), times: messages.map(({ createdAt }) => createdAt) }));
  const several = [messageOf("m1", 1), messageOf("m2", 2)];
  await after("moved change refused", several, () =>
    database.persistConversationChanges({
      agentId: "nobody",
      threadId: "thread-moved",
      activeTurnId: null,
      changedMessages: several,
      eventType: "conversation.edited",
    }),
  );
  const invalid = [messageOf("m3", 1), withFields(messageOf("m4", 2), '{"turnId":4}')];
  await after("moved change invalid", invalid, () => changed(database, "moved", invalid));
  const single = messageOf("m5", 1);
  await after("moved append refused", [single], () =>
    database.appendConversationMessage({
      agentId: "nobody",
      threadId: "thread-moved",
      activeTurnId: null,
      message: single,
      eventType: "message.added",
    }),
  );
  const live = messageOf("m6", 1);
  await after("moved stream refused", [live], () =>
    database.persistStreamingMessage(streamed("nobody", "thread-moved", live)),
  );
  const batch = [messageOf("m7", 1), messageOf("m8", 1), messageOf("m9", 1)];
  await step("moved batch", () => {
    const results = database.persistStreamingMessages(
      batch.map((message, index) => streamed(index === 1 ? "nobody" : "moved", "thread-moved", message)),
    );
    return {
      results: results.map((result) => ("revision" in result ? result : String(result.error))),
      times: batch.map(({ createdAt }) => createdAt),
    };
  });
  await step("moved rows", () => rowsOf(database, "thread-moved"));
};

const replayedMessages: Part = async (context) => {
  const { database, step } = context;
  await joinAgent(context, agentOf("checked"));
  await step("checked message", () => changed(database, "checked", [messageOf("kept", 1)]));
  const event = database.connection.prepare(
    "UPDATE orchestration_events SET payload_json = ? WHERE aggregate_id = 'thread-checked'",
  );
  for (const fields of [
    '{"reactions":[{"emoji":"👍","actor":{"kind":"user"}}]}',
    '{"reactions":[{"emoji":"x","actor":{"kind":"user"}}]}',
    '{"reactions":[{"emoji":"👍👍","actor":{"kind":"user"}}]}',
    '{"reactions":[{"emoji":"👍","actor":{"kind":"robot"}}]}',
    '{"uiBlock":{"type":"options"}}',
    '{"uiBlock":{"type":"nothing"}}',
    '{"uiBlock":"x"}',
    '{"attachments":[{"id":"f"}]}',
    '{"delivery":{"id":"d"}}',
    '{"author":"robot"}',
    '{"status":"lost"}',
    '{"text":4}',
    '{"fullWidth":"yes"}',
  ]) {
    await step(`checked ${fields}`, () => {
      event.run(
        JSON.stringify({
          detail: {},
          changedMessages: [messageOf("kept", 1), withFields(messageOf("tested", 2), fields)],
          removedMessageIds: [],
          activeTurnId: null,
        }),
      );
      return database.rebuildThreadProjection("thread-checked");
    });
    await step(`checked rows ${fields}`, () => rowsOf(database, "thread-checked"));
  }
};

const lockedDatabase: Part = async (context) => {
  const { step, stores } = context;
  await joinAgent(context, agentOf("locked"));
  const database = stores.withProcesses();
  await stores.run(database.initialize());
  const holder = new DatabaseSync(database.path);
  const session = { threadId: "thread-locked", provider: "codex" as const, model: "m", effort: "low" };
  const whileLocked = <Value>(name: string, work: () => Promise<Value>) =>
    step(name, async () => {
      holder.exec("BEGIN IMMEDIATE");
      const released = new Promise<boolean>((done) =>
        setTimeout(() => {
          holder.exec("COMMIT");
          done(true);
        }, 300),
      );
      return work().finally(() => released);
    });
  try {
    await step("locked first bind", () =>
      stores.run(database.bindProviderSessionAsync({ ...session, externalSessionId: "lock-1" })),
    );
    const bound = await whileLocked("locked bind", () =>
      stores.run(database.bindProviderSessionAsync({ ...session, externalSessionId: "lock-2" })),
    );
    await whileLocked("locked config", () =>
      stores.run(database.updateProviderSessionConfigAsync(bound.id, "thread-locked", "m2", "high")),
    );
    await whileLocked("locked deactivate", async () => {
      await stores.run(database.deactivateProviderSessionsAsync("thread-locked"));
      return true;
    });
    await step("locked sessions", () => database.listProviderSessions("thread-locked"));
  } finally {
    holder.close();
    database.close();
  }
};
