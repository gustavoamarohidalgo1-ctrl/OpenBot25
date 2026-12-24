import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { keepNewMessagesAfterStored, readOrderInputs, refreshChangedOrder } from "../src/backend/database/thread-message-order";
import type { MessageOrderInputs } from "../src/backend/database/thread-message-order-types";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/thread-message-order");

interface ChangedOrderEntry {
  readonly messageId: string;
  readonly previous: MessageOrderInputs | null;
  readonly current: MessageOrderInputs | null;
}
const changedOrderNative = (entries: readonly ChangedOrderEntry[]) => callNative.api.changedOrder(entries);
const newMessageTimesNative = (floorMs: number, stored: readonly object[], unstored: readonly object[]) =>
  callNative.select("envelope", { op: "newMessageTimes", floorMs, stored, unstored });

const outDir = join(import.meta.dir, "..", ".openbot-build", "thread-message-order-native-e2e");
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

function summary(turn: string | null, inputs: string, keyed: boolean): MessageOrderInputs {
  return { turn, inputs, keyed };
}

function entry(
  messageId: string,
  previous: MessageOrderSummaryOrNull,
  current: MessageOrderSummaryOrNull,
): ChangedOrderEntry {
  return { messageId, previous, current };
}

type MessageOrderSummaryOrNull = ReturnType<typeof summary> | null;

const changedCases: Array<{
  name: string;
  entries: ChangedOrderEntry[];
  turns: string[];
  singles: string[];
}> = [
  { name: "empty", entries: [], turns: [], singles: [] },
  {
    name: "unchanged-keyed",
    entries: [entry("m1", summary("t1", "a", true), summary("t1", "a", true))],
    turns: [],
    singles: [],
  },
  {
    name: "unchanged-unkeyed",
    entries: [entry("m1", summary("t1", "a", false), summary("t1", "a", false))],
    turns: ["t1"],
    singles: [],
  },
  {
    name: "inputs-changed",
    entries: [entry("m1", summary("t1", "a", true), summary("t1", "b", true))],
    turns: ["t1"],
    singles: [],
  },
  {
    name: "turn-changed",
    entries: [entry("m1", summary("t1", "a", true), summary("t2", "a", true))],
    turns: ["t1", "t2"],
    singles: [],
  },
  {
    name: "new-turn-message",
    entries: [entry("m1", null, summary("t1", "a", true))],
    turns: ["t1"],
    singles: [],
  },
  {
    name: "new-single",
    entries: [entry("m1", null, summary(null, "a", true))],
    turns: [],
    singles: ["m1"],
  },
  {
    name: "removed-turn-message",
    entries: [entry("m1", summary("t1", "a", true), null)],
    turns: ["t1"],
    singles: [],
  },
  {
    name: "removed-single-null-turn",
    entries: [entry("m1", summary(null, "a", true), null)],
    turns: [],
    singles: [],
  },
  {
    name: "empty-turn-previous",
    entries: [entry("m1", summary("", "a", true), null)],
    turns: [],
    singles: [],
  },
  {
    name: "empty-turn-current",
    entries: [entry("m1", null, summary("", "a", true))],
    turns: [],
    singles: ["m1"],
  },
  {
    name: "turn-dedup-order",
    entries: [
      entry("m1", summary("t2", "a", true), null),
      entry("m2", summary("t1", "a", true), null),
      entry("m3", summary("t2", "b", true), null),
    ],
    turns: ["t2", "t1"],
    singles: [],
  },
  {
    name: "multiple-singles",
    entries: [entry("m2", null, summary(null, "a", true)), entry("m1", null, summary(null, "a", true))],
    turns: [],
    singles: ["m2", "m1"],
  },
];

for (const entryCase of changedCases) {
  const native = changedOrderNative(entryCase.entries);
  record(
    `changed:${entryCase.name}`,
    same(native, { turns: entryCase.turns, singles: entryCase.singles }),
    native !== undefined,
  );
}

function messageOf(id: string, createdAt: string): ConversationMessage {
  return {
    id,
    text: "hi",
    createdAt,
    author: "user",
    status: "completed",
  };
}

const directTimeCases: Array<{
  name: string;
  floorMs: number;
  stored: Array<{ index: number; storedAt: string; storedAtMs: number; messageMs: number }>;
  unstored: Array<{ index: number; createdAtMs: number }>;
  expectedStored: Array<{ index: number; createdAt: string }>;
  expectedAssignments: Array<{ index: number; epochMs: number }>;
}> = [
  {
    name: "stored-newer-only",
    floorMs: 1000,
    stored: [{ index: 0, storedAt: "s-new", storedAtMs: 2000, messageMs: 500 }],
    unstored: [],
    expectedStored: [{ index: 0, createdAt: "s-new" }],
    expectedAssignments: [],
  },
  {
    name: "stored-older-equal",
    floorMs: 1000,
    stored: [
      { index: 0, storedAt: "s-old", storedAtMs: 100, messageMs: 500 },
      { index: 1, storedAt: "s-eq", storedAtMs: 500, messageMs: 500 },
    ],
    unstored: [],
    expectedStored: [],
    expectedAssignments: [],
  },
  {
    name: "unstored-bumps",
    floorMs: 1000,
    stored: [],
    unstored: [
      { index: 2, createdAtMs: 900 },
      { index: 1, createdAtMs: 800 },
    ],
    expectedStored: [],
    expectedAssignments: [
      { index: 1, epochMs: 1001 },
      { index: 2, epochMs: 1002 },
    ],
  },
  {
    name: "unstored-stable-equal",
    floorMs: 1000,
    stored: [],
    unstored: [
      { index: 5, createdAtMs: 800 },
      { index: 3, createdAtMs: 800 },
    ],
    expectedStored: [],
    expectedAssignments: [
      { index: 5, epochMs: 1001 },
      { index: 3, epochMs: 1002 },
    ],
  },
  {
    name: "unstored-after-floor",
    floorMs: 1000,
    stored: [],
    unstored: [
      { index: 0, createdAtMs: 2000 },
      { index: 1, createdAtMs: 1500 },
    ],
    expectedStored: [],
    expectedAssignments: [],
  },
];

for (const entryCase of directTimeCases) {
  const native = newMessageTimesNative(entryCase.floorMs, entryCase.stored, entryCase.unstored);
  record(
    `times:${entryCase.name}`,
    same(native, { stored: entryCase.expectedStored, assignments: entryCase.expectedAssignments }),
    native !== undefined,
  );
}

function createDb(): DatabaseSync {
  const db = new DatabaseSync(":memory:");
  db.exec(
    `CREATE TABLE projection_thread_messages (
      message_id TEXT, thread_id TEXT, turn_id TEXT, created_at TEXT, ordinal INTEGER,
      author TEXT, item_type TEXT, message_json TEXT,
      group_start TEXT, group_first INTEGER, group_id TEXT, turn_rank INTEGER
    )`,
  );
  return db;
}

function insertRow(
  db: DatabaseSync,
  row: { id: string; turn: string | null; createdAt: string; ordinal: number; author: string },
): void {
  db.prepare(
    `INSERT INTO projection_thread_messages
       (message_id, thread_id, turn_id, created_at, ordinal, author, item_type, message_json)
     VALUES (?, 'thread-1', ?, ?, ?, ?, 'text', '{}')`,
  ).run(row.id, row.turn, row.createdAt, row.ordinal, row.author);
}

function seedRefreshDb(): DatabaseSync {
  const db = createDb();
  insertRow(db, { id: "m1", turn: "turn-1", createdAt: "2026-01-01T00:00:01.000Z", ordinal: 1, author: "user" });
  insertRow(db, { id: "m2", turn: "turn-1", createdAt: "2026-01-01T00:00:02.000Z", ordinal: 2, author: "assistant" });
  insertRow(db, { id: "m3", turn: null, createdAt: "2026-01-01T00:00:03.000Z", ordinal: 3, author: "user" });
  return db;
}

function dumpRows(db: DatabaseSync): string {
  return JSON.stringify(
    db
      .prepare(
        `SELECT message_id, group_start, group_first, group_id, turn_rank
       FROM projection_thread_messages ORDER BY message_id`,
      )
      .all(),
  );
}

const REFRESHED_ROWS = JSON.stringify([
  {
    message_id: "m1",
    group_start: "2026-01-01T00:00:01.000Z",
    group_first: 1,
    group_id: "turn:turn-1",
    turn_rank: 0,
  },
  {
    message_id: "m2",
    group_start: "2026-01-01T00:00:01.000Z",
    group_first: 1,
    group_id: "turn:turn-1",
    turn_rank: 3,
  },
  {
    message_id: "m3",
    group_start: "2026-01-01T00:00:03.000Z",
    group_first: 3,
    group_id: "message:m3",
    turn_rank: 0,
  },
]);

const refreshBefore = new Map<string, MessageOrderInputs>([
  ["m1", { turn: "turn-1", inputs: "stale", keyed: true }],
  ["m3", { turn: null, inputs: "stale", keyed: true }],
]);

const refreshActualDb = seedRefreshDb();
refreshChangedOrder(refreshActualDb, "thread-1", refreshBefore, ["m1", "m2", "m3"]);
const refreshRowRaw = refreshActualDb
  .prepare("SELECT group_id FROM projection_thread_messages WHERE message_id = 'm1'")
  .get();
const refreshGroupId =
  isDynamicRecord(refreshRowRaw) && typeof refreshRowRaw.group_id === "string" ? refreshRowRaw.group_id : null;
record(
  "wired:refresh-rows",
  dumpRows(refreshActualDb) === REFRESHED_ROWS,
  true,
);
record("wired:refresh-changed-order", refreshGroupId === "turn:turn-1", true);
refreshActualDb.close();

const FLOOR_ISO = "2999-01-01T00:00:00.000Z";

function seedTimesDb(): DatabaseSync {
  const db = createDb();
  insertRow(db, { id: "s1", turn: null, createdAt: FLOOR_ISO, ordinal: 1, author: "user" });
  insertRow(db, { id: "s2", turn: null, createdAt: "2026-01-01T00:00:00.000Z", ordinal: 2, author: "user" });
  db.prepare("UPDATE projection_thread_messages SET group_start = created_at").run();
  return db;
}

function timeMessages(): ConversationMessage[] {
  return [
    messageOf("s1", "2026-06-01T00:00:00.000Z"),
    messageOf("s2", "2027-01-01T00:00:00.000Z"),
    messageOf("u1", "2026-01-02T00:00:00.000Z"),
    messageOf("u2", "2026-01-01T00:00:00.000Z"),
    messageOf("u3", "2999-06-01T00:00:00.000Z"),
    messageOf("bad", "not-a-date"),
  ];
}

const timesActualDb = seedTimesDb();
const timesActualMessages = timeMessages();
keepNewMessagesAfterStored(timesActualDb, "thread-1", timesActualMessages);
const bumpedFirst = new Date(Date.parse(FLOOR_ISO) + 1).toISOString();
const bumpedSecond = new Date(Date.parse(FLOOR_ISO) + 2).toISOString();
record(
  "wired:new-message-times",
  timesActualMessages[0]?.createdAt === FLOOR_ISO &&
    timesActualMessages[1]?.createdAt === "2027-01-01T00:00:00.000Z" &&
    timesActualMessages[2]?.createdAt === bumpedSecond &&
    timesActualMessages[3]?.createdAt === bumpedFirst &&
    timesActualMessages[4]?.createdAt === "2999-06-01T00:00:00.000Z" &&
    timesActualMessages[5]?.createdAt === "not-a-date",
  true,
);
timesActualDb.close();

const earlyDb = createDb();
insertRow(earlyDb, { id: "s1", turn: null, createdAt: "2020-01-01T00:00:00.000Z", ordinal: 1, author: "user" });
const earlyMessages = [messageOf("u1", "2019-01-01T00:00:00.000Z")];
keepNewMessagesAfterStored(earlyDb, "thread-1", earlyMessages);
record(
  "wired:floor-not-future",
  earlyMessages[0]?.createdAt === "2019-01-01T00:00:00.000Z" && readOrderInputs(earlyDb, "thread-1", ["s1"]).size === 1,
  false,
);
earlyDb.close();

process.env.OPENBOT_THREAD_MESSAGE_ORDER_DISABLED = "1";
const disabledNative = changedOrderNative([]);
delete process.env.OPENBOT_THREAD_MESSAGE_ORDER_DISABLED;
record("disabled:native-undefined", disabledNative === undefined, false);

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
  throw new Error(`${report.failed} thread message order case(s) differ. See ${join(outDir, "report.json")}`);
}
