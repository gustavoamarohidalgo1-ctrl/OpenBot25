import { createHash } from "node:crypto";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { AgentProviderId, ConversationMessage, McpServerConfig } from "@openbot/contracts/ipc";
import { Duration, Effect } from "effect";
import type { AgentProvider } from "../../src/backend/agent-client";
import { databaseRows } from "../../src/backend/database/database-rows";
import type { DeliveryContext } from "../../src/backend/mailbox-store";
import { McpServerError, McpServerStore } from "../../src/backend/mcp-server-store";
import { type MessagingHistoryStore, messagingHistoryStore } from "../../src/backend/messaging/messaging-history-store";
import type { ContextEntry, InboundFile } from "../../src/backend/messaging/messaging-types";
import { OpenBotDatabase } from "../../src/backend/openbot-database";
import type { ThreadItem } from "../../src/backend/protocol";
import type { ProviderHistoryFragment, ProviderHistoryRequest } from "../../src/backend/provider-history";
import { compactImportedProviderHistory, importProviderHistory } from "../../src/backend/provider-history-import";
import { providerHistoryPersistence } from "../../src/backend/provider-history-persistence";
import type { Scenario } from "./recorder";

export interface HistoryImport {
  readonly provider: AgentProviderId;
  readonly sessionId: string;
  readonly threadId: string;
  readonly agentId: string;
  readonly retired?: boolean;
  readonly delivery?: DeliveryContext;
  readonly fails?: boolean;
  readonly fragments: readonly ProviderHistoryFragment[];
}

export interface HistoryPersistence {
  complete(externalId: string): Promise<boolean>;
  append(externalId: string, fragment: ProviderHistoryFragment): Promise<string>;
  read(request: ProviderHistoryRequest, limit?: number): Promise<ProviderHistoryFragment[]>;
}

export interface Stores {
  readonly messaging: MessagingHistoryStore;
  readonly servers: McpServerStore;
  readonly warnings: readonly unknown[];
  isServerError(run: () => unknown): boolean;
  importHistory(input: HistoryImport): Promise<unknown>;
  compactImported(): Promise<unknown>;
  persistence(provider: AgentProvider): HistoryPersistence;
  withProcesses<Value>(run: (database: OpenBotDatabase) => Promise<Value>): Promise<Value>;
}

export function stores(database: OpenBotDatabase): Stores {
  const warnings: unknown[] = [];
  return {
    messaging: messagingHistoryStore(database),
    servers: new McpServerStore(database, { warn: (...entry: unknown[]) => warnings.push(entry) }),
    warnings,
    isServerError: (run) => {
      try {
        run();
        return false;
      } catch (error) {
        return error instanceof McpServerError;
      }
    },
    importHistory: async ({ fragments, threadId, sessionId, delivery, fails, ...input }) => {
      const requests: ProviderHistoryRequest[] = [];
      const counts = await settled(
        importProviderHistory({
          ...input,
          database,
          sessionId,
          publicThreadId: threadId,
          externalSessionId: `${sessionId}-external`,
          readHistory: (request, consume) => {
            requests.push(request);
            return Effect.gen(function* () {
              for (const fragment of fragments) yield* consume(fragment);
              if (fails) yield* Effect.die(new Error("The provider stopped."));
            });
          },
          findDelivery: () => delivery ?? null,
          findMessageDelivery: () => null,
          redactModelText: (text) => text.replaceAll("secret", "[redacted]"),
          quietRoutineDelivery: () => false,
          quietTeammateThread: delivery !== undefined,
          requestAnswered: () => true,
        }),
      );
      return { counts, requests };
    },
    compactImported: () => settled(compactImportedProviderHistory(database, Duration.zero)),
    persistence: (provider) => {
      const { read: readStored, complete, append } = providerHistoryPersistence(database, provider);
      if (!readStored || !complete || !append) throw new Error("The history persistence is not complete.");
      return {
        complete: (threadId) => settled(complete({ threadId, items: "none" })),
        append: (externalId, fragment) => settled(append(externalId, fragment)).then(() => "appended"),
        read: async (request, limit = Number.POSITIVE_INFINITY) => {
          const read: ProviderHistoryFragment[] = [];
          await settled(readStored(request, (fragment) => Effect.sync(() => read.push(fragment) < limit)));
          return read;
        },
      };
    },
    withProcesses: async (run) => {
      const directory = mkdtempSync(join(tmpdir(), "openbot-history-processes-"));
      const [writer, reader] = ["openbot-conversation-writer", "openbot-provider-history-read"].map((name) =>
        resolve(
          import.meta.dirname,
          "../../native/target/release",
          process.platform === "win32" ? `${name}.exe` : name,
        ),
      );
      const native = new OpenBotDatabase(directory, undefined, null, null, null, writer, reader);
      try {
        await Effect.runPromise(native.initialize());
        return await run(native);
      } finally {
        native.close();
        rmSync(directory, { recursive: true, force: true });
      }
    },
  };
}

async function settled<Value, Failure>(effect: Effect.Effect<Value, Failure>): Promise<Value> {
  try {
    return await Effect.runPromise(effect);
  } catch (error) {
    throw error instanceof Error && error.cause ? error.cause : error;
  }
}

const UPDATED = "conversation.snapshot-updated";
const TEXTS = [
  "Última revisión 🚀 — “comillas”",
  "a\u2028b\u2029c",
  "nul\u0000mark",
  "half \ud83d emoji",
  '\\ "q" \\ud83d <b>\u007f\u0001',
  "",
];
const DAY = 86_400_000;
const TIME = /\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/gu;
const start = Date.parse("2026-05-06T12:00:00.000Z");
const REQUEST: DeliveryContext = {
  delivery: {
    id: "delivery",
    messageId: "request-message",
    recipientAgentId: "agent-2",
    sender: { kind: "agent", agentId: "agent-1" },
    text: "Check for news.",
    attachments: [],
    replyToMessageId: null,
    status: "completed",
    position: null,
    turnId: "report-1",
    error: null,
    createdAt: new Date(start).toISOString(),
  },
  managedAttachments: [],
};
const at = (minute: number) => new Date(start + minute * 60_000).toISOString();
const uuid = (index: number) => `00000000-0000-4000-8000-${index.toString(16).padStart(12, "0")}`;

function random(seed: number): (limit: number) => number {
  let state = seed;
  return (limit) => {
    state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0;
    return (state >>> 8) % limit;
  };
}

const NUMBERS = [
  0.1,
  1e21,
  1e-7,
  -1.5e-300,
  2 ** 53 + 2,
  2 ** 64,
  123_456_789_012_345_680_000,
  Number.MAX_VALUE,
  5e-324,
];

function numbers(seed: number, count: number): number[] {
  const next = random(seed);
  const view = new DataView(new ArrayBuffer(8));
  const found = [...NUMBERS];
  while (found.length < count) {
    for (let index = 0; index < 8; index++) view.setUint8(index, next(256));
    const value = view.getFloat64(0);
    if (Number.isFinite(value)) found.push(value, next(1 << 24) / 1e7, 1_700_000_000 + next(1 << 24) / 1e6);
  }
  return found;
}

const sha256 = (text: string) => createHash("sha256").update(text).digest("hex");

type Nested = number | Nested[];

function nested(depth: number): Nested {
  let value: Nested = 1;
  for (let index = 0; index < depth; index++) value = [value];
  return value;
}

interface StoredMessage {
  readonly id: string;
  readonly itemType?: string | null;
  readonly turnId?: string | null;
  readonly senderBotId?: string;
  readonly broken?: boolean;
  readonly attachments?: readonly { readonly id: string }[];
}

function message(id: string, extra: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id,
    author: "agent",
    text: `Message ${id}`,
    createdAt: at(id.length),
    status: "completed",
    reactions: [],
    reaction: null,
    ...extra,
  };
}

const itemWith = (id: string, value: unknown): ThreadItem => JSON.parse(JSON.stringify({ type: "custom", id, value }));
const itemWithoutId = (type: ThreadItem["type"], text?: string): ThreadItem =>
  JSON.parse(JSON.stringify({ type, text }));
const answer = (id: string, text: string): ThreadItem => ({ type: "agentMessage", id, text });
const prompt = (id: string, text: string): ThreadItem => ({
  type: "userMessage",
  id,
  content: [{ type: "text", text }],
});
const command = (id: string, output: string, exitCode: number | null = null): ThreadItem => ({
  type: "commandExecution",
  id,
  command: "ls",
  cwd: "/tmp",
  status: exitCode === null ? "inProgress" : "completed",
  aggregatedOutput: output,
  exitCode,
});

export const scenario: Scenario<Stores> = async (context) => {
  context.database.connection.exec("PRAGMA foreign_keys = OFF");
  await messagingSteps(context);
  await serverSteps(context);
  await stagingSteps(context);
  await importSteps(context);
  await compactionSteps(context);
  await retentionSteps(context);
};

const messagingSteps: Scenario<Stores> = async ({ database, stores: { messaging }, step }) => {
  const { connection } = database;
  const file = (id: string, extra: Partial<InboundFile> = {}): InboundFile => ({
    id,
    name: `${id}.png`,
    mimeType: "image/png",
    size: 100,
    url: `https://files.example/${id}`,
    ...extra,
  });
  const save = (id: string, text: string, minute: number, files?: InboundFile[], thread = "t1", channel = "c1") =>
    messaging.save(
      "x1",
      channel,
      thread,
      `author-${minute % 3}`,
      {
        id,
        authorName: `Ana ${minute % 2 ? "Ñandú" : "Smith"}`,
        text,
        sentAt: at(minute),
        ...(files ? { files } : {}),
      },
      at(minute),
    );
  for (const [index, text] of TEXTS.entries()) await step(`save ${index}`, () => save(`m${index}`, text, index));
  await step("save same id", () => save("m1", "Changed", 1));
  await step("save same id in another channel", () => save("m1", "Another channel", 1, undefined, "t1", "c2"));
  const kept = [
    file("f1", { size: 0 }),
    file("f2", { path: "/files/f2", size: 1.5 }),
    file("f3 é🚀", { path: "", size: 2 ** 53 }),
  ];
  await step("save files", () => save("m6", "Three files", 6, kept));
  await step("save half emoji file", () => save("m7", "Half", 7, [file("f\ud83d", { path: "/files/half" })]));
  await step("save no files", () => save("m8", "No files", 8, []));
  await step("save file with a line separator", () => save("m9", "Line", 9, [file("f\u2028\u0000")]));
  await step("save same time", () => save("m10", "Same time", 9));
  await step("save in another thread", () => save("m11", "PLAN the Café release", 11, [], "t2"));
  await step("between all", () => messaging.between("x1", "c1", "t1", null, "none"));
  await step("between two", () => messaging.between("x1", "c1", "t1", "m1", "m7"));
  await step("between unknown", () => messaging.between("x1", "c1", "t1", "zz", "m2"));
  await step("between other thread's ids", () => messaging.between("x1", "c1", "t1", "m11", "m11"));
  await step("between empty", () => messaging.between("x1", "c9", "t1", null, "m1"));
  for (const limit of [0, 2, 50]) await step(`latest ${limit}`, () => messaging.latest("x1", "c1", limit));
  for (const limit of [0, 1, 2, 3, 50]) await step(`recent ${limit}`, () => messaging.recent("x1", "c1", null, limit));
  await step("recent thread", () => messaging.recent("x1", "c1", "t2", 5));
  for (const filter of [
    { before: at(6) },
    { before: "" },
    { before: "not a date" },
    { query: "plan CAFÉ" },
    { query: "smith" },
    { query: "" },
    { query: "  " },
    { query: "revisión comillas" },
    { query: "none", before: at(9) },
  ])
    await step(`recent ${JSON.stringify(filter)}`, () => messaging.recent("x1", "c1", null, 2, filter));
  await step("file path", () => messaging.saveFilePath("x1", "c1", "m6", "f1", "/files/ñ", 12.25));
  await step("file path again", () => messaging.saveFilePath("x1", "c1", "m6", "f1", "/files/one", 7));
  await step("file path of no file", () => messaging.saveFilePath("x1", "c1", "m6", "zz", "/files/one", 7));
  await step("file path of no message", () => messaging.saveFilePath("x1", "c1", "zz", "f1", "/files/one", 7));
  for (const id of ["f1", "f2", "f3 é🚀", "zz"])
    await step(`saved file ${id}`, () => messaging.savedFile("x1", "c1", "m6", id));
  await step("saved file of no message", () => messaging.savedFile("x1", "c1", "zz", "f1"));
  const rawFiles = [
    "not json",
    "null",
    "{}",
    '[{"id":"a"}]',
    '[null,5,{"id":"a","name":"a","mimeType":"m","size":1,"url":"u","path":null,"extra":[1]}]',
    '[{"path":"/files/raw","url":"u","size":1e2,"mimeType":"m","name":"n","id":"a"}]',
    '[{"id":"a","name":"n","mimeType":"m","size":"1","url":"u"}]',
    '[{"id":"a","name":"n","mimeType":"m","size":-0.0,"url":"u","path":7}]',
    '[{"id":"\\ud83d","name":"n","mimeType":"m","size":1,"url":"u"}]',
  ];
  for (const [index, text] of rawFiles.entries()) {
    save(`r${index}`, `Raw ${index}`, 20 + index, [], "raw");
    connection
      .prepare("UPDATE projection_messaging_history SET files_json = ? WHERE message_id = ?")
      .run(text, `r${index}`);
    await step(`raw files ${index}`, () => messaging.recent("x1", "c1", "raw", 1));
  }
  await step("edit", () => messaging.editMessage("x1", "c1", "m2", "author-2", "Edited \ud83d\u0000 ñ"));
  await step("edit by another author", () => messaging.editMessage("x1", "c1", "m3", "author-9", "Refused"));
  await step("edited", () => messaging.between("x1", "c1", "t1", "m1", "m4"));
  await step("trim above the limit", () => messaging.trimFiles("x1", 1e9));
  await step("trim to one", () => messaging.trimFiles("x1", 100));
  await step("after trim", () => messaging.latest("x1", "c1", 50));
  await step("trim all", () => messaging.trimFiles("x1", 0));
  await step("trim another connection", () => messaging.trimFiles("x2", 0));
  await step("forget message by another author", () => messaging.forgetMessage("x1", "c1", "m6", "author-9"));
  save("m12", "To forget", 12, [file("f12", { path: "/files/f12" }), file("f13")]);
  await step("forget message", () => messaging.forgetMessage("x1", "c1", "m12", "author-0"));
  await step("forget message again", () => messaging.forgetMessage("x1", "c1", "m12", "author-0"));
  for (const limit of [Number.POSITIVE_INFINITY, Number.NaN])
    await step(`recent ${limit}`, () => messaging.recent("x1", "c1", null, limit).map(({ id }) => id));
  const storedFiles = (id: string) =>
    databaseRows(
      connection
        .prepare(
          "SELECT files_json FROM projection_messaging_history WHERE message_id = ? AND platform_channel_id = 'c5'",
        )
        .all(id),
    );
  await step("save null files", () => {
    const entry: ContextEntry = JSON.parse(
      JSON.stringify({ id: "n1", authorName: "Ana", text: "Null", sentAt: at(5), files: null }),
    );
    return [messaging.save("x1", "c5", "t1", "author-0", entry, at(5)), storedFiles("n1")];
  });
  save("n2", "Sizes", 5, [file("f1"), file("f2", { size: 2 ** 53 + 2 })], "t1", "c5");
  for (const size of numbers(3, 60).map(Math.abs))
    await step(`file size ${size}`, () => {
      const saved = messaging.saveFilePath("x1", "c5", "n2", "f1", "/files/size", size);
      return [saved, storedFiles("n2"), messaging.latest("x1", "c5", 1)[0]?.files?.[0]?.size === size];
    });
  await step("trim sizes", () => [messaging.trimFiles("x1", 0), storedFiles("n2")]);
  await step("rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    save("m13", "Rolled back", 13, [file("f13", { path: "/files/f13" })]);
    const trimmed = messaging.trimFiles("x1", 0);
    connection.exec("ROLLBACK");
    return { trimmed, left: messaging.savedFile("x1", "c1", "m13", "f13") };
  });
  for (let index = 0; index < 230; index++) save(`b${index}`, `Bulk ${index}`, 100 + index, undefined, "bulk", "c3");
  await step("between keeps the newest", () =>
    messaging.between("x1", "c3", "bulk", null, "none").map((entry) => entry.id),
  );
  save("p1", "Path", 5, [file("p1", { path: "/files/p1" }), file("p2", { path: "" })], "t1", "c4");
  await step("prune", () => messaging.prune(at(300)));
  await step("prune again", () => messaging.prune(at(300)));
  save("p2", "Path", 400, [file("p3", { path: "/files/p3" })], "t1", "c4");
  await step("forget another connection", () => messaging.forget("x2"));
  await step("forget", () => messaging.forget("x1"));
  for (const [index, text] of TEXTS.entries())
    save(`k${index}`, text, 500 + index, [file(`k${index}`, { path: `/files/${index}` })]);
};

const serverSteps: Scenario<Stores> = async ({ database, stores: { servers, warnings, isServerError }, step }) => {
  const { connection } = database;
  const config = (name: string, extra: Partial<McpServerConfig> = {}): McpServerConfig => ({
    id: "",
    name,
    transport: "stdio",
    enabled: true,
    command: "npx",
    args: ["-y", "ñ 🚀", 'quote " and \\'],
    env: [{ key: "TOKEN", value: "mcp-test-value" }],
    envPassthrough: ["HOME"],
    workingDirectory: "",
    url: "",
    headers: [],
    ...extra,
  });
  const http = (name: string, url: string) => config(name, { transport: "http", command: "", args: [], env: [], url });
  await step("servers empty", () => servers.list());
  const first = await step("server save", () => servers.save(config("First")));
  const second = await step("server save http", () => servers.save(http("Second", "https://mcp.example/mcp"), at(1)));
  await step("server save half emoji", () => servers.save(config("Third", { args: ["a\ud83d", "\u2028"] }), at(2)));
  const refused: McpServerConfig[] = [
    config("first"),
    config("FIRST ", { command: "node" }),
    config(""),
    config("No command", { command: "" }),
    http("Bad address", "nope"),
    config("computer-use"),
    config("openbot"),
    { ...first, id: uuid(1) },
    { ...first, name: "Second" },
    config("x".repeat(500)),
  ];
  for (const [index, server] of refused.entries()) {
    await step(`server refused ${index}`, () => servers.save(server, at(3)));
    await step(`server refused class ${index}`, () => isServerError(() => servers.save(server, at(3))));
  }
  await step("server update", () => servers.save({ ...second, name: "Second again", enabled: false }, at(4)));
  await step("server update same name", () => servers.save({ ...first, name: "FIRST" }, at(5)));
  await step("server off", () => servers.setEnabled(first.id, false, at(6)));
  await step("server on", () => servers.setEnabled(second.id, true, at(7)));
  await step("server on gone", () => servers.setEnabled("gone", true, at(7)));
  await step("server get", () => servers.get(first.id));
  await step("server get gone", () => servers.get("gone"));
  await step("servers", () => servers.list());
  await step("servers enabled", () => servers.listEnabled().map((server) => server.name));
  const move = (name: string, args: unknown, extra: Partial<McpServerConfig> = {}) => {
    const saved = servers.save(config(name, extra), at(8));
    connection
      .prepare("UPDATE projection_mcp_servers SET args_json = ? WHERE mcp_server_id = ?")
      .run(typeof args === "string" ? args : JSON.stringify(args), saved.id);
  };
  const remote = (url: string) => ["-y", "mcp-remote@latest", url];
  move("apple-apps", ["-y", "mcp-icloud@2.1.3"]);
  move("canva", remote("https://mcp.canva.com/mcp"));
  move("linear", remote("https://mcp.linear.app/sse"));
  move("notion", remote("https://mcp.notion.com/other"));
  move("figma", remote("https://mcp.figma.com/mcp"), { command: "bunx" });
  move("sentry", ' [ "-y" , "mcp-remote@latest" , "https:\\/\\/mcp.sentry.dev/mcp" ] ');
  move("stripe", '["-y","mcp-remote@latest","https://mcp.stripe.com",null]');
  move("stripe-mine", remote("https://mcp.stripe.com"));
  await step("migrate in a rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    const moved = servers.migrateCatalogRows(at(9));
    connection.exec("ROLLBACK");
    return moved;
  });
  await step("migrate", () => servers.migrateCatalogRows(at(9)));
  await step("migrate again", () => servers.migrateCatalogRows(at(10)));
  await step("migrated", () => servers.list());
  await step("server remove", () => servers.remove(second.id));
  await step("server remove again", () => servers.remove(second.id));
  const last = await step("server after remove", () => servers.save(config("After"), at(11)));
  const damage = (column: string, value: string | Uint8Array) =>
    connection.prepare(`UPDATE projection_mcp_servers SET ${column} = ? WHERE mcp_server_id = ?`).run(value, last.id);
  damage("env_json", '{"a":1}');
  await step("damaged server", () => servers.get(last.id));
  await step("damaged server on", () => servers.setEnabled(last.id, true, at(12)));
  damage("working_directory", new Uint8Array([0, 1]));
  await step("unreadable server", () => servers.get(last.id));
  await step("unreadable server saved", () => servers.save({ ...last, name: "After again" }, at(12)));
  await step("migrate unreadable", () => servers.migrateCatalogRows(at(13)));
  await step("warnings", () => warnings);
  damage("working_directory", "");
  await step("server limit", () => {
    let count = 0;
    try {
      for (;;) {
        servers.save(http(`Server ${count}`, `https://mcp${count}.example/`), at(14));
        count++;
      }
    } catch (error) {
      return `${count} ${error instanceof Error ? error.message : ""}`;
    }
  });
  await step("server update at the limit", () => servers.save({ ...last, name: "Last" }, at(15)).name);
};

function seedThread(database: OpenBotDatabase, threadId: string, agentId = "agent-1"): void {
  database.connection
    .prepare(
      `INSERT INTO projection_threads (thread_id, agent_id, title, active_turn_id, created_at, updated_at, last_event_sequence)
       VALUES (?, ?, 'Chat', NULL, ?, ?, 0)`,
    )
    .run(threadId, agentId, at(0), at(0));
  database.connection
    .prepare(
      `INSERT OR IGNORE INTO projection_agents
         (agent_id, thread_id, model, updated_at, sort_order, agent_json, last_event_sequence)
       VALUES (?1, ?2, 'model', ?3, 0, json_object('id', ?1, 'name', 'Writer', 'provider', 'claude', 'model', 'model', 'effort', 'low'), 0)`,
    )
    .run(agentId, threadId, at(0));
}

const exactSteps = async (
  database: OpenBotDatabase,
  name: string,
  step: Parameters<Scenario<Stores>>[0]["step"],
): Promise<void> => {
  const { connection } = database;
  seedThread(database, "thread-x");
  database.ensureProviderHistoryImport({
    sessionId: "x1",
    threadId: "thread-x",
    provider: "codex",
    externalSessionId: "x1-external",
  });
  const stage = (turnId: string, value: unknown) =>
    settled(
      database.stageProviderHistoryFragmentAsync("x1", { turnId, complete: true, items: [itemWith("item", value)] }),
    );
  const read = async (turnId: string) =>
    JSON.stringify(await settled(database.stagedProviderHistoryItemsAsync({ sessionId: "x1", turnId })));
  const stored = (turnId: string) =>
    databaseRows(connection.prepare("SELECT item_json FROM provider_history_staging WHERE turn_id = ?").all(turnId));
  const summary = (text: string) => ({ length: text.length, sha256: sha256(text.replace(TIME, "")) });
  const values = numbers(11, 3_000);
  await step(`${name} numbers`, () => stage("numbers", values));
  await step(`${name} numbers again`, () => stage("numbers", values));
  await step(`${name} numbers stored`, () => stored("numbers").map((row) => summary(String(row.item_json))));
  await step(`${name} numbers read`, async () => summary(await read("numbers")));
  await step(`${name} first numbers`, () => stage("first", NUMBERS));
  await step(`${name} first numbers merged`, () => stage("first", { list: NUMBERS, text: "ñ\ud83d\\ud83d" }));
  await step(`${name} first numbers stored`, () => stored("first"));
  for (const depth of [100, 121, 122, 123, 124, 125, 200]) {
    await step(`${name} depth ${depth}`, () => stage(`depth-${depth}`, nested(depth)));
    await step(`${name} depth ${depth} read`, async () => summary(await read(`depth-${depth}`)));
  }
  await step(`${name} depth 123 again`, () => stage("depth-123", nested(122)));
};

const stagingSteps: Scenario<Stores> = async ({
  database,
  stores: { persistence, compactImported, withProcesses },
  step,
}) => {
  const { connection } = database;
  seedThread(database, "thread-s");
  const session = { sessionId: "s1", threadId: "thread-s", provider: "codex", externalSessionId: "s1-external" };
  const stage = (fragment: ProviderHistoryFragment, ...cursor: unknown[]) =>
    database.stageProviderHistoryFragment({
      sessionId: "s1",
      fragment,
      ...(cursor.length > 0 ? { cursor: cursor[0] } : {}),
    });
  const items = (turnId: string, query: { afterIndex?: number; limit?: number; pendingOnly?: boolean } = {}) =>
    database.stagedProviderHistoryItems({ sessionId: "s1", turnId, ...query });
  await step("stage unknown session", () => stage({ turnId: "t1", complete: true, items: [] }));
  await step("ensure", () => database.ensureProviderHistoryImport(session));
  await step("ensure again", () => database.ensureProviderHistoryImport({ ...session, externalSessionId: "s1-new" }));
  await step("ensure same external", () => database.ensureProviderHistoryImport({ ...session, sessionId: "s2" }));
  await step("import", () => database.providerHistoryImport("s1"));
  await step("import none", () => database.providerHistoryImport("none"));
  await step("stage", () =>
    stage({ turnId: "t1", startedAt: 12.5, complete: false, items: [prompt("u1", TEXTS[0] ?? ""), command("c1", "")] }),
  );
  await step("stage merge", () =>
    stage(
      { turnId: "t1", complete: false, items: [command("c1", TEXTS[1] ?? "", 0), answer("a1", TEXTS[3] ?? "")] },
      { page: 2, text: "ñ\u2028" },
    ),
  );
  await step("stage null cursor", () => stage({ turnId: "t1", complete: false, items: [] }, null));
  await step("stage without ids", () =>
    stage({
      turnId: "t1",
      complete: false,
      itemOffset: 5,
      items: TEXTS.map((text) => itemWithoutId("agentMessage", text)),
    }),
  );
  await step("stage without ids again", () =>
    stage({
      turnId: "t1",
      complete: false,
      itemOffset: 6,
      items: [itemWithoutId("agentMessage", "Changed"), itemWithoutId("reasoning")],
    }),
  );
  await step("stage same id twice", () =>
    stage({ turnId: "t1", complete: false, items: [answer("a2", "One"), answer("a2", "Two"), command("a2", "x")] }),
  );
  await step("items", () => items("t1"));
  await step("items after", () => items("t1", { afterIndex: 1, limit: 2 }));
  await step("items limits", () =>
    [0, -1, 1.5, 1e9, Number.NaN].map((limit) => items("t1", { limit }).map((item) => item.itemIndex)),
  );
  await step("items none", () => items("none"));
  await step("mark through", () =>
    connection.isTransaction ? null : database.importProviderHistoryMessages(imported("t1", [], 2)),
  );
  await step("mark through invalid", () => database.importProviderHistoryMessages(imported("t1", [], -1)));
  await step("mark through fraction", () => database.importProviderHistoryMessages(imported("t1", [], 1.5)));
  await step("items pending", () => items("t1", { pendingOnly: true }).map((item) => item.itemIndex));
  await step("stage complete", () => stage({ turnId: "t1", status: "completed", complete: true, items: [] }));
  await step("mark turn", () => database.markProviderHistoryTurnImported("s1", "t1"));
  await step("stage exact same after import", () =>
    stage({ turnId: "t1", complete: true, items: [command("c1", TEXTS[1] ?? "", 0)] }),
  );
  await step("stage same after import", () => stage({ turnId: "t1", complete: true, items: [answer("a2", "Two")] }));
  await step("stage change after import", () => stage({ turnId: "t1", complete: true, items: [answer("a1", "New")] }));
  await step("stage status after import", () =>
    stage({ turnId: "t1", status: "interrupted", complete: true, items: [] }),
  );
  await step("mark state", () => database.markProviderHistoryImportState("s1", "complete"));
  await step("mark state cursor", () => database.markProviderHistoryImportState("s1", "active", { a: [1, "ñ"] }));
  await step("mark state kept cursor", () => {
    database.markProviderHistoryImportState("s1", "failed");
    return database.providerHistoryImport("s1");
  });
  await step("mark state null cursor", () => {
    database.markProviderHistoryImportState("s1", "pending", null);
    return database.providerHistoryImport("s1");
  });
  await step("mark state none", () => database.markProviderHistoryImportState("none", "complete"));
  for (const [index, startedAt] of [30, 10, null, 20.25, 10, null].entries())
    stage({ turnId: `p${index}`, ...(startedAt === null ? {} : { startedAt }), complete: index % 2 === 0, items: [] });
  await step("turns", () => database.stagedProviderHistoryTurns("s1"));
  await step("turns limit", () => database.stagedProviderHistoryTurns("s1", 2).map((turn) => turn.turnId));
  await step("turn pages", () => {
    const pages: unknown[] = [];
    let after: NonNullable<Parameters<OpenBotDatabase["stagedProviderHistoryTurnPage"]>[1]>["after"];
    for (;;) {
      const page = database.stagedProviderHistoryTurnPage("s1", { limit: 2, ...(after ? { after } : {}) });
      pages.push([page.turns.map((turn) => turn.turnId), page.nextCursor]);
      if (!page.nextCursor) return pages;
      after = page.nextCursor;
    }
  });
  await step("turns none", () => database.stagedProviderHistoryTurnPage("none"));
  await step("drop compacted before", () => database.dropCompactedProviderHistoryItems("s1", "t1"));
  const large = "é🚀".repeat(20_000);
  await step(
    "stage large",
    () => stage({ turnId: "t2", complete: true, items: [command("c9", large, 0)] }).rewroteItems,
  );
  await step(
    "stage large again",
    () => stage({ turnId: "t2", complete: true, items: [command("c9", `${large}!`, 0)] }).rewroteItems,
  );
  await step("mark t2", () => database.markProviderHistoryTurnImported("s1", "t2"));
  await step("mark t1", () => database.markProviderHistoryTurnImported("s1", "t1"));
  await step("compact batch", () => database.compactImportedProviderHistory(0));
  await step("compact all", () => compactImported());
  await step("items compacted", () => items("t2"));
  await step("stage same on compacted", () =>
    stage({ turnId: "t2", complete: true, items: [command("c9", `${large}!`, 0)] }),
  );
  await step("stage change on compacted", () =>
    stage({ turnId: "t2", complete: true, items: [command("c9", "small", 0)] }),
  );
  await step("drop compacted", () => database.dropCompactedProviderHistoryItems("s1", "t2"));
  const values = numbers(5, 900);
  const cursor = () => {
    const found = JSON.stringify(database.providerHistoryImport("s1")?.cursor);
    return { length: found.length, sha256: sha256(found) };
  };
  await step("cursor numbers", () => {
    database.markProviderHistoryImportState("s1", "active", values);
    return cursor();
  });
  await step("stage cursor numbers", () => {
    stage({ turnId: "t3", startedAt: 1_700_000_000.1234567, complete: false, items: [] }, [...values, "end"]);
    return cursor();
  });
  for (const depth of [125, 126]) {
    await step(`cursor depth ${depth}`, () => {
      database.markProviderHistoryImportState("s1", "active", nested(depth));
      return cursor();
    });
    await step(`stage cursor depth ${depth}`, () => {
      stage({ turnId: "t3", complete: false, items: [itemWith("cursor", depth)] }, nested(depth));
      return cursor();
    });
  }
  database.markProviderHistoryImportState("s1", "active", null);
  await exactSteps(database, "exact", step);
  await withProcesses((native) => exactSteps(native, "exact process", step));
  await step("stage rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    const staged = stage({ turnId: "gone", complete: true, items: [answer("g", "Gone")] });
    connection.exec("ROLLBACK");
    return { staged, items: items("gone") };
  });
  connection
    .prepare("UPDATE provider_history_imports SET cursor_json = '{\"b\":1.0,\"a\":2}' WHERE session_id = 's1'")
    .run();
  await step("stored cursor", () => database.providerHistoryImport("s1"));
  await step("stored cursor kept", () => database.markProviderHistoryImportState("s1", "active"));

  connection
    .prepare(
      `INSERT INTO projection_provider_sessions
         (id, thread_id, provider, external_session_id, model, effort, state, created_at, updated_at, last_event_sequence)
       VALUES ('ps1', 'thread-s', 'opencode', 'open-1', 'm', 'low', 'active', ?, ?, 0)`,
    )
    .run(at(0), at(0));
  const open = persistence("opencode");
  await step("append unknown", () => open.append("unknown", { turnId: "o1", complete: true, items: [] }));
  await step("complete before", () => open.complete("open-1"));
  await step("append", () =>
    open.append("open-1", { turnId: "o1", startedAt: 1, complete: true, items: [prompt("ou", "Hi")] }),
  );
  await step("append again", () =>
    open.append("open-1", {
      turnId: "o2",
      complete: true,
      status: "completed",
      items: Array.from({ length: 101 }, (_, index) => answer(`oa${index}`, `Part ${index}`)),
    }),
  );
  await step("complete after", () => open.complete("open-1"));
  await step("persisted turns", () => open.read({ threadId: "open-1", items: "none" }));
  await step("persisted items", async () => {
    const read = await open.read({ threadId: "open-1", items: "full" });
    return read.map(({ items: page, ...turn }) => ({ ...turn, ids: page.map((item) => item.id) }));
  });
  await step("persisted items stopped", async () => (await open.read({ threadId: "open-1", items: "full" }, 2)).length);
  await step("persisted provider only", () => open.read({ threadId: "open-1", items: "full", providerOnly: true }));
  await step("persisted none", () => open.read({ threadId: "unknown", items: "full" }));
  await step("persisted another provider", () => persistence("codex").read({ threadId: "s1-external", items: "none" }));
};

function imported(turnId: string, messages: ConversationMessage[], throughItemIndex: number) {
  return {
    sessionId: "s1",
    turnId,
    agentId: "agent-1",
    threadId: "thread-s",
    messages,
    throughItemIndex,
    complete: false,
  };
}

const importSteps: Scenario<Stores> = async ({ database, stores: { importHistory }, step }) => {
  const { connection } = database;
  seedThread(database, "thread-i", "agent-2");
  let ordinal = 0;
  const store = (stored: StoredMessage, turnId: string | null, author = "assistant") =>
    connection
      .prepare(
        `INSERT INTO projection_thread_messages
           (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
         VALUES ('thread-i', ?, ?, ?, 'completed', ?, ?, ?, ?, 0)`,
      )
      .run(stored.id, turnId, author, stored.itemType ?? null, at(ordinal), ordinal++, JSON.stringify(stored));
  const origin = (id: string, run: number) =>
    id.slice(0, -8) + ((Number.parseInt(id.slice(-8), 16) ^ run) >>> 0).toString(16).padStart(8, "0");
  store({ ...message("prompt-1", { author: "user" }), turnId: "live-1" }, "live-1", "user");
  store({ ...message(origin("0123abcd", 1), { author: "user" }) }, "live-2", "user");
  store({ ...message(origin("prefix-ffffffff", 16), { author: "user" }) }, "live-3", "user");
  store({ ...message(origin("ABCDEF12", 1), { author: "user" }) }, "live-4", "user");
  store({ ...message(origin("ABCDEF12", 2), { author: "user" }) }, "live-5", "user");
  store({ ...message(origin("ñ😀0123abcd", 3), { author: "user" }) }, "live-6", "user");
  store({ ...message(origin("22223333", 17), { author: "user" }) }, "live-7", "user");
  store({ ...message("live-1:assistant", { text: "Stored answer" }), senderBotId: "bot-1" }, "live-1");
  store({ ...message("live-1:narration:7", { text: "Stored narration" }) }, "live-1");
  store({ id: "live-1:reasoning", broken: true }, "live-1");
  store({ ...message("ask-1", { itemType: "question_prompt" }) }, "report-1");
  store({ ...message("ask-2"), attachments: [{ id: "a" }] }, "report-2");
  const turn = (turnId: string, extra: Partial<ProviderHistoryFragment> = {}): ProviderHistoryFragment => ({
    turnId,
    status: "completed",
    startedAt: start / 1000,
    complete: true,
    items: [
      { ...prompt(turnId, `Prompt of ${turnId}`), clientId: "delivery" },
      { type: "reasoning", id: `${turnId}-r`, summary: ["Think"], content: [] },
      answer(`${turnId}-a`, `Answer of ${turnId} with a secret`),
    ],
    ...extra,
  });
  const claude = { provider: "claude", threadId: "thread-i", agentId: "agent-2" } as const;
  const ids = ["prompt-1", "0123abcd", "prefix-ffffffff", "ABCDEF12", "ñ😀0123abcd", "22223333", "short", "0123abcg"];
  const fragments = [
    ...ids.map((id) => turn(id)),
    turn("known", { liveTurnId: "live-9" }),
    turn("report-1", { items: [] }),
    turn("report-2", { status: "failed" }),
    turn("open", { complete: false }),
  ];
  await step("import claude", () => importHistory({ ...claude, sessionId: "i1", fragments }));
  await step("import claude again", () => importHistory({ ...claude, sessionId: "i1", fragments }));
  await step("import claude changed", () =>
    importHistory({
      ...claude,
      sessionId: "i1",
      fragments: [turn("prompt-1", { items: [answer("prompt-1-a", "Changed")] }), turn("open")],
    }),
  );
  await step("import claude resumed", () => importHistory({ ...claude, sessionId: "i1", fragments: [] }));
  await step("import request", () =>
    importHistory({
      ...claude,
      sessionId: "i2",
      delivery: REQUEST,
      fragments: [turn("report-1"), turn("report-2"), turn("quiet"), turn("quiet-live", { liveTurnId: "report-1" })],
    }),
  );
  await step("import failed", () =>
    importHistory({ ...claude, sessionId: "i3", fails: true, fragments: [turn("f1")] }),
  );
  await step("import retired", () =>
    importHistory({ ...claude, sessionId: "i4", retired: true, fragments: [turn("f2")] }),
  );
  await step("import records", () =>
    importHistory({
      ...claude,
      provider: "opencode",
      sessionId: "i5",
      fragments: [turn("rec", { recordsOnly: true }), turn("rec2")],
    }),
  );
  await step("import pages", () =>
    importHistory({
      ...claude,
      provider: "codex",
      sessionId: "i6",
      fragments: [
        turn("long", {
          items: Array.from({ length: 120 }, (_, index) =>
            index % 40 === 0 ? prompt(`l${index}`, `Prompt ${index}`) : command(`l${index}`, `Output ${index}`, 0),
          ),
        }),
      ],
    }),
  );
  await step("imports", () => ["i1", "i2", "i3", "i4", "i5", "i6"].map((id) => database.providerHistoryImport(id)));
};

const compactionSteps: Scenario<Stores> = async ({ database, step }) => {
  const { connection } = database;
  let events = 0;
  const raw = (threadId: string, payload: string, eventType: string, commandId: string) => {
    events++;
    const { lastInsertRowid } = connection
      .prepare(
        `INSERT INTO orchestration_events
           (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json)
         VALUES (?, ?, 'thread', ?, ?, ?, ?)`,
      )
      .run(`event-${events}`, commandId, threadId, eventType, at(events), payload);
    connection
      .prepare("INSERT INTO orchestration_command_receipts VALUES (?, ?, ?, ?, '{}')")
      .run(commandId, at(events), lastInsertRowid, lastInsertRowid);
    connection
      .prepare("INSERT INTO projection_thread_activities VALUES (?, ?, NULL, ?, '{}', ?, ?)")
      .run(`activity-${events}`, threadId, eventType, new Date().toISOString(), lastInsertRowid);
  };
  const event = (threadId: string, payload: unknown, eventType = UPDATED, generated = true) =>
    raw(
      threadId,
      JSON.stringify(payload),
      eventType,
      `${generated ? "conversation" : "manual"}:${eventType}:${uuid(events + 1)}`,
    );
  const rows = (threadId: string) =>
    databaseRows(
      connection
        .prepare(
          "SELECT sequence - (SELECT min(sequence) FROM orchestration_events WHERE aggregate_id = ?1) AS place, event_type, payload_json FROM orchestration_events WHERE aggregate_id = ?1 ORDER BY sequence",
        )
        .all(threadId),
    );
  const compactAll = () => {
    const total = { events: 0, rewritten: 0, deleted: 0, bytesBefore: 0, bytesAfter: 0, threads: 0 };
    const failures: unknown[] = [];
    for (;;) {
      const batch = database.compactThreadEvents();
      if (batch.done) return { ...total, failures };
      for (const key of ["events", "rewritten", "deleted", "bytesBefore", "bytesAfter"] as const)
        total[key] += batch[key];
      total.threads += batch.completedThread ? 1 : 0;
      if (batch.failedThread) failures.push(batch.failedThread);
    }
  };
  const changes = (messages: readonly unknown[], extra: object = {}) => ({
    detail: { "2": "ñ", "1": 1 },
    changedMessages: messages,
    removedMessageIds: [],
    activeTurnId: null,
    ...extra,
  });
  connection.exec("DELETE FROM orchestration_events");
  await step("compact nothing", () => {
    connection.exec("DELETE FROM thread_event_compaction");
    return compactAll();
  });
  const cases: Readonly<Record<string, readonly unknown[]>> = {
    repeated: [
      changes([message("a"), message("b")]),
      changes([message("a"), message("b", { text: TEXTS[0] })]),
      changes([message("a"), message("b", { text: TEXTS[0] })]),
      changes([message("a", { text: TEXTS[1] })]),
      changes([message("a", { text: TEXTS[2] }), message("c")]),
      changes([message("a", { text: TEXTS[3] })], { activeTurnId: undefined }),
      changes([message("a", { text: "Last" })]),
    ],
    twice: [
      changes([message("a"), message("a", { text: "Second" }), message("b")]),
      changes([message("a", { text: "Second" }), message("a"), message("b")]),
      changes([message("a"), message("b")]),
    ],
    removed: [
      changes([message("a"), message("b"), message("c")]),
      changes([message("a"), message("c")], { removedMessageIds: ["b"] }),
      changes([message("a"), message("b"), message("c")]),
      changes([], { removedMessageIds: ["a", "none"] }),
      changes([message("a")], { removedMessageIds: ["a"] }),
      changes([message("a")], { removedMessageIds: 5 }),
    ],
    turns: [
      changes([message("a")], { activeTurnId: "turn-1" }),
      changes([message("a")], { activeTurnId: "turn-1" }),
      changes([message("a")], { activeTurnId: undefined }),
      changes([message("a")], { activeTurnId: 7 }),
      changes([message("a", { turnId: "turn-1" })]),
    ],
    singles: [
      { appendedMessage: message("a") },
      { streamedMessage: message("a", { text: "Longer", status: "streaming" }) },
      changes([message("a", { text: "Longer", status: "streaming" })]),
      { importedMessage: message("a", { text: "Imported", createdAt: at(90) }) },
      { importedMessage: message("n", { createdAt: at(1) }) },
      changes([message("a", { text: "Imported" }), message("n")]),
      { streamedMessage: message("a", { text: "Done" }), activeTurnId: "t" },
      { appendedMessage: { id: 5 } },
      changes([message("a", { text: "Done" })]),
    ],
    snapshots: [
      changes([message("a")]),
      {
        snapshot: {
          agentId: "agent-1",
          threadId: "x",
          activeTurnId: null,
          revision: 3,
          messages: [message("a"), message("z")],
        },
      },
      changes([message("a"), message("z"), { id: "bad" }]),
      changes([{ id: "bad" }]),
      changes([null, message("a"), 5]),
      { snapshot: null, changedMessages: [message("a")] },
      { snapshot: { messages: "no" } },
      changes([message("a")]),
      { detail: 1 },
      [1, 2],
      null,
      "text",
    ],
    old: [
      changes([
        { ...message("a"), senderBotId: "bot-1" },
        { ...message("b"), trace: { broken: true } },
      ]),
      changes([{ ...message("a"), senderAgentId: "bot-1" }, message("b")]),
      changes([
        { ...message("a"), senderBotId: "bot-1" },
        { ...message("c"), author: "bot" },
      ]),
      changes([message("q", { author: "user", delivery: { id: "q", status: "queued", position: 1 } })]),
      changes([
        message("q", { author: "user", delivery: { id: "q", status: "queued", position: 1 }, createdAt: at(50) }),
      ]),
      changes([{ ...message("q", { author: "user" }), delivery: { id: "q", status: "completed" } }]),
    ],
  };
  for (const [name, payloads] of Object.entries(cases)) {
    const threadId = `case-${name}`;
    seedThread(database, threadId);
    for (const [index, payload] of payloads.entries())
      event(threadId, payload, index % 5 === 4 ? "conversation.mailbox-reconciled" : UPDATED, index % 4 !== 3);
    await step(`compact ${name}`, () => compactAll());
    await step(`events ${name}`, () => rows(threadId));
  }
  seedThread(database, "case-text");
  const text = JSON.stringify(message("a"));
  const half = text.replace("Message a", "\\ud83d \\\\ud83d");
  raw("case-text", `{"changedMessages":[${text},${half.replace('"id":"a"', '"id":"h"')}],"x":1.5}`, UPDATED, "text-1");
  raw("case-text", `{"changedMessages":[${text}],"y":"\\ud83d","x":1000}`, UPDATED, "text-2");
  raw(
    "case-text",
    `{"x":[1,2],"changedMessages":[${text},${half},${JSON.stringify(message("b", { text: TEXTS[1] }))},${half.replace('"id":"a"', '"id":"w"')}],"y":"\\ud83d"}`,
    UPDATED,
    "text-3",
  );
  raw(
    "case-text",
    `{"x":1,"changedMessages":[${text.replace('"id":"a"', '"id":"b"')},${half.replace('"id":"a"', '"id":"w"')},${half.replace('"id":"a"', '"id":"v"')}]}`,
    UPDATED,
    "text-4",
  );
  await step("compact text", () => compactAll());
  await step("events text", () => rows("case-text"));
  const list = (...ids: string[]) => ids.map((id) => JSON.stringify(message(id))).join();
  const odd: readonly string[] = [
    "1e999",
    " -1e999 ",
    `{"x":[1e999,-1E+999,"1e999 \\" 1e999",1e-999],"changedMessages":[${list("a", "c")}]}`,
    `{"changedMessages":[${list("a").replace("{", '{"size":1e999,')},${list("c")}]}`,
    `{"changedMessages":${JSON.stringify(nested(200))}}`,
    `{"changedMessages":[],"changedMessages":[${list("a", "c")}]}`,
    `{ "z" : -0.0 , "changedMessages" : [ ${list("a")} ,\n${list("c")} ] , "x" : 1.0 , "y" : [ 1E2 , 1.50 , 12345678901234567890 , true ] }`,
    `{"changed\\u004dessages":[${list("a", "c")}],"x":"\\/\\u00e9\\u2028\\u001F\\ud83d\\ude00\\b"}`,
    `{"b":{"x":1,"10":2,"9":3,"01":4},"changedMessages":[${list("a", "c")}],"7":1,"4294967295":2,"4294967294":3,"-1":4,"0":5}`,
    `{"y":"\\uD83D\\/ \\udE00","changedMessages":[${list("a", "c")}],"x":1.0}`,
    `{"\\ud83d":1.0,"changedMessages":[${list("a", "c")}]}`,
    ...[120, 123, 124, 125, 126, 127, 128].flatMap((depth) => [
      `{"x":${JSON.stringify(nested(depth - 1))},"changedMessages":[${list("a", "c")}]}`,
      `{"changedMessages":[${list("a", "c").replace("{", `{"x":${JSON.stringify(nested(depth - 3))},`)}]}`,
    ]),
  ];
  for (const [index, payload] of odd.entries()) {
    const threadId = `odd-${index}`;
    seedThread(database, threadId);
    event(threadId, changes([message("a"), message("b")]));
    event(threadId, changes([message("a"), message("b")]));
    raw(threadId, payload, UPDATED, `odd-${index}`);
    event(threadId, changes([message("a"), message("d")]));
    await step(`compact odd ${index}`, () => compactAll());
    await step(`events odd ${index}`, () => {
      const stored = rows(threadId);
      return { count: stored.length, odd: stored[2]?.payload_json, sha256: sha256(JSON.stringify(stored)) };
    });
    connection.prepare("DELETE FROM projection_threads WHERE thread_id = ?").run(threadId);
    connection.prepare("DELETE FROM orchestration_events WHERE aggregate_id = ?").run(threadId);
  }

  const pick = random(7);
  seedThread(database, "random");
  const stamp = () => Array.from({ length: 12 }, (_, index) => message(`m${index}`, { text: `Text ${pick(4)}` }));
  const some = () => stamp().filter(() => pick(3) > 0);
  const kinds = [
    () => changes(some()),
    () => changes(some(), { removedMessageIds: [`m${pick(12)}`] }),
    () => changes(some(), { activeTurnId: pick(2) ? "turn" : undefined }),
    () => ({ streamedMessage: message(`m${pick(12)}`, { text: "Stream", status: "streaming" }) }),
    () => ({ importedMessage: message(`m${pick(20)}`, { text: `Import ${pick(3)}`, createdAt: at(pick(60)) }) }),
    () => changes([...some(), message(`m${pick(12)}`)]),
    () => changes([message(`m${pick(12)}`, { text: `Text ${pick(4)}` })]),
    () => changes([message(`m${pick(12)}`, { text: `Text ${pick(4)}` })]),
  ];
  const fill = (count: number) => {
    for (let index = 0; index < count; index++) event("random", kinds[pick(kinds.length)]?.(), UPDATED, pick(5) > 0);
  };
  const digest = () => sha256(JSON.stringify(rows("random")));
  fill(900);
  await step("compact random", () => compactAll());
  await step("events random", () => ({ count: rows("random").length, digest: digest() }));
  await step("compact again too early", () => compactAll());
  await step("compact again", () => {
    connection.exec("DELETE FROM thread_event_compaction");
    return { ...compactAll(), digest: digest() };
  });
  await step("compact with new events between batches", () => {
    connection.exec("DELETE FROM thread_event_compaction");
    fill(600);
    const first = database.compactThreadEvents();
    fill(5);
    return { done: first.done, ...compactAll(), digest: digest() };
  });
  await step("compact restarts", () => {
    connection.exec("DELETE FROM thread_event_compaction WHERE thread_id = 'random'");
    const failures: unknown[] = [];
    for (let index = 0; index < 12; index++) {
      const batch = database.compactThreadEvents();
      if (batch.failedThread) failures.push(batch.failedThread);
      connection.prepare("DELETE FROM orchestration_events WHERE event_id = ?").run(`event-${events - 600 + index}`);
      fill(1);
      connection
        .prepare("INSERT INTO projection_deleted_thread_messages VALUES ('random', ?, ?)")
        .run(`deleted-${index}`, at(index));
    }
    return failures;
  });
  await step("compact after restarts", () => compactAll().failures);
  await step("compact in a rollback", () => {
    connection.exec("DELETE FROM thread_event_compaction WHERE thread_id = 'case-repeated'");
    connection.exec("BEGIN IMMEDIATE");
    const first = database.compactThreadEvents();
    connection.exec("ROLLBACK");
    return { first, all: compactAll() };
  });
  await step("compact a removed thread", () => {
    connection.exec("DELETE FROM thread_event_compaction");
    database.compactThreadEvents();
    connection.exec("DELETE FROM projection_threads WHERE thread_id LIKE 'case-%'");
    return compactAll().failures;
  });
  connection.exec("DELETE FROM orchestration_events WHERE aggregate_id = 'random'");
  connection.exec("DELETE FROM projection_thread_activities");
  connection.exec("DELETE FROM orchestration_command_receipts");
  connection.exec("DELETE FROM projection_deleted_thread_messages");
};

const retentionSteps: Scenario<Stores> = async ({ database, step }) => {
  const { connection } = database;
  connection.exec("DELETE FROM projection_threads");
  connection.exec("DELETE FROM projection_channels");
  connection.exec("DELETE FROM sync_message_changes");
  const old = new Date(Date.now() - 40 * DAY).toISOString();
  const recent = new Date(Date.now() - DAY).toISOString();
  const activities = (owner: string, count: number, created: string) => {
    connection.exec("BEGIN");
    const insert = connection.prepare("INSERT INTO projection_thread_activities VALUES (?, ?, NULL, 'x', '{}', ?, ?)");
    for (let index = 0; index < count; index++) insert.run(`${owner}-${created}-${index}`, owner, created, index);
    connection.exec("COMMIT");
  };
  const tombstones = (scope: string, owner: string, count: number) => {
    connection.exec("BEGIN");
    const insert = connection.prepare(
      "INSERT INTO sync_message_changes (scope, owner_id, message_id, deleted) VALUES (?, ?, ?, ?)",
    );
    for (let index = 0; index < count; index++) insert.run(scope, owner, `m${index}`, index % 3 ? 1 : 0);
    connection.exec("COMMIT");
  };
  const left = () =>
    databaseRows(
      connection
        .prepare(
          `SELECT 'activity' AS kind, thread_id AS owner, count(*) AS rows, min(last_event_sequence) AS first
             FROM projection_thread_activities GROUP BY thread_id
           UNION ALL
           SELECT scope, owner_id, count(*), sum(deleted) FROM sync_message_changes GROUP BY scope, owner_id
           ORDER BY 1, 2`,
        )
        .all(),
    );
  await step("prune nothing", () => database.pruneRetention());
  await step("prune nothing batch", () => database.pruneRetentionBatch({ scope: "thread", afterOwnerId: null }));
  await step("prune nothing channel", () => database.pruneRetentionBatch({ scope: "channel", afterOwnerId: null }));
  for (const owner of ["o1", "o2", "o3"]) seedThread(database, owner);
  connection.exec("INSERT INTO projection_channels VALUES ('k1', '{}')");
  activities("o1", 520, old);
  activities("o2", 510, recent);
  activities("o3", 2_600, old);
  tombstones("thread", "o1", 1_010);
  tombstones("channel", "k1", 1_100);
  await step("prune full owner", () => database.pruneRetentionBatch({ scope: "thread", afterOwnerId: "o2" }));
  await step("prune after the last", () => database.pruneRetentionBatch({ scope: "thread", afterOwnerId: "o3" }));
  await step("left", () => left());
  await step("prune rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    const pruned = database.pruneRetention();
    connection.exec("ROLLBACK");
    return pruned;
  });
  await step("prune", () => database.pruneRetention());
  await step("prune again", () => database.pruneRetention());
  await step("pruned", () => left());
  connection.exec("DELETE FROM projection_thread_activities");
  connection.exec("DELETE FROM sync_message_changes");
};
