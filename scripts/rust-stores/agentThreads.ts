import type { AttachmentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import { Effect, Result } from "effect";
import { AgentHistoryTransfer, type HistoryFile } from "../../src/backend/agent-history-transfer";
import {
  type AgentThreadRecord,
  type AgentThreadStore,
  agentThreadStore,
  messageCopies,
} from "../../src/backend/agent-threads/agent-thread-store";
import { decodeConversationMessageJson } from "../../src/backend/database/database-rows";
import { withTransaction } from "../../src/backend/database/sqlite-transaction";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";
import { type Scenario, unordered } from "./recorder";

type TransferOptions = ConstructorParameters<typeof AgentHistoryTransfer>[0];
type Ids = readonly (readonly [string, string])[];

export interface Stores {
  readonly threads: AgentThreadStore;
  readonly source: (threadId: string, messageId: string) => ConversationMessage[] | null;
  readonly copied: (
    messages: readonly ConversationMessage[],
    files: readonly (readonly [string, AttachmentSummary])[],
  ) => ConversationMessage[];
  readonly routineCopies: (message: ConversationMessage, routineIds: Ids, runIds: Ids) => ConversationMessage;
  readonly transfer: (options: Omit<TransferOptions, "database" | "threads">) => AgentHistoryTransfer;
}

export function stores(database: OpenBotDatabase): Stores {
  const threads = agentThreadStore(database);
  return {
    threads,
    source: (threadId, messageId) =>
      threads.branchSource(threadId, messageId)?.map(decodeConversationMessageJson) ?? null,
    copied: (messages, files) => messageCopies.copiedMessages(messages, Object.fromEntries(files)),
    routineCopies: (message, routineIds, runIds) =>
      messageCopies.routineCopies(message, Object.fromEntries(routineIds), Object.fromEntries(runIds)),
    transfer: (options) => new AgentHistoryTransfer({ ...options, database, threads }),
  };
}

const file = (id: string, extra: Partial<AttachmentSummary> = {}): AttachmentSummary => ({
  id,
  name: `${id} ñ 🚀.txt`,
  size: 3,
  kind: "file",
  mimeType: "text/plain",
  previewKind: "text",
  previewUrl: null,
  ...extra,
});

const at = (second: number) => `2026-01-02T03:04:${String(second).padStart(2, "0")}.000Z`;

const message = (id: string, extra: Partial<ConversationMessage> = {}): ConversationMessage => ({
  id,
  author: "user",
  text: `Texto ${id} 🚀`,
  createdAt: at(1),
  status: "completed",
  source: "user",
  ...extra,
});

const routine = { routineId: "r1", runId: "run-1", name: "Diaria", scheduledFor: at(1) };

const CONVERSATION: readonly ConversationMessage[] = [
  message("m1", { text: "a\u2028b\u2029c \u0000 “ñ”" }),
  message("m2", {
    author: "assistant",
    source: "assistant",
    createdAt: at(2),
    turnId: "t1",
    replyToMessageId: "m1",
    attachments: [file("f1"), file("f2", { kind: "image", width: 12, height: 2 })],
    reactions: [],
    reaction: null,
    steered: true,
  }),
  message("m3", {
    author: "agent",
    source: "agent",
    createdAt: at(3),
    senderAgentId: "a2",
    replyToMessageId: "gone",
    voiceRecording: file("v1", { mimeType: "audio/webm", previewKind: "none" }),
    itemType: "commentary",
  }),
  message("m4", {
    author: "system",
    source: "routine",
    createdAt: at(4),
    status: "streaming",
    replyToMessageId: null,
    delivery: { id: "d1", status: "queued", position: 1 },
    routine,
    itemType: "routine-run-event:succeeded:r1:run-1",
  }),
  message("m5", { createdAt: at(5), text: "half \ud83d", attachments: [] }),
];

export const scenario: Scenario<Stores> = async ({ database, stores, step }) => {
  const { threads, source, copied, routineCopies, transfer } = stores;
  const { connection } = database;
  const agents = ["a1", "a2", "b1", "b2", "b3"].map((id) => ({
    ...{ id, name: id, title: "", description: "", notifications: true, provider: "codex", model: "gpt-6-luna" },
    ...{ reasoningEffort: "low", access: "full", computerUse: true, threadId: `main-${id}`, workspacePath: `/${id}` },
    ...{ preview: "", updatedAt: null, avatarSeed: id, avatarHue: null, avatarUrl: null },
  }));
  database.replaceAgents("seed", JSON.parse(JSON.stringify(agents)), "agents.seeded");
  const converse = (agentId: string, threadId: string, changedMessages: ConversationMessage[]) =>
    database.persistConversationChanges({
      agentId,
      threadId,
      activeTurnId: null,
      changedMessages,
      eventType: "conversation.changed",
    });

  for (const [name, input] of Object.entries({
    plain: { agentId: "a1", origin: "user", title: "Título 🚀 \u2028 \u0000", titleSource: "auto" },
    agent: { agentId: "a1", origin: "agent", title: "", titleSource: "agent" },
    routine: { agentId: "a1", origin: "agent", title: "Rutina", titleSource: "agent", routineId: "r1" },
    "same routine": { agentId: "a1", origin: "agent", title: "Rutina", titleSource: "agent", routineId: "r1" },
    "same routine of another agent": {
      agentId: "a2",
      origin: "agent",
      title: "Rutina",
      titleSource: "agent",
      routineId: "r1",
    },
    "half emoji": { agentId: "a2", origin: "user", title: "x \ud83d y", titleSource: "auto" },
  } as const))
    await step(`create ${name}`, () => threads.create(input));
  const all = await step("list", () => threads.list("a1"));
  const other = threads.list("a2").at(-1);
  const [recentThread, middle, oldest] = all;
  const pick = (thread: AgentThreadRecord | undefined) => thread?.threadId ?? "";
  const [t1, t2, t3, t4] = [oldest, middle, recentThread, other].map(pick);
  const ids = [t1 ?? "", t2 ?? "", t3 ?? "", t4 ?? ""] as const;

  await step("task", () => [threads.task(ids[0]), threads.task("nope"), threads.task("")]);
  await step("task for thread", () => [threads.taskForThread(ids[1]), threads.taskForThread("nope")]);
  await step("thread for routine", () => [
    threads.threadForRoutine("a1", "r1"),
    threads.threadForRoutine("a1", "nope"),
    threads.threadForRoutine("a3", "r1"),
  ]);
  await step("list of nobody", () => threads.list("nobody"));

  connection
    .prepare("UPDATE projection_agent_threads SET legacy_task_id = 'legacy-1', routine_id = NULL WHERE thread_id = ?")
    .run(ids[1]);
  await step("legacy task", () => [threads.task("legacy-1"), threads.task(ids[1]), threads.taskForThread("legacy-1")]);
  await step("task ids", () => [
    threads.openTaskIds("a1"),
    threads.taskIdsForAgent("a1"),
    threads.threadIdsForAgent("a1"),
    threads.titles("a1"),
    threads.titles("nobody"),
  ]);
  await step("execution threads", () => [threads.executionThreads(), threads.openExecutionThreads()]);

  await step("rename", () => threads.rename(ids[0], "Nombre “ñ” 🚀"));
  await step("retitle after rename", () => threads.retitle(ids[0], "Nope"));
  await step("retitle", () => threads.retitle(ids[1], "Otro \ud83d"));
  await step("rename unknown", () => threads.rename("nope", "x"));
  await step("outcome", () => threads.setOutcome("legacy-1", "completed"));
  await step("another outcome", () => threads.setOutcome(ids[0], "failed"));
  await step("outcome of nothing", () => threads.setOutcome("nope", "interrupted"));
  await step("bad outcome", () => threads.setOutcome(ids[0], JSON.parse('"maybe"')));
  await step("error", () => {
    threads.setError(ids[0], "Falló 🚀");
    threads.setError("legacy-1", "x");
    threads.setError("nope", "x");
  });
  await step("after changes", () => threads.list("a1"));
  await step("clear error", () => threads.setError("legacy-1", null));
  await step("touch", () => threads.touch(ids[0]));
  await step("close", () => threads.close("legacy-1"));
  await step("close another", () => threads.close(ids[2]));
  await step("close unknown", () => threads.close("nope"));
  await step("after close", () => [
    threads.list("a1"),
    threads.openTaskIds("a1"),
    threads.taskIdsForAgent("a1"),
    threads.openExecutionThreads(),
  ]);
  await step("archived", () => threads.archivedPage("a1", null, 10));
  const page = await step("archived first", () => threads.archivedPage("a1", null, 1));
  const position = { updatedAt: page[0]?.updatedAt ?? "", threadId: pick(page[0]) };
  await step("archived next", () => threads.archivedPage("a1", position, 1));
  await step("archived none", () => threads.archivedPage("a1", { updatedAt: "", threadId: "" }, 1));
  await step("recent", () => threads.recent("a1", null, 10));
  await step("recent limit", () => threads.recent("a1", null, 0));
  await step("recent since", () => threads.recent("a1", position.updatedAt, 10));
  await step("recent before", () => threads.recent("a1", null, 10, position));
  await step("recent future", () => threads.recent("a1", "2999-01-01T00:00:00.000Z", 10));
  await step("reopen", () => threads.reopen("legacy-1"));
  await step("after reopen", () => threads.task("legacy-1"));

  await step("converse", () => converse("a1", ids[0], [...CONVERSATION]));
  await step("converse others", () => [
    converse("a1", ids[1], [message("w1", { itemType: "agent_welcome" }), message("w2", { author: "assistant" })]),
    converse("a1", ids[2], [message("c1", { itemType: "channel_resume" })]),
    converse("a2", ids[3], [message("same"), message("other", { createdAt: at(0) })]),
  ]);
  await step("with user messages", () => [
    unordered([...threads.threadIdsWithUserMessages(ids)]),
    [...threads.threadIdsWithUserMessages([])],
    [...threads.threadIdsWithUserMessages(["nope"])],
  ]);

  for (const id of ["m1", "m3", "m5", "nope"]) await step(`branch source ${id}`, () => source(ids[0], id));
  await step("branch source of another thread", () => source(ids[1], "m1"));
  await step("branch for nothing", () => threads.branchFor("a1", "q1"));
  const branchInput = (requestId: string, messages: ConversationMessage[]) => ({
    agentId: "a1",
    requestId,
    threadId: `openbot-thread-${requestId}`,
    title: "Rama 🚀",
    sourceThreadId: ids[0],
    sourceMessageId: "m3",
    messages,
  });
  await step("branch", () => threads.branch(branchInput("q1", CONVERSATION.slice(0, 3))));
  await step("branch again", () => threads.branch(branchInput("q1", CONVERSATION.slice(0, 1))));
  await step("branch for", () => [
    threads.branchFor("a1", "q1"),
    threads.branchFor("a2", "q1"),
    threads.branchFor("a1", "q2"),
  ]);
  await step("branch empty", () => threads.branch(branchInput("q2", [])));
  await step("branch of a gone agent", () =>
    threads.branch({ ...branchInput("q3", [...CONVERSATION]), agentId: "a9" }),
  );
  await step("branch over an existing thread", () =>
    threads.branch({ ...branchInput("q4", [...CONVERSATION]), threadId: ids[0] }),
  );
  await step("branch repeated message", () => threads.branch(branchInput("q5", [message("x"), message("x")])));
  await step("branch in a transaction", () =>
    withTransaction(connection, () => {
      threads.branch(branchInput("q6", [message("x")]));
      threads.create({ agentId: "a6", origin: "user", title: "Gone", titleSource: "auto" });
      throw new Error("stop");
    }),
  );
  await step("after the rollback", () => [threads.branchFor("a1", "q6"), threads.list("a6")]);
  await step("create refused", () => {
    connection.exec(
      "CREATE TEMP TRIGGER refuse BEFORE INSERT ON projection_agent_threads BEGIN SELECT RAISE(ABORT, 'disk refused'); END",
    );
    try {
      threads.create({ agentId: "a6", origin: "user", title: "Gone", titleSource: "auto" });
    } finally {
      connection.exec("DROP TRIGGER refuse");
    }
  });
  await step("nothing stored", () => threads.threadIdsForAgent("a6"));

  const newFile = file("new-1", { name: "copia.txt", size: 9 });
  await step("copied", () =>
    copied(CONVERSATION, [
      ["f1", newFile],
      ["v1", file("new-2")],
      ["nope", newFile],
    ]),
  );
  await step("copied none", () => copied([], []));
  await step("copied twice the same id", () => copied([message("x"), message("x", { replyToMessageId: "x" })], []));
  await step("copied reply forward", () => copied([message("x", { replyToMessageId: "y" }), message("y")], []));

  const routineIds: Ids = [
    ["r1", "new-routine"],
    ["empty", ""],
  ];
  const runIds: Ids = [["run-1", "new-run"]];
  const noted = (extra: Partial<ConversationMessage>) => message("n", { source: "routine", ...extra });
  for (const [name, sample] of Object.entries({
    "routine and event": CONVERSATION[3] ?? message("n"),
    "other run": noted({ routine: { ...routine, runId: "other" }, itemType: "routine-run-event:failed:r1:other" }),
    "unknown routine": noted({
      routine: { ...routine, routineId: "r2" },
      itemType: "routine-run-event:failed:r2:run-1",
    }),
    "empty routine": noted({
      routine: { ...routine, routineId: "empty" },
      itemType: "routine-run-event:failed:empty:run-1",
    }),
    "bad status": noted({ itemType: "routine-run-event:nope:r1:run-1" }),
    "too many parts": noted({ itemType: "routine-run-event:failed:r1:run-1:x" }),
    "no run": noted({ itemType: "routine-run-event:failed:r1:" }),
    "prefix only": noted({ itemType: "routine-run-event:" }),
    "other type": noted({ itemType: "commentary" }),
    plain: message("n", { text: "\u2028 🚀" }),
  }))
    await step(`routine copies ${name}`, () => routineCopies(sample, routineIds, runIds));
  await step("routine copies too long", () =>
    routineCopies(CONVERSATION[3] ?? message("n"), [["r1", "r".repeat(400)]], [["run-1", "s".repeat(400)]]),
  );

  const events: string[] = [];
  let refused = false;
  const taken = (id: string): Effect.Effect<AttachmentSummary, { readonly cause: Error }> =>
    refused ? Effect.fail({ cause: new Error("no space") }) : Effect.succeed(file(id, { size: 7 }));
  const mailbox = JSON.parse("{}");
  Object.assign(mailbox, {
    resolveAttachment: (id: string) =>
      id === "f1" ? Effect.succeed({ id, path: "/f1" }) : Effect.fail({ cause: new Error("gone") }),
    stageGeneratedCopy: (input: { sourcePath: string; ownerThreadId: string }) => {
      events.push(`stage ${JSON.stringify(input)}`);
      return taken(`copy-of-${input.sourcePath.slice(1)}`);
    },
    persistGeneratedAttachmentsWith: (staged: string[], event: string, run: () => unknown) => {
      events.push(`persist ${staged.join()} ${event}`);
      return run();
    },
    discardStagedGeneratedAttachments: (staged: string[]) => {
      events.push(`discard ${staged.join()}`);
      return Effect.void;
    },
  });
  const history = transfer({
    mailbox,
    mainThread: (agentId) => {
      if (agentId === "broken") throw new Error("No main thread.");
      return `main-${agentId}`;
    },
    registerTaskThread: (agentId, threadId) => events.push(`register ${agentId} ${threadId}`),
  });
  const finish = async <Value>(effect: Effect.Effect<Value, { readonly cause: unknown }>) => {
    const result = await Effect.runPromise(Effect.result(effect));
    if (Result.isFailure(result)) throw result.failure.cause;
    return { result: result.success, events: events.splice(0) };
  };

  await step("history", () => history.readThreads("a1", ids[3]));
  await step("history without main", () => history.readThreads("a2", null));
  await step("history empty main", () => history.readThreads("a2", ""));
  await step("history of nobody", () => history.readThreads("nobody", "nope"));
  await step("resolve file", () => finish(history.resolveFile("f1")));
  await step("resolve file gone", () => finish(history.resolveFile("f2")));

  const files = new Map<string, HistoryFile>([
    ["f1", { path: "/f1", name: "uno", mimeType: "text/plain" }],
    ["v1", { path: "/v1", name: "voz", mimeType: "audio/webm" }],
  ]);
  const base = { title: "", titleSource: "auto", origin: "user", archived: false, routineId: null } as const;
  const load = (agentId: string, thread: Partial<Parameters<typeof history.importThread>[0]["thread"]>) =>
    finish(
      history.importThread({
        agentId,
        thread: { ...base, main: false, messages: [...CONVERSATION], ...thread },
        files,
        agentIds: new Map([
          ["a2", "b2"],
          ["a3", ""],
        ]),
        routineIds: new Map(routineIds),
        runIds: new Map(runIds),
      }),
    );
  await step("import main", () => load("b1", { main: true }));
  await step("import by the user", () => load("b1", { title: "Mío 🚀", titleSource: "user", archived: true }));
  await step("import routine", () =>
    load("b1", { title: "R", titleSource: "agent", origin: "agent", routineId: "r1" }),
  );
  await step("import other routine", () => load("b1", { title: "R", origin: "agent", routineId: "r2", messages: [] }));
  await step("import senders", () =>
    load("b1", {
      messages: [
        message("s1", { senderAgentId: "a3" }),
        message("s2", { senderAgentId: "a4", itemType: "x" }),
        message("s3", { senderAgentId: "a2", itemType: "x" }),
        message("s4", {
          exchange: {
            direction: "incoming",
            messageId: "e1",
            senderAgentId: "a2",
            recipientAgentIds: ["a1"],
            replyToMessageId: null,
            deliveries: [],
          },
          itemType: "x",
          turnId: "t",
          steered: true,
        }),
      ],
    }),
  );
  await step("import many", async () => {
    const messages = Array.from({ length: 201 }, (_, index) =>
      message(`x${index}`, {
        createdAt: at(index % 60),
        attachments: index % 200 === 0 ? [file("f1"), file("f1")] : [],
      }),
    );
    const { events: calls } = await load("b2", { messages });
    return calls;
  });
  await step("import broken main", () => load("broken", { main: true }));
  refused = true;
  await step("import refused", () => load("b3", { main: true }));
  await step("events after refused", () => events.splice(0));
  refused = false;
  await step("imported", () => history.readThreads("b1", "main-b1"));
  await step("nothing imported", () => history.readThreads("b3", "main-b3"));

  connection
    .prepare("INSERT INTO projection_attachments VALUES (?, 'message', 'm1', 'n', '/n', '{}', 't', 0)")
    .run(`${ids[0]}:x`);
  await step("delete", () => threads.delete(ids[0]));
  await step("delete again", () => threads.delete(ids[0]));
  await step("delete legacy", () => threads.delete("legacy-1"));
  await step("delete in a transaction", () =>
    withTransaction(connection, () => {
      threads.delete(ids[2]);
      throw new Error("stop");
    }),
  );
  await step("after delete", () => threads.list("a1"));
  await step("delete for agent", () => threads.deleteForAgent("b1"));
  await step("delete for another agent", () => threads.deleteForAgent("b2"));
  await step("delete for nobody", () => threads.deleteForAgent("nobody"));

  await step("many threads", () => {
    const store = connection.prepare("UPDATE projection_agent_threads SET updated_at = ? WHERE thread_id = ?");
    for (let index = 0; index < 60; index += 1) {
      const thread = threads.create({ agentId: "a7", origin: "user", title: `T${index}`, titleSource: "auto" });
      store.run(at(index), thread.threadId);
    }
    return threads.list("a7").map(({ title }) => title);
  });
  await step("many recent", () => threads.recent("a7", at(30), 5).map(({ title }) => title));
  await step("delete many", () => threads.deleteForAgent("a7"));
};
