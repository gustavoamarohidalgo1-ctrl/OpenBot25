import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import {
  pinnedThreadMessageCount,
  pinnedThreadMessages,
  pinThreadMessage,
  threadMessagePinner,
  unpinThreadMessage,
} from "../src/backend/database/pinned-thread-messages";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/pinned-thread-messages");

const pinnerNative = (row: DynamicRecord) =>
  callNative.api.pinner(row.pinned_by_kind ?? null, row.pinned_by_id ?? null, row.pinned_by_name ?? null);
const pinColumnsNative = (pinnedBy: object) => callNative({ op: "pinColumnsFrom", pinnedBy });

const outDir = join(import.meta.dir, "..", ".openbot-build", "pinned-thread-messages-native-e2e");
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

const MESSAGE = {
  id: "m1",
  author: "user",
  text: "pinned",
  status: "completed",
  createdAt: "2026-01-01T00:00:00.000Z",
};
const VALID_ROW: DynamicRecord = {
  thread_id: "t1",
  message_json: JSON.stringify(MESSAGE),
  pinned_at: "2026-01-01",
  pinned_by_kind: "agent",
  pinned_by_id: "agent-1",
  pinned_by_name: null,
};

function pinnedFrom(row: DynamicRecord): unknown {
  const statement = { all: () => [row], get: () => row };
  const connection = Object.assign(new DatabaseSync(":memory:"), { prepare: () => statement });
  try {
    return pinnedThreadMessages(connection, ["t1"], 10)[0];
  } catch (error) {
    return error instanceof Error ? error.message : "unknown";
  }
}

const PINNER = { kind: "agent", agentId: "agent-1" };
const badColumn = (column: string) => `Invalid SQLite column ${column}.`;
const rowCases: Array<{ name: string; row: DynamicRecord; expected: unknown }> = [
  {
    name: "head:valid",
    row: {},
    expected: { threadId: "t1", message: MESSAGE, pinnedAt: "2026-01-01", pinnedBy: PINNER },
  },
  { name: "head:thread-number", row: { thread_id: 1 }, expected: badColumn("thread_id") },
  { name: "head:thread-before-message", row: { thread_id: null, message_json: 2 }, expected: badColumn("thread_id") },
  { name: "head:message-missing", row: { message_json: undefined }, expected: badColumn("message_json") },
  { name: "tail:pinned-at-number", row: { pinned_at: 5 }, expected: badColumn("pinned_at") },
  { name: "tail:kind-number", row: { pinned_by_kind: 3 }, expected: badColumn("pinned_by_kind") },
  {
    name: "tail:pinned-at-before-kind",
    row: { pinned_at: null, pinned_by_kind: 3 },
    expected: badColumn("pinned_at"),
  },
];
for (const entry of rowCases) {
  record(entry.name, same(pinnedFrom({ ...VALID_ROW, ...entry.row }), entry.expected), true);
}

const pinnerCases: Array<{ name: string; kind: string; id: unknown; by: unknown; expected: unknown }> = [
  { name: "agent", kind: "agent", id: "agent-1", by: null, expected: PINNER },
  {
    name: "person-sender",
    kind: "person",
    id: "u1",
    by: "Ann",
    expected: { kind: "person", sender: { id: "u1", name: "Ann" } },
  },
  { name: "person-no-name", kind: "person", id: "u1", by: null, expected: { kind: "person", sender: null } },
  {
    name: "person-empty-name",
    kind: "person",
    id: "u1",
    by: "",
    expected: { kind: "person", sender: { id: "u1", name: "" } },
  },
  { name: "agent-empty-id", kind: "agent", id: "", by: "Ann", expected: { kind: "person", sender: null } },
  { name: "agent-numeric-id", kind: "agent", id: 7, by: "Ann", expected: { kind: "person", sender: null } },
  {
    name: "person-accented-name",
    kind: "person",
    id: "u1",
    by: "Ann Ø",
    expected: { kind: "person", sender: { id: "u1", name: "Ann Ø" } },
  },
];
for (const entry of pinnerCases) {
  const row = { ...VALID_ROW, pinned_by_kind: entry.kind, pinned_by_id: entry.id, pinned_by_name: entry.by };
  const expected = { threadId: "t1", message: MESSAGE, pinnedAt: "2026-01-01", pinnedBy: entry.expected };
  record(`tail:${entry.name}`, same(pinnedFrom(row), expected), true);
}

const pinnerBad = pinnerNative({ pinned_by_kind: 3, pinned_by_id: "a", pinned_by_name: null });
record("pinner:bad-kind", same(pinnerBad, { kind: "badColumn", column: "pinned_by_kind" }), pinnerBad !== undefined);
const pinnerAgent = pinnerNative({ pinned_by_kind: "agent", pinned_by_id: "a1", pinned_by_name: null });
record(
  "pinner:agent",
  same(pinnerAgent, { kind: "ok", pinner: { kind: "agent", agentId: "a1" } }),
  pinnerAgent !== undefined,
);

const columnsAgent = pinColumnsNative({ kind: "agent", agentId: "a1" });
record("columns:agent", same(columnsAgent, { id: "a1", name: null }), columnsAgent !== undefined);
const columnsPerson = pinColumnsNative({ kind: "person", sender: { id: "u1", name: "Ann" } });
record("columns:person", same(columnsPerson, { id: "u1", name: "Ann" }), columnsPerson !== undefined);
const columnsNone = pinColumnsNative({ kind: "person", sender: null });
record("columns:person-none", same(columnsNone, { id: null, name: null }), columnsNone !== undefined);

const root = await mkdtemp(join(tmpdir(), "openbot-pinned-messages-native-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;
db.prepare(
  "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?)",
).run("t1", "agent-1", "Thread", "2026-01-01T00:00:00.000Z", "2026-01-01T00:00:00.000Z", 1);
const messageJson = JSON.stringify({
  id: "m1",
  author: "user",
  text: "pinned text",
  status: "completed",
  createdAt: "2026-01-01T00:00:00.000Z",
});
db.prepare(
  `INSERT INTO projection_thread_messages
     (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
).run("t1", "m1", "turn-1", "user", "completed", null, "2026-01-01T00:00:00.000Z", 0, messageJson, 1);
pinThreadMessage(db, "t1", "m1", "2026-01-02T00:00:00.000Z", { kind: "agent", agentId: "agent-1" });

const pins = pinnedThreadMessages(db, ["t1"], 10);
record("wired:pins", pins.length === 1 && pinnedThreadMessageCount(db, "t1") === 1, true);
record(
  "wired:pin-content",
  same(pins, [
    {
      threadId: "t1",
      message: JSON.parse(messageJson),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "agent", agentId: "agent-1" },
    },
  ]),
  true,
);
record("wired:pinner", same(threadMessagePinner(db, "t1", "m1"), { kind: "agent", agentId: "agent-1" }), true);
record("wired:no-threads", pinnedThreadMessages(db, [], 10).length === 0, true);
record("wired:missing-pinner", threadMessagePinner(db, "t1", "nope") === null, true);
unpinThreadMessage(db, "t1", "m1");
record("wired:unpin", pinnedThreadMessageCount(db, "t1") === 0, true);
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
  throw new Error(`${report.failed} pinned thread message case(s) differ. See ${join(outDir, "report.json")}`);
}
