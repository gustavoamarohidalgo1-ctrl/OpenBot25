import {
  type AgentAnalytics,
  type AgentAnalyticsInput,
  type AgentSummary,
  type ConversationMessage,
  type ConversationReadState,
  type ConversationSnapshot,
  type HostAnalytics,
  type HostAnalyticsInput,
  isAgentProvider,
  type UsageTokens,
} from "@openbot/contracts/ipc";
import { type ConversationReadStore, conversationReadStore } from "../../src/backend/conversation-read-store";
import { type AgentUsage, recordUsageMessage } from "../../src/backend/database/agent-usage";
import {
  type ConversationMarkerExclusions,
  conversationQueries,
} from "../../src/backend/database/conversation-queries";
import * as deletions from "../../src/backend/database/deleted-thread-messages";
import type {
  ActiveHostedSiteConversationEvent,
  PendingHostedSiteTerminalEvent,
} from "../../src/backend/database/hosted-site-event-log";
import { type StorageReads, storageReads } from "../../src/backend/database/storage-usage-queries";
import { refreshThreadOrder } from "../../src/backend/database/thread-message-order";
import { readAgentUsageReport, readUsageReport } from "../../src/backend/database/usage-report";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";
import type { Scenario } from "./recorder";

export interface Stores {
  readonly reads: Omit<ConversationReadStore, "listStates">;
  readonly listStates: (
    memberId: string,
    agents: AgentSummary[],
    options?: ConversationMarkerExclusions,
  ) => Record<string, ConversationReadState>;
  readonly usage: Omit<AgentUsage, "recordMessage">;
  readonly refreshOrder: typeof refreshThreadOrder;
  readonly recordMessage: typeof recordUsageMessage;
  readonly usageReport: (input: HostAnalyticsInput) => HostAnalytics;
  readonly agentReport: (input: AgentAnalyticsInput) => AgentAnalytics;
  readonly storage: StorageReads;
  readonly markerFilter: (exclusions: ConversationMarkerExclusions) => string;
  readonly deletions: Pick<
    typeof deletions,
    "isDeletedThreadMessage" | "recordDeletedThreadMessage" | "recordDeletedThreadHistory" | "withoutDeletedMessages"
  >;
}

export function stores(database: OpenBotDatabase): Stores {
  const reads = conversationReadStore(database);
  return {
    reads,
    listStates: (memberId, agents, options) =>
      reads.listStates(
        memberId,
        agents.map(({ id, threadId }) => [id, threadId]),
        options,
      ),
    usage: database.usage,
    refreshOrder: refreshThreadOrder,
    recordMessage: recordUsageMessage,
    usageReport: (input) => readUsageReport(database, input),
    agentReport: (input) => readAgentUsageReport(database, input),
    storage: storageReads(database.connection),
    markerFilter: (exclusions) => conversationQueries(database).markerFilter(exclusions),
    deletions,
  };
}

type Extra = Partial<ConversationMessage>;

const START = Date.parse("2026-03-04T05:06:07.000Z");
const at = (seconds: number) => new Date(START + seconds * 1000).toISOString();
const THREAD = "thread-🌲";
const SIDE = "thread-side";
const EVERY_MARKER: ConversationMarkerExclusions = {
  excludeRoutineEvents: true,
  excludeRoutineRunEvents: true,
  excludeHostedSiteEvents: true,
  excludeRoutineQuietAnswers: true,
  excludeSettingLinks: true,
};

export const agentOf = (id: string, threadId: string | null, provider = "codex"): AgentSummary => ({
  id,
  provider: isAgentProvider(provider) ? provider : "codex",
  name: `Name ${id} é🚀`,
  title: "Coordinator",
  description: "",
  notifications: true,
  model: "gpt-5.6-luna",
  reasoningEffort: "medium",
  threadId,
  workspacePath: "/w",
  preview: "",
  updatedAt: at(0),
  avatarSeed: id,
  avatarHue: null,
  avatarUrl: null,
});

const message = (id: string, second: number, extra: Extra = {}): ConversationMessage => ({
  id,
  author: "assistant",
  text: `Text of ${id}`,
  createdAt: at(second),
  status: "completed",
  ...extra,
});

const file = (id: string, name: string) => ({
  id,
  name,
  size: 12,
  mimeType: "text/plain",
  kind: "file" as const,
  previewKind: "none" as const,
  previewUrl: null,
  createdAt: at(1),
});

const FILES = ["Informe  FINAL 🚀.txt", "100%_done.txt", "İstanbul.txt", "東京.txt"];

const MESSAGES: ConversationMessage[] = [
  message("ask-1", 0, { author: "user", text: "Hola,  ¿qué tal?  REVISIÓN 🚀", turnId: "t1" }),
  message("note-1", 1, { itemType: "commentary", turnId: "t1", text: "I look at it." }),
  message("tool-1", 2, { itemType: "commandExecution", turnId: "t1", text: 'ls\u2028-la\u2029\u0000 \\ "q"' }),
  message("answer-🌍", 3, { turnId: "t1", replyToMessageId: "ask-1", text: "Straße ΣΑΣ İstanbul 100% _done_" }),
  message("ask-2", 4, {
    author: "user",
    text: "東京タワーで会議があります",
    turnId: "t2",
    replyToMessageId: "answer-🌍",
    attachments: FILES.map((name, index) => file(`file-${index}`, name)),
  }),
  message("steered", 5, { author: "user", text: "and this", turnId: "t2", steered: true }),
  message("answer-2", 6, { turnId: "t2", text: "The release train leaves on Thursdays", replyToMessageId: "gone" }),
  message("routine", 7, { author: "system", itemType: "routine-event:created", text: "Routine", turnId: "t3" }),
  message("run", 8, { author: "system", itemType: "routine-run-event:started", text: "Run", turnId: "t3" }),
  message("quiet", 9, { itemType: "routine_quiet_answer", text: "quiet release", turnId: "t3" }),
  message("site", 10, { author: "system", itemType: "hosted-site-event:x", text: "Site", turnId: "t3" }),
  message("setting", 11, { itemType: "setting-link:theme", text: "Open settings", turnId: "t3" }),
  message("same-b", 12, { text: "same time b" }),
  message("same-a", 12, { text: "same time a" }),
  message("queued", 13, {
    author: "user",
    text: "queued release",
    delivery: { id: "d1", status: "queued", position: 1 },
  }),
  message("reset", 14, { author: "system", itemType: "context-reset", text: "Reset" }),
  message("after-1", 15, { author: "user", text: "after the reset", turnId: "t4" }),
  message("exchange", 16, { author: "system", itemType: "agent-exchange", text: "to Ana: release now", turnId: "t4" }),
  message("notice", 17, { author: "system", itemType: "no-answer-notice", text: "No answer", turnId: "t4" }),
  message("after-2", 18, { turnId: "t4", text: "last   release\tanswer\nhere", status: "streaming" }),
];

const snapshotOf = (
  agentId: string,
  threadId: string | null,
  messages: ConversationMessage[],
  activeTurnId: string | null = null,
): ConversationSnapshot => ({ agentId, threadId, activeTurnId, revision: 0, messages });

const tokens = (
  uncachedInput: number | null,
  cachedInput: number | null = 0,
  cacheCreation: number | null = 0,
  output: number | null = 0,
): UsageTokens => ({ uncachedInput, cachedInput, cacheCreation, output });

async function readConversations({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  for (const [agentId, threadId] of [
    ["a1", THREAD],
    ["a1", null],
    ["a2", THREAD],
    ["a1", "nope"],
  ] as const) {
    const name = `${agentId} ${threadId}`;
    await step(`conversation ${name}`, () => database.readConversation(agentId, threadId));
    await step(`runtime ${name}`, () => database.readConversationRuntime(agentId, threadId));
    await step(`runtime again ${name}`, () => database.readConversationRuntime(agentId, threadId));
    await step(`active turn ${name}`, () => database.readActiveTurnId(agentId, threadId));
    await step(`revision ${name}`, () => database.readConversationRevision(agentId, threadId) > 0);
    await step(`page ${name}`, () => database.readConversationPage(agentId, threadId));
    await step(`recovery ${name}`, () => database.readConversationRecoveryMessages(agentId, threadId, null));
  }
  await step("recovery of turn", () => database.readConversationRecoveryMessages("a1", THREAD, "t2"));
  await step("turn", () => database.readTurnConversation("a1", THREAD, "t2"));
  await step("turn none", () => database.readTurnConversation("a1", THREAD, "nope"));
  await step("latest turn", () => database.readLatestTurnId([THREAD, SIDE, 'it\'s "x"']));
  await step("latest turn empty", () => database.readLatestTurnId([]));
  await step("latest turn unknown", () => database.readLatestTurnId(["nope"]));
  await step("turn answers", () => database.readTurnAssistantMessages("a1", "t1"));
  await step("turn answers none", () => database.readTurnAssistantMessages("a2", "t1"));
  await step("running", () => database.readRunningTurnIds());
  await step("sent", () => database.readSentMessageStats());
  await step("changes none", () => database.threadMessageChangeSequence("nope"));
  await step("chosen", () => database.readConversationMessages("a1", THREAD, ["same-a", "ask-1", "nope", "ask-1"]));
  await step("chosen empty", () => database.readConversationMessages("a1", THREAD, []));
  await step("chosen no thread", () => database.readConversationMessages("a1", null, ["ask-1"]));
  await step("of type", () => database.readConversationMessagesOfItemType("a1", THREAD, "commentary"));
  await step("of type in turn", () =>
    database.readTurnMessagesOfItemType("a1", THREAD, "t3", "routine_quiet_answer", 5),
  );
  await step("of type in turn limit", () => database.readTurnMessagesOfItemType("a1", THREAD, "t1", "commentary", 0));
  for (const limit of [1, 2, 3, 100, 0, -3, 2.7, 1000])
    await step(`page limit ${limit}`, () => database.readConversationPage("a1", THREAD, { type: "latest" }, limit));
  await step("page without markers", () =>
    database.readConversationPage("a1", THREAD, { type: "latest" }, 6, EVERY_MARKER),
  );
  for (const { id } of MESSAGES) {
    const messageId = id;
    await step(`around ${id}`, () => database.readConversationPage("a1", THREAD, { type: "around", messageId }, 4));
    const cursor = await step(`cursor ${id}`, () => database.conversationCursorAt(THREAD, id));
    if (cursor)
      await step(`before ${id}`, () =>
        database.readConversationPage("a1", THREAD, { type: "before", cursor }, 3, EVERY_MARKER),
      );
    await step(`count before ${id}`, () => [
      database.conversationCountBefore(THREAD, id),
      database.conversationCountBefore(THREAD, id, EVERY_MARKER),
      database.conversationHasAfter(THREAD, id),
      database.conversationHasAfter(THREAD, id, EVERY_MARKER),
    ]);
    await step(`supported ${id}`, () => [
      database.supportedConversationCursor(THREAD, id),
      database.supportedConversationCursor(THREAD, id, EVERY_MARKER),
      database.supportedConversationCursor(THREAD, id, { excludeRoutineEvents: true }),
    ]);
  }
  await step("around none", () => database.readConversationPage("a1", THREAD, { type: "around", messageId: "nope" }));
  await step("cursor none", () => database.conversationCursorAt(THREAD, "nope"));
  await step("supported none", () => database.supportedConversationCursor(THREAD, null));
  const versionOne = (value: Record<string, string | number> | []) =>
    Buffer.from(JSON.stringify(value)).toString("base64url");
  for (const [name, cursor] of [
    ["v1", versionOne({ version: 1, createdAt: at(4), ordinal: 4, messageId: "ask-2" })],
    ["v1 gone", versionOne({ version: 1, createdAt: at(4), ordinal: 4, messageId: "nope" })],
    ["v3", versionOne({ version: 3, messageId: "ask-2" })],
    ["wrong", "not a cursor"],
    ["empty", ""],
    ["list", versionOne([])],
  ] as const)
    await step(`before cursor ${name}`, () =>
      database.readConversationPage("a1", THREAD, { type: "before", cursor }, 2),
    );
  for (const exclusions of [{}, EVERY_MARKER, { excludeSettingLinks: true }, { excludeRoutineEvents: false }])
    await step(`filter ${JSON.stringify(exclusions)}`, () => stores.markerFilter(exclusions));
}

async function search({ database, step }: Parameters<Scenario<Stores>>[0]) {
  await step("ready before", () => database.isMessageSearchReady());
  await step("backfill 2", () => database.backfillMessageSearchBatch(2));
  await step("search while not ready", () => database.searchConversationMessages("release"));
  await step("backfill rest", () => database.backfillMessageSearchBatch());
  await step("backfill done", () => database.backfillMessageSearchBatch(0));
  await step("ready after", () => database.isMessageSearchReady());
  for (const query of [
    "release",
    "RELEASE",
    "release train",
    "last release",
    "the  release\u00a0train",
    "REVISIÓN 🚀",
    "東京",
    "東京タワー",
    "straße",
    "ΣΑΣ",
    "İstanbul",
    "istanbul",
    "100%",
    "_done_",
    "\\",
    '"q"',
    'a" OR b*',
    "ls\u2028-la",
    "ab",
    "",
    " \t ",
    "nothing here",
  ])
    await step(`search ${JSON.stringify(query)}`, () => database.searchConversationMessages(query));
  await step("search agent", () => database.searchConversationMessages("release", "a2"));
  await step("search empty agent", () => database.searchConversationMessages("release", "", ""));
  await step("search excluded", () =>
    database.searchConversationMessages("release", undefined, undefined, 100, true, new Set(["a1", "x'y"])),
  );
  await step("search side", () => database.searchConversationMessages("release", undefined, undefined, 100, true));
  const first = await step("search page 1", () => database.searchConversationMessages("e", undefined, undefined, 2));
  await step("search page 2", () =>
    database.searchConversationMessages("e", undefined, first.nextCursor ?? undefined, 2),
  );
  for (const cursor of ["wrong", "e30", Buffer.from('{"version":1,"offset":-1}').toString("base64url")])
    await step(`search cursor ${cursor}`, () => database.searchConversationMessages("release", undefined, cursor));
  for (const limit of [0, 1.5, 101]) {
    await step(`search limit ${limit}`, () => database.searchConversationMessages("e", undefined, undefined, limit));
    await step(`plan limit ${limit}`, () => database.prepareMessageSearch("Un  Texto", "a1", undefined, limit));
  }
  await step("plan empty", () => database.prepareMessageSearch("  "));
  for (const query of ["", "informe", "INFORME final", "100%_", "İSTANBUL", "東京", "none", "."])
    await step(`files ${query}`, () => database.searchConversationFiles(query));
  const files = await step("files page 1", () => database.searchConversationFiles("", undefined, 2));
  await step("files page 2", () => database.searchConversationFiles("", files.nextCursor ?? undefined, 2));
  await step("files excluded", () => database.searchConversationFiles("", undefined, 50, new Set(["a1"])));
  await step("files cursor", () => database.searchConversationFiles("", "wrong"));
}

async function readStates({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { reads, listStates } = stores;
  const snapshot = database.readConversation("a1", THREAD);
  const none = { ...snapshot, threadId: null };
  await step("read state none", () => reads.readState("m0", none));
  await step("read thread none", () => reads.readStateForThread("m0", null));
  await step("read no thread row", () => reads.readStateForThread("m0", "nope"));
  database.connection
    .prepare(
      "INSERT OR REPLACE INTO projection_thread_read_baselines (thread_id, through_message_id, initialized_at) VALUES (?, ?, ?)",
    )
    .run(THREAD, "answer-🌍", at(0));
  await step("read state new", () => reads.readState("m1", snapshot));
  await step("read thread new", () => reads.readStateForThread("m2", THREAD));
  await step("read thread again", () => reads.readStateForThread("m2", THREAD));
  await step("list states", () =>
    listStates("m3", [agentOf("a1", THREAD), agentOf("7", null), agentOf("a2", SIDE)], EVERY_MARKER),
  );
  for (const target of ["ask-2", "site", "answer-2", null, "", "after-2", "nope"]) {
    await step(`mark read ${target}`, () => reads.markReadForThread("m2", THREAD, target));
    await step(`mark read supported ${target}`, () => reads.markReadForThread("m3", THREAD, target, EVERY_MARKER));
    await step(`mark snapshot read ${target}`, () => reads.markRead("m1", snapshot, target));
    await step(`mark unread from ${target}`, () => reads.markUnreadForThread("m4", THREAD, target, EVERY_MARKER));
    await step(`mark unread again ${target}`, () => reads.markUnreadForThread("m4", THREAD, target));
  }
  await step("mark read none", () => reads.markReadForThread("m2", null, "x"));
  await step("mark unread none", () => reads.markUnreadForThread("m2", null));
  await step("mark unread first", () => reads.markUnreadForThread("m2", THREAD, "ask-1"));
  await step("mark snapshot unread", () => reads.markUnread("m1", snapshot));
  await step("mark snapshot read excluded", () => reads.markRead("m1", snapshot, "site", EVERY_MARKER));
  await step("adopt", () => reads.adoptMemberState("m3", "m5"));
  await step("adopt keeps", () => reads.adoptMemberState("m1", "m5"));
  await step("adopt same", () => reads.adoptMemberState("m1", "m1"));
  await step("adopted", () => reads.readStateForThread("m5", THREAD));
  database.connection
    .prepare("UPDATE projection_thread_reads SET through_message_id = 'lost' WHERE member_id IN ('m1', 'm2')")
    .run();
  await step("lost cursor", () => reads.readStateForThread("m2", THREAD));
  await step("lost snapshot cursor", () => reads.readState("m1", snapshot));
  await step("read state in rolled back transaction", () => {
    database.connection.exec("BEGIN IMMEDIATE");
    const state = reads.markReadForThread("m2", THREAD, "ask-1");
    const unread = reads.markUnreadForThread("m2", THREAD);
    database.connection.exec("ROLLBACK");
    return [state, unread, reads.readStateForThread("m2", THREAD)];
  });
}

async function history({ database, step }: Parameters<Scenario<Stores>>[0]) {
  const read = (selection: Parameters<OpenBotDatabase["readAgentHistory"]>[2], agentId = "a1", threadId = THREAD) =>
    database.readAgentHistory(agentId, threadId, selection);
  await step("history", () => read({ limit: 50 }));
  await step("history across", () => read({ limit: 50, acrossResets: true }));
  await step("history limit", () => read({ limit: 2, acrossResets: true }));
  await step("history users", () => read({ limit: 50, acrossResets: true, author: "user" }));
  await step("history active", () => read({ limit: 50, acrossResets: true, activeUserMessages: true }));
  await step("history outgoing", () => read({ limit: 50, outgoing: true, notices: true }));
  await step("history before", () => read({ limit: 3, acrossResets: true, before: "answer-2" }));
  await step("history before exchange", () => read({ limit: 3, before: "exchange" }));
  await step("history message", () => read({ limit: 3, acrossResets: true, messageId: "ask-2" }));
  await step("history both", () => read({ limit: 3, acrossResets: true, messageId: "ask-2", before: "answer-2" }));
  await step("history empty ids", () => read({ limit: 1, messageId: "", before: "" }));
  await step("history before reset", () => read({ limit: 3, messageId: "ask-2" }));
  await step("history gone", () => read({ limit: 3, before: "nope" }));
  await step("history other owner", () => read({ limit: 3 }, "a2"));
  await step("history no thread", () => read({ limit: 3 }, "a1", "nope"));
  const steps = [{ id: "s1", kind: "tool", command: "ls \ud83d", startedAt: at(0), endedAt: null, failed: true }];
  const trace = { startedAt: at(0), endedAt: at(4), steps, tokens: 12, costUsd: 1e-7, extra: "kept" };
  const save = database.connection.prepare(
    "UPDATE projection_thread_messages SET message_json = json_set(message_json, '$.trace', json(?)) WHERE message_id = ?",
  );
  save.run(JSON.stringify(trace), "answer-🌍");
  save.run('{"wrong":true}', "answer-2");
  for (const turnId of ["t1", "t2", "t4", "nope"])
    await step(`trace ${turnId}`, () => database.readTurnTrace(THREAD, turnId));
  await step("message with trace", () => database.readTurnConversation("a1", THREAD, "t1"));
}

async function pinsAndSummaries({ database, step }: Parameters<Scenario<Stores>>[0]) {
  const agent = { kind: "agent", agentId: "a2" } as const;
  await step("pin by agent", () => database.pinThreadMessage(THREAD, "ask-1", at(30), agent));
  await step("pin by person", () =>
    database.pinThreadMessage(THREAD, "answer-2", at(31), { kind: "person", sender: { id: "p1", name: "Ana é🚀" } }),
  );
  await step("pin by owner", () =>
    database.pinThreadMessage(THREAD, "same-a", at(31), { kind: "person", sender: null }),
  );
  await step("pin again", () => database.pinThreadMessage(THREAD, "ask-1", at(32), { kind: "person", sender: null }));
  await step("pin unknown", () => database.pinThreadMessage(THREAD, "nope", at(33), agent));
  await step("pins", () => database.pinnedThreadMessages([THREAD, SIDE], 10));
  await step("pins limit", () => database.pinnedThreadMessages([THREAD], 1));
  await step("pins none", () => database.pinnedThreadMessages([], 10));
  await step("pin count", () => [database.pinnedThreadMessageCount(THREAD), database.pinnedThreadMessageCount("nope")]);
  for (const id of ["ask-1", "answer-2", "same-a", "nope", "ask-2"])
    await step(`pinner ${id}`, () => database.threadMessagePinner(THREAD, id));
  await step("unpin", () => database.unpinThreadMessage(THREAD, "ask-1"));
  await step("unpin again", () => database.unpinThreadMessage(THREAD, "ask-1"));
  for (const text of ["release", "東京", "100%", "", "nothing"])
    await step(`containing ${text}`, () => database.threadMessagesContaining(THREAD, text, 3));
  await step("summary none", () => database.latestThreadSummary(THREAD));
  await step("summary", () => database.saveThreadSummary(THREAD, "answer-2", 'Resumen é🚀\u2028"q"\u0000', 42));
  await step("summary latest", () => database.latestThreadSummary(THREAD));
  await step("summary without message", () => database.saveThreadSummary(THREAD, null, "", 0));
  await step("summary latest 2", () => database.latestThreadSummary(THREAD));
  await step("summary unknown thread", () => database.saveThreadSummary("nope", null, "x", 1));
  for (const count of [1.5, 1e21, -3, Number.NaN, 1_234_567]) {
    await step(`summary tokens ${count}`, () => database.saveThreadSummary(SIDE, null, "x", count));
    await step(`summary latest tokens ${count}`, () => database.latestThreadSummary(SIDE)?.estimatedTokens);
  }
}

async function hostedSites({ database, step }: Parameters<Scenario<Stores>>[0]) {
  const details = {
    siteId: "site-1",
    title: "Mi sitio é🚀",
    hostname: "x.openbot.site",
    url: "https://x.openbot.site/",
  };
  const pending: PendingHostedSiteTerminalEvent = {
    agentId: "a1",
    threadId: THREAD,
    turnId: "t1",
    operationId: "op-1",
    action: "publish",
    status: "succeeded",
    details,
    markerCommandId: "hosted-site-event:a1:op-1:succeeded",
    createdAt: at(40),
  };
  const active: ActiveHostedSiteConversationEvent = {
    agentId: "a1",
    threadId: THREAD,
    turnId: "t2",
    createdAt: at(41),
    event: { ...details, siteId: "site-2", action: "replace", status: "running", operationId: "op-2" },
  };
  await step("hosted none", () => [
    database.pendingHostedSiteTerminalEvents(),
    database.activeHostedSiteConversationEvents(),
  ]);
  await step("hosted pending", () => database.recordPendingHostedSiteTerminalEvent(pending));
  await step("hosted pending again", () => database.recordPendingHostedSiteTerminalEvent(pending));
  await step("hosted pending wrong", () =>
    database.recordPendingHostedSiteTerminalEvent({ ...pending, markerCommandId: "x" }),
  );
  await step("hosted failed", () =>
    database.recordPendingHostedSiteTerminalEvent({
      ...pending,
      operationId: "op-3",
      status: "failed",
      details: { siteId: null, title: "T", hostname: null, url: null },
      markerCommandId: "hosted-site-event:a1:op-3:failed",
    }),
  );
  await step("hosted active", () => database.recordActiveHostedSiteConversationEvent(active));
  await step("hosted active wrong", () => database.recordActiveHostedSiteConversationEvent({ ...active, turnId: "" }));
  await step("hosted list", () => [
    database.pendingHostedSiteTerminalEvents(),
    database.activeHostedSiteConversationEvents(),
  ]);
  await step("hosted delete", () => database.deletePendingHostedSiteTerminalEvent("a1", "op-1", "succeeded"));
  await step("hosted delete none", () => database.deletePendingHostedSiteTerminalEvent("a1", "op-1", "cancelled"));
  await step("hosted active delete", () => database.deleteActiveHostedSiteConversationEvent("a1", "op-2"));
  await step("hosted list after", () => [
    database.pendingHostedSiteTerminalEvents(),
    database.activeHostedSiteConversationEvents(),
  ]);
}

async function usage({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { usage } = stores;
  type Sample = Parameters<AgentUsage["record"]>[0];
  const sample = (extra: Partial<Sample> = {}): Sample => ({
    agentId: "a1",
    sessionId: "s1",
    turnId: "t1",
    provider: "codex",
    model: "gpt-5.6-luna",
    counterId: "s1",
    tokens: tokens(1000, 200, 0, 50),
    baseline: false,
    occurredAt: at(100),
    ...extra,
  });
  await step("collection start", () => usage.collectionStartedAt());
  await step("start turn", () => usage.startTurn("a1", "s1", "t1", "codex", "gpt-5.6-luna"));
  await step("start turn again", () => usage.startTurn("a1", "s1", "t1", "codex", "other"));
  await step("turn model", () => [usage.turnModel("a1", "s1", "t1"), usage.turnModel("a1", "s1", "nope")]);
  await step("record", () => usage.record(sample()));
  await step("record again", () => usage.record(sample()));
  await step("record more", () => usage.record(sample({ tokens: tokens(1500, 100, null, 90), turnId: "t2" })));
  await step("record baseline", () => usage.record(sample({ counterId: "s9", baseline: true })));
  await step("record after baseline", () =>
    usage.record(sample({ counterId: "s9", tokens: tokens(1100, 250, 5, 60), baseline: true })),
  );
  await step("record baseline turn", () => usage.record(sample({ counterId: "s8", turnId: "baseline" })));
  await step("record previous", () =>
    usage.record(
      sample({ counterId: "s7", previousTokens: tokens(400, 200, 0, 10), occurredAt: "2026-03-05T23:59:59.999Z" }),
    ),
  );
  await step("record no time", () => usage.record(sample({ counterId: "s6", occurredAt: undefined })));
  await step("record cost", () =>
    usage.record(
      sample({ provider: "claude", model: "claude-opus-4-8[1m]", counterId: "c1", reportedCost: 0.1 + 0.2 }),
    ),
  );
  await step("record cost later", () =>
    usage.record(
      sample({
        provider: "claude",
        model: "claude-opus-4-8[1m]",
        counterId: "c1",
        reportedCost: 1e-7,
        tokens: tokens(2000, 300, 10, 70),
      }),
    ),
  );
  for (const [index, cost] of [0, 0.5, 0.75, null].entries())
    await step(`record separate cost ${index}`, () =>
      usage.record(
        sample({
          provider: "opencode",
          model: "m",
          sessionId: index ? "s1" : "s-new",
          counterId: `o${index}`,
          costCounterId: "cost-1",
          reportedCost: cost,
          zeroCostUnpriced: true,
        }),
      ),
    );
  for (const provider of ["claude", "codex", "grok", "antigravity", "pi", "deepseek", "acp", "nobody"])
    for (const model of ["gpt-5.6-luna", "claude-opus-4-8", "claude-haiku-4-5", "gemini-3.8-pro-high", "grok-5"])
      await step(`record ${provider} ${model}`, () =>
        usage.record(
          sample({
            provider,
            model,
            counterId: `${provider}:${model}`,
            turnId: "t-price",
            tokens: tokens(300_000, 20_000, 1_000, 5_000),
            lastRequestInputTokens: 321_000,
          }),
        ),
      );
  for (const [provider, model, count, last, occurredAt] of [
    ["codex", "gpt-6-luna", tokens(1000, 500, 100, 200), 1600, at(0)],
    ["codex", "gpt-6-luna", tokens(200_000, 100_000, 0, 500), 300_000, at(0)],
    ["codex", "gpt-6-luna", tokens(200_000, 100_000, 0, 500), null, at(0)],
    ["codex", "gpt-6-luna", tokens(100, null, 0, 10), 100, at(0)],
    ["codex", "gpt-café", tokens(1000), 1000, at(0)],
    ["claude", "claude-sonnet-5-5[1m]", tokens(1000, 100, 50, 100), 1150, at(0)],
    ["grok", "grok-4.6", tokens(1000, 0, 10, 10), 1010, at(0)],
    ["antigravity", "gemini-4-argon", tokens(1000, 100, 0, 100), 1100, "2026-12-15T00:00:00.000Z"],
    ["antigravity", "gemini-4-argon", tokens(1000, 100, 0, 100), 1100, "2026-11-15T00:00:00.000Z"],
    ["antigravity", "gemini-4-hydrogen-high", tokens(1000, 100, 0, 100), 1100, at(0)],
  ] as const) {
    const counterId = `price:${model}:${count.uncachedInput}:${last}:${occurredAt}`;
    await step(`price ${counterId}`, () =>
      usage.record(sample({ provider, model, counterId, tokens: count, lastRequestInputTokens: last, occurredAt })),
    );
  }
  for (const [index, requestTokens] of [
    [tokens(200_000, 100_000, 0, 300), tokens(200_000, 100_000, 0, 200)],
    [tokens(250_000, 50_000, 0, 300), tokens(50_000, 50_000, 0, 200)],
    [tokens(1, 1, 0, 1), tokens(null)],
  ].entries())
    await step(`price of requests ${index}`, () =>
      usage.record(
        sample({
          model: "gpt-6-luna",
          counterId: `requests:${index}`,
          tokens: index ? tokens(300_000, 100_000, 0, 500) : tokens(400_000, 200_000, 0, 500),
          requestTokens,
        }),
      ),
    );
  for (const provider of ["claude", "codex", "grok", "opencode", "pi", "inception", "deepseek", "openrouter", "acp"])
    await step(`reported cost ${provider}`, () =>
      usage.record(sample({ provider, model: "any", counterId: `reported:${provider}`, reportedCost: 0.25 })),
    );
  for (const [index, extra] of [
    { author: "user" as const, status: "failed" as const },
    { author: "system" as const },
    { status: "streaming" as const },
    { itemType: "agentMessage" },
    { itemType: "final_answer" },
    { itemType: "commentary" },
    { itemType: "" },
    { author: "user" as const, itemType: "commentary", turnId: undefined },
    { createdAt: "2020-01-01T00:00:00.000Z" },
  ].entries())
    await step(`message usage ${JSON.stringify(extra)}`, () =>
      stores.recordMessage(
        database.connection,
        "a1",
        message(`usage-${index}`, 2_000_000_000, { turnId: "t1", ...extra }),
        "codex",
        "gpt-5.6-luna",
      ),
    );
  await step("record requests", () =>
    usage.record(
      sample({
        counterId: "r1",
        tokens: tokens(300_000, 0, 0, 100),
        requestTokens: [tokens(290_000, 0, 0, 50), tokens(10_000, 0, 0, 50)],
      }),
    ),
  );
  await step("record requests wrong sum", () =>
    usage.record(sample({ counterId: "r2", tokens: tokens(300_000), requestTokens: [tokens(1)] })),
  );
  await step("record zero", () => usage.record(sample({ counterId: "z", tokens: tokens(0, 0, 0, 0) })));
  await step("record wrong tokens", () => usage.record(sample({ counterId: "w", tokens: tokens(-1) })));
  await step("record half token", () => usage.record(sample({ counterId: "w", tokens: tokens(1.5) })));
  for (const count of [Number.NaN, Number.POSITIVE_INFINITY])
    await step(`record tokens ${count}`, () =>
      usage.record(sample({ counterId: `odd-${count}`, tokens: { ...tokens(10), output: count } })),
    );
  await step("reroute", () => usage.reroute("a1", "s1", "t1", "gpt-5.6-sol"));
  const skill = {
    agentId: "a1",
    sessionId: "s1",
    turnId: "t1",
    itemId: "i1",
    provider: "codex",
    model: "gpt-5.6-luna",
    skill: "résumé 🚀",
    tokens: 1234,
    occurredAt: at(200),
  };
  await step("skill", () => usage.recordSkillLoad(skill));
  await step("skill again", () => usage.recordSkillLoad(skill));
  await step("skill no tokens", () => usage.recordSkillLoad({ ...skill, itemId: "i2", tokens: null }));
  await step("skill no price", () => usage.recordSkillLoad({ ...skill, itemId: "i3", model: "x", skill: "b" }));
  await step("skill empty", () => usage.recordSkillLoad({ ...skill, itemId: "i4", skill: "" }));
  await step("skill part of a token", () => usage.recordSkillLoad({ ...skill, itemId: "i5", tokens: 12.5 }));
  for (const [index, occurredAt] of [
    "2026-03-05 10:00",
    "2026-03-05T10:00:00",
    "2026-03-05T10:00:00+05:30",
    "2026-03-05T24:00:00.000Z",
  ].entries())
    await step(`record at ${occurredAt}`, () =>
      usage.record(sample({ agentId: "a-times", counterId: `time-${index}`, occurredAt })),
    );
  for (const turnId of ["t1", "t2", "t-price", "nope"]) {
    await step(`turn usage ${turnId}`, () => usage.readTurn("a1", turnId, at(0)));
    await step(`turn totals ${turnId}`, () => usage.readTurnTotals("a1", turnId, at(0)));
  }
  await step("turn usage later", () => usage.readTurn("a1", "t1", at(9999)));
  const range = { startDate: "2026-03-03", endDate: "2026-03-07" };
  for (const timeZone of ["UTC", "America/New_York", "Asia/Kathmandu", "Pacific/Kiritimati"])
    await step(`report ${timeZone}`, () => stores.usageReport({ ...range, timeZone }));
  await step("report odd times", () => {
    const { totals } = stores.agentReport({ agentId: "a-times", ...range, timeZone: "UTC" });
    return [totals.processedTokens, totals.uncachedInput, totals.output];
  });
  await step("report agent", () => stores.agentReport({ agentId: "a1", ...range, timeZone: "UTC" }));
  await step("report other agent", () => stores.agentReport({ agentId: "nope", ...range, timeZone: "UTC" }));
  await step("report one day", () =>
    stores.usageReport({ startDate: "2026-03-04", endDate: "2026-03-04", timeZone: "UTC" }),
  );
  await step("report wrong range", () =>
    stores.usageReport({ startDate: "2026-03-05", endDate: "2026-03-04", timeZone: "UTC" }),
  );
  await step("report wrong zone", () => stores.usageReport({ ...range, timeZone: "Mars/Base" }));
  database.connection
    .prepare("UPDATE agent_usage_records SET tokens_json = '{\"uncachedInput\":-1}' WHERE turn_id = 't2'")
    .run();
  await step("report damaged", () => stores.usageReport({ ...range, timeZone: "UTC" }));
  await step("turn usage damaged", () => usage.readTurn("a1", "t2", at(0)));
}

async function storage({ stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { storage } = stores;
  await step("storage threads", () => storage.threads());
  await step("storage threads of agent", () => storage.threads("a2"));
  await step("storage threads none", () => storage.threads("nope"));
  await step("storage size", () => [storage.threadSize(THREAD), storage.threadSize("nope")]);
  await step("storage placements", () => storage.placementPage("", 500));
  const page = await step("storage page 1", () => storage.placementPage("", 3));
  await step("storage page 2", () => storage.placementPage(page.nextId ?? "", 3));
  await step("storage page end", () => storage.placementPage("zzzz", 3));
}

async function deleteMessages({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { connection } = database;
  const { deletions, reads } = stores;
  await step("ids", () => database.threadMessageIds(THREAD));
  await step("deleted none", () => database.deletedConversationMessageIds(THREAD));
  await step("read before delete", () => reads.markReadForThread("m9", THREAD, "answer-2"));
  await step("pin before delete", () =>
    database.pinThreadMessage(THREAD, "answer-2", at(50), { kind: "person", sender: null }),
  );
  connection
    .prepare(
      `INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json)
       VALUES (?, 'seed', 'thread', ?, 'seed', ?, ?)`,
    )
    .run(
      "seed-event",
      THREAD,
      at(1),
      '{"z":1,"appendedMessage":{"id":"answer-2"},"b":1e21,"half":"\\ud83d","streamedMessage":{"id":"x"},"a":0.1}',
    );
  await step("delete one", () => deletions.recordDeletedThreadMessage(connection, THREAD, "answer-2", at(60)));
  await step("delete one again", () => deletions.recordDeletedThreadMessage(connection, THREAD, "answer-2", at(61)));
  await step("delete unknown", () => deletions.recordDeletedThreadMessage(connection, THREAD, 'no"pe', at(62)));
  await step("deleted", () => database.deletedConversationMessageIds(THREAD));
  await step("is deleted", () => [
    deletions.isDeletedThreadMessage(connection, THREAD, "answer-2"),
    deletions.isDeletedThreadMessage(connection, THREAD, "ask-1"),
  ]);
  await step("without deleted", () =>
    deletions.withoutDeletedMessages(connection, THREAD, [{ id: "answer-2" }, { id: "b" }]),
  );
  await step("without none", () => deletions.withoutDeletedMessages(connection, THREAD, []));
  await step("read after delete", () => reads.readStateForThread("m9", THREAD));
  await step("delete rolled back", () => {
    connection.exec("BEGIN IMMEDIATE");
    deletions.recordDeletedThreadHistory(connection, THREAD, at(70));
    const during = database.deletedConversationMessageIds(THREAD).size;
    connection.exec("ROLLBACK");
    return [during, database.deletedConversationMessageIds(THREAD).size, database.pinnedThreadMessageCount(THREAD)];
  });
  await step("delete history", () => deletions.recordDeletedThreadHistory(connection, SIDE, at(71)));
  await step("deleted history", () => database.deletedConversationMessageIds(SIDE));
}

async function halfEmoji({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { connection } = database;
  const insert = connection.prepare(
    `INSERT INTO projection_thread_messages
       (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
     VALUES (?, ?, 'h1', 'assistant', 'completed', NULL, ?, ?, ?, 0)`,
  );
  const legacy = {
    id: "old-1",
    author: "assistant",
    exchange: {
      direction: "incoming",
      messageId: "m1",
      senderBotId: "a1",
      recipientBotIds: ["a2"],
      replyToMessageId: null,
      deliveries: [{ id: "d1", recipientBotId: "a2", status: "completed", position: null, error: null }],
    },
    trace: { steps: "wrong" },
    routine: { routineId: "r1", runId: "r2", name: "🚀".repeat(41), scheduledFor: at(1) },
    replyToMessageId: "",
    text: "old shape",
    createdAt: at(300),
    status: "completed",
  };
  for (const [index, text] of [
    `{"id":"half-1","author":"assistant","text":"half \\ud83d and \\ude80","createdAt":"${at(301)}","status":"completed"}`,
    JSON.stringify(legacy),
  ].entries())
    insert.run("thread-half", index ? "old-1" : "half-1", at(301 - index), 900 + index, text);
  stores.refreshOrder(connection, "thread-half");
  await step("half answers", () => database.readTurnAssistantMessages("a3", "h1"));
  await step("half conversation", () => database.readConversation("a3", "thread-half"));
  await step("half page", () => database.readConversationPage("a3", "thread-half"));
  await step("half runtime", () => database.readConversationRuntime("a3", "thread-half"));
  await step("half containing", () => database.threadMessagesContaining("thread-half", "half", 3));
  await step("legacy containing", () => database.threadMessagesContaining("thread-half", "old", 3));
  await step("half read state", () => stores.reads.readStateForThread("m1", "thread-half"));
  await step("half history", () => database.readAgentHistory("a3", "thread-half", { limit: 5 }));
  connection
    .prepare("UPDATE projection_thread_messages SET message_json = '{\"id\":1}' WHERE message_id = 'old-1'")
    .run();
  await step("damaged conversation", () => database.readConversation("a3", "thread-half"));
  await step("damaged page", () => database.readConversationPage("a3", "thread-half"));
}

const BLOCK = {
  version: 1,
  blockId: "b1",
  spec: { type: "quick_replies", options: [{ id: "yes", label: "Yes é🚀" }] },
  state: { status: "pending" },
};

const ODD_FIELDS: Record<string, string> = {
  plain: '"text":"plain"',
  reaction: '"reaction":"👍🏽"',
  "reaction word": '"reaction":"ok"',
  "two emoji": '"reaction":"👍👍"',
  "no reaction": '"reaction":null',
  reactions:
    '"reactions":[{"emoji":"🎉","actor":{"kind":"user"}},{"emoji":"👍","actor":{"kind":"agent","agentId":"a1"}}]',
  "wrong reactions": '"reactions":[{"emoji":"🎉","actor":{"kind":"user"}},{"emoji":"x","actor":{"kind":"user"}}]',
  "block without spec": '"uiBlock":{"id":"b1","status":"pending"}',
  block: `"uiBlock":${JSON.stringify(BLOCK)}`,
  "wrong block": `"uiBlock":${JSON.stringify({ ...BLOCK, spec: { ...BLOCK.spec, options: [] } })}`,
  "deep field": `"extra":${"[".repeat(400)}${"]".repeat(400)}`,
  "large number": '"extra":[1E400,-1E400,1e21,0.10,-0]',
  "large size":
    '"attachments":[{"id":"f","name":"n","size":1E400,"mimeType":"","kind":"file","previewKind":"none","previewUrl":null}]',
  "last key wins": '"status":"wrong","status":"failed"',
  "escaped key": '"it\\u0065mType":"plan"',
  "half key": '"\\ud83d":"\\ud83d"',
  "half id": '"turnId":"\\ud83d"',
  "private character": '"text":"\u{10f83d}"',
};

const ODD_TIMES: Record<string, string> = {
  garbage: "garbage",
  empty: "",
  space: "2026-03-08 10:00",
  "no zone": "2026-03-06T10:00:00",
  offset: "2026-03-07T10:00:00+05:30",
  english: "Mon, 09 Mar 2026 10:00:00 GMT",
  "end of day": "2026-03-04T24:00:00.000Z",
  strict: "2026-03-10T10:00:00.000Z",
  year: "2025",
};

async function oddMessages({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const { connection } = database;
  const thread = "thread-half";
  const save = (id: string, createdAt: string, fields: string) => {
    connection.prepare("DELETE FROM projection_thread_messages WHERE thread_id = ?").run(thread);
    add(id, createdAt, fields, 0);
  };
  const add = (id: string, createdAt: string, fields: string, ordinal: number) =>
    connection
      .prepare(
        `INSERT INTO projection_thread_messages
           (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
         VALUES (?, ?, 'h1', 'assistant', 'completed', NULL, ?, ?, ?, 0)`,
      )
      .run(
        thread,
        id,
        createdAt,
        ordinal,
        `{"id":"${id}","author":"assistant","text":"odd words","createdAt":"${createdAt}","status":"completed",${fields}}`,
      );
  const reads: Record<string, () => unknown> = {
    conversation: () => database.readConversation("a3", thread).messages,
    answers: () => database.readTurnAssistantMessages("a3", "h1"),
    page: () => database.readConversationPage("a3", thread).messages,
    history: () => database.readAgentHistory("a3", thread, { limit: 5 }).messages,
    containing: () => database.threadMessagesContaining(thread, "odd", 3),
    search: () => database.searchConversationMessages("odd words", "a3").results,
  };
  for (const [name, fields] of Object.entries(ODD_FIELDS)) {
    save("odd", at(400), fields);
    stores.refreshOrder(connection, thread);
    for (const [read, run] of Object.entries(reads)) await step(`odd ${name} ${read}`, run);
  }
  connection.prepare("DELETE FROM projection_thread_messages WHERE thread_id = ?").run(thread);
  for (const [index, [name, createdAt]] of Object.entries(ODD_TIMES).entries())
    add(name, createdAt, `"turnId":"turn ${name}"`, index);
  await step("odd times", () => database.readConversation("a3", thread).messages.map(({ id }) => id));
}

async function largeThread({ database, stores, step }: Parameters<Scenario<Stores>>[0]) {
  const threadId = "thread-2";
  const messages = Array.from({ length: 150 }, (_, index) =>
    message(`many-${String((index * 7) % 150).padStart(3, "0")}`, 1000 + Math.floor(index / 3), {
      text: index === 90 ? "ñ🚀".repeat(10_000) : `row ${index}`,
      author: index % 5 ? "assistant" : "user",
      turnId: `turn-${Math.floor(index / 5)}`,
    }),
  );
  await step("save large", () =>
    database.persistConversation(snapshotOf("a2", threadId, messages), "seeded", {}, "seed-large"),
  );
  const ids = (page: { messages: ConversationMessage[]; pageInfo: object }) => [
    page.messages.map(({ id }) => id).join(),
    page.pageInfo,
  ];
  await step("large latest", () => ids(database.readConversationPage("a2", threadId)));
  await step("large around", () =>
    ids(database.readConversationPage("a2", threadId, { type: "around", messageId: "many-007" }, 75)),
  );
  await step("large length", () => {
    const { messages: all } = database.readConversation("a2", threadId);
    return [all.length, Math.max(...all.map(({ text }) => text.length)), all[0]?.id, all.at(-1)?.id];
  });
  await step("large unread", () => stores.reads.readStateForThread("m1", threadId));
  await step("large marked", () => stores.reads.markReadForThread("m1", threadId, "many-100"));
  await step("large search", () => database.searchConversationMessages("row 14", "a2", undefined, 5));
  await step("large before", () => database.conversationCountBefore(threadId, "many-100"));
}

export const scenario: Scenario<Stores> = async (context) => {
  const { database, stores, step } = context;
  const { connection } = database;
  await step("empty running", () => database.readRunningTurnIds());
  await step("empty sent", () => database.readSentMessageStats());
  await step("empty search", () => database.searchConversationMessages("release"));
  await step("empty files", () => database.searchConversationFiles(""));
  const agents = [agentOf("a1", THREAD), agentOf("a2", "thread-2", "claude"), agentOf("a3", "thread-half")];
  await step("agents", () => database.replaceAgents("seed-agents", agents, "agents.seeded"));
  await step("save", () =>
    database.persistConversation(snapshotOf("a1", THREAD, MESSAGES, "t4"), "seeded", {}, "seed-1"),
  );
  await step("save 2", () =>
    database.persistConversation(
      snapshotOf("a2", "thread-2", [message("b1", 20, { text: "release two" }), message("b2", 21, { author: "user" })]),
      "seeded",
      {},
      "seed-2",
    ),
  );
  connection
    .prepare(
      `INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
       VALUES (?, 'a1', 'Side é🚀', ?, ?, 0)`,
    )
    .run(SIDE, at(0), at(0));
  await step("save side", () =>
    database.persistConversation(
      snapshotOf("a1", SIDE, [message("side-1", 25, { text: "side release", attachments: [file("s:1", "side.txt")] })]),
      "seeded",
      {},
      "seed-3",
    ),
  );
  await readConversations(context);
  await search(context);
  await readStates(context);
  await history(context);
  await pinsAndSummaries(context);
  await hostedSites(context);
  await storage(context);
  await usage(context);
  await deleteMessages(context);
  await halfEmoji(context);
  await oddMessages(context);
  await largeThread(context);
  await step("no open transaction", () => connection.isTransaction);
  await step("filter", () => stores.markerFilter({}));
};
