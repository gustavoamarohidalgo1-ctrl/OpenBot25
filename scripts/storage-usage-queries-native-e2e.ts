import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { storagePlacementPage, storageThreadSize, storageThreads } from "../src/backend/database/storage-usage-queries";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { nativeCall } from "../src/backend/native-request";

type StoragePlacementRowValues = { attachmentId: unknown; ownerId: unknown; createdAt: unknown };
const callNative = nativeCall("openbot_native_database_usage_helpers_v1");
const storagePlacementPageNative = (rows: readonly StoragePlacementRowValues[], limit: number) =>
  callNative<unknown>({ op: "placementPage", rows, limit });

const outDir = join(import.meta.dir, "..", ".openbot-build", "storage-usage-queries-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function pageRow(
  attachmentId: unknown,
  ownerId: unknown,
  createdAt: unknown = "2026-01-01T00:00:00.000Z",
): StoragePlacementRowValues {
  return { attachmentId, ownerId, createdAt };
}

const pageCases: Array<{
  name: string;
  rows: StoragePlacementRowValues[];
  limit: number;
  expected: unknown;
}> = [
  {
    name: "valid-full-page",
    rows: [pageRow("t1:m1:att1", "t1:m1"), pageRow("t1:m2:att2", "t1:m2")],
    limit: 2,
    expected: {
      kind: "ok",
      placements: [
        { attachmentId: "att1", threadId: "t1", messageId: "m1", createdAt: "2026-01-01T00:00:00.000Z" },
        { attachmentId: "att2", threadId: "t1", messageId: "m2", createdAt: "2026-01-01T00:00:00.000Z" },
      ],
      nextId: "t1:m2:att2",
    },
  },
  {
    name: "partial-page-null-next",
    rows: [pageRow("t1:m1:att1", "t1:m1")],
    limit: 5,
    expected: {
      kind: "ok",
      placements: [{ attachmentId: "att1", threadId: "t1", messageId: "m1", createdAt: "2026-01-01T00:00:00.000Z" }],
      nextId: null,
    },
  },
  {
    name: "empty-page",
    rows: [],
    limit: 5,
    expected: { kind: "ok", placements: [], nextId: null },
  },
  {
    name: "skips-invalid-owners",
    rows: [
      pageRow("nocolon", "nocolonatt"),
      pageRow(":m1:att", ":m1"),
      pageRow("other:m1:att", "t1:m1"),
      pageRow("t1:m1:", "t1:m1"),
      pageRow("t1::att", "t1:"),
      pageRow("t1:m9:att9", "t1:m9"),
    ],
    limit: 10,
    expected: {
      kind: "ok",
      placements: [{ attachmentId: "att9", threadId: "t1", messageId: "m9", createdAt: "2026-01-01T00:00:00.000Z" }],
      nextId: null,
    },
  },
  {
    name: "skipped-row-bad-created-ignored",
    rows: [pageRow("other:m1:att", "t1:m1", 42), pageRow("t1:m1:att1", "t1:m1")],
    limit: 5,
    expected: {
      kind: "ok",
      placements: [{ attachmentId: "att1", threadId: "t1", messageId: "m1", createdAt: "2026-01-01T00:00:00.000Z" }],
      nextId: null,
    },
  },
  {
    name: "next-from-skipped-last",
    rows: [pageRow("t1:m1:att1", "t1:m1"), pageRow("zz:last", "t1:m1")],
    limit: 2,
    expected: {
      kind: "ok",
      placements: [{ attachmentId: "att1", threadId: "t1", messageId: "m1", createdAt: "2026-01-01T00:00:00.000Z" }],
      nextId: "zz:last",
    },
  },
  {
    name: "bad-attachment-id",
    rows: [pageRow(7, "t1:m1")],
    limit: 5,
    expected: { kind: "badColumn", column: "attachment_id" },
  },
  {
    name: "bad-owner-id",
    rows: [pageRow("t1:m1:att1", 9)],
    limit: 5,
    expected: { kind: "badColumn", column: "owner_id" },
  },
  {
    name: "bad-created-at-accepted",
    rows: [pageRow("t1:m1:att1", "t1:m1", 42)],
    limit: 5,
    expected: { kind: "badColumn", column: "created_at" },
  },
  {
    name: "message-id-with-colon",
    rows: [pageRow("t1:m:1:att1", "t1:m:1")],
    limit: 5,
    expected: {
      kind: "ok",
      placements: [{ attachmentId: "att1", threadId: "t1", messageId: "m:1", createdAt: "2026-01-01T00:00:00.000Z" }],
      nextId: null,
    },
  },
  {
    name: "spanish-ids",
    rows: [pageRow("canción:año 😀:“foto”\u00a0", "canción:año 😀")],
    limit: 1,
    expected: {
      kind: "ok",
      placements: [
        {
          attachmentId: "“foto”\u00a0",
          threadId: "canción",
          messageId: "año 😀",
          createdAt: "2026-01-01T00:00:00.000Z",
        },
      ],
      nextId: "canción:año 😀:“foto”\u00a0",
    },
  },
];

for (const entry of pageCases) {
  const native = storagePlacementPageNative(entry.rows, entry.limit);
  record(`page:${entry.name}`, same(native, entry.expected), native !== undefined);
}

function fakeDatabase(row: DynamicRecord): DatabaseSync {
  const memory = new DatabaseSync(":memory:");
  memory.exec(`CREATE TABLE projection_channel_contexts (thread_id);
    CREATE TABLE projection_threads (thread_id, agent_id, title, updated_at);`);
  memory
    .prepare("INSERT INTO projection_threads (thread_id, agent_id, title) VALUES (?, ?, ?)")
    .run(sqlValue(row.thread_id), sqlValue(row.agent_id), sqlValue(row.title));
  return memory;
}

const sqlValue = (value: unknown) => (typeof value === "string" || typeof value === "number" ? value : null);

function threadColumns(row: DynamicRecord): unknown {
  try {
    return storageThreads(fakeDatabase(row))[0];
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

for (const { name, actual, expected } of [
  {
    name: "thread:valid",
    actual: threadColumns({ thread_id: "t1", agent_id: "a1", title: "Chat" }),
    expected: { threadId: "t1", agentId: "a1", title: "Chat" },
  },
  {
    name: "thread:accented",
    actual: threadColumns({ thread_id: "t1", agent_id: "a1", title: "Café" }),
    expected: { threadId: "t1", agentId: "a1", title: "Café" },
  },
  {
    name: "thread:thread-number",
    actual: threadColumns({ thread_id: 1, agent_id: "a1", title: "Chat" }),
    expected: "Invalid SQLite column thread_id.",
  },
  {
    name: "thread:agent-missing",
    actual: threadColumns({ thread_id: "t1", title: "Chat" }),
    expected: "Invalid SQLite column agent_id.",
  },
  {
    name: "thread:title-null",
    actual: threadColumns({ thread_id: "t1", agent_id: "a1", title: null }),
    expected: "Invalid SQLite column title.",
  },
  {
    name: "thread:thread-before-agent",
    actual: threadColumns({ thread_id: null, agent_id: 2, title: 3 }),
    expected: "Invalid SQLite column thread_id.",
  },
]) {
  record(name, isDeepStrictEqual(actual, expected), true);
}

const root = await mkdtemp(join(tmpdir(), "openbot-storage-usage-native-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;
db.prepare(
  "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?)",
).run("t1", "agent-1", "Chat One", "2026-01-01T00:00:00.000Z", "2026-01-01T00:00:00.000Z", 1);
db.prepare(
  "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?)",
).run("t2", "agent-2", "Chat Two", "2026-01-01T00:00:00.000Z", "2026-01-01T00:00:00.000Z", 1);
db.prepare(
  `INSERT INTO projection_thread_messages
     (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
).run(
  "t1",
  "m1",
  "turn-1",
  "user",
  "completed",
  null,
  "2026-01-01T00:00:00.000Z",
  0,
  JSON.stringify({ id: "m1", text: "hello" }),
  1,
);
db.prepare(
  `INSERT INTO projection_attachments
     (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
   VALUES (?, 'thread-message', ?, ?, ?, ?, ?, ?)`,
).run("t1:m1:att1", "t1:m1", "att.txt", "att.txt", "{}", "2026-01-01T00:00:00.000Z", 1);
db.prepare(
  `INSERT INTO projection_attachments
     (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
   VALUES (?, 'thread-message', ?, ?, ?, ?, ?, ?)`,
).run("badrow", "t1:m1", "bad.txt", "bad.txt", "{}", "2026-01-01T00:00:00.000Z", 1);

record(
  "wired:threads",
  same(storageThreads(db), [
    { threadId: "t1", agentId: "agent-1", title: "Chat One" },
    { threadId: "t2", agentId: "agent-2", title: "Chat Two" },
  ]),
  true,
);
record(
  "wired:agent-threads",
  same(storageThreads(db, "agent-2"), [{ threadId: "t2", agentId: "agent-2", title: "Chat Two" }]),
  true,
);
const size = storageThreadSize(db, "t1");
record("wired:size", size.messageCount === 1 && size.bytes > 0, true);
record("wired:missing-size", same(storageThreadSize(db, "nope"), { messageCount: 0, bytes: 0 }), true);
record(
  "wired:page",
  same(storagePlacementPage(db, "", 10), {
    placements: [{ attachmentId: "att1", threadId: "t1", messageId: "m1", createdAt: "2026-01-01T00:00:00.000Z" }],
    nextId: null,
  }),
  true,
);
db.prepare("UPDATE projection_threads SET title = ? WHERE thread_id = 't2'").run("Café “dos” 😀");
record("wired:spanish-title", storageThreads(db, "agent-2")[0]?.title === "Café “dos” 😀", true);
record("wired:page-after", same(storagePlacementPage(db, "t1:m1:att1", 10), { placements: [], nextId: null }), true);
database.close();

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} storage usage case(s) differ. See ${join(outDir, "report.json")}`);
}
