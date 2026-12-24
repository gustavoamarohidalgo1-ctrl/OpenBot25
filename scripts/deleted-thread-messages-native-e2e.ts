import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { deletedThreadMessageIds, withoutDeletedMessages } from "../src/backend/database/deleted-thread-messages";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { nativeAdapter } from "../src/backend/native-request";

type DeletedScrubMode = { kind: "message" } | { kind: "deleted"; messageId: string };
const callNative = nativeAdapter("database/deleted-thread-messages");
function scrubbedPayloadNative(payload: DynamicRecord, mode: DeletedScrubMode): DynamicRecord | null | undefined {
  const messageId = mode.kind === "deleted" ? mode.messageId : "";
  const json = callNative.select("text", { op: "scrubPayloadDocument", payload, mode: mode.kind, messageId }, "json");
  return json === undefined ? undefined : JSON.parse(json);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "deleted-thread-messages-native-e2e");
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

const deletedMode: DeletedScrubMode = { kind: "deleted", messageId: "m1" };
const messageMode: DeletedScrubMode = { kind: "message" };

const scrubCases: Array<{
  name: string;
  payload: DynamicRecord;
  mode: DeletedScrubMode;
  expected: DynamicRecord | null;
}> = [
  {
    name: "deleted:snapshot-filter",
    payload: { snapshot: { messages: [{ id: "m1" }, { id: "m2" }] } },
    mode: deletedMode,
    expected: { snapshot: { messages: [{ id: "m2" }] } },
  },
  {
    name: "deleted:changed-filter",
    payload: { changedMessages: [{ id: "m1", x: 1 }, { id: "m3" }] },
    mode: deletedMode,
    expected: { changedMessages: [{ id: "m3" }] },
  },
  {
    name: "deleted:appended-removed",
    payload: { appendedMessage: { id: "m1" } },
    mode: deletedMode,
    expected: { changedMessages: [] },
  },
  {
    name: "deleted:streamed-nonarray-changed",
    payload: { streamedMessage: { id: "m1" }, changedMessages: "keep" },
    mode: deletedMode,
    expected: { changedMessages: [] },
  },
  {
    name: "deleted:no-match",
    payload: { snapshot: { messages: [{ id: "m2" }] }, other: 1 },
    mode: deletedMode,
    expected: null,
  },
  {
    name: "deleted:key-order",
    payload: { z: 1, snapshot: { messages: [{ id: "m1" }], other: 9 }, a: 2 },
    mode: deletedMode,
    expected: { z: 1, snapshot: { messages: [], other: 9 }, a: 2 },
  },
  {
    name: "deleted:both-lists",
    payload: {
      snapshot: { messages: [{ id: "m1" }, { id: "m2" }] },
      changedMessages: [{ id: "m1" }],
      importedMessage: { id: "m1", text: "gone" },
    },
    mode: deletedMode,
    expected: {
      snapshot: { messages: [{ id: "m2" }] },
      changedMessages: [],
    },
  },
  {
    name: "deleted:snapshot-not-record",
    payload: { snapshot: [{ id: "m1" }] },
    mode: deletedMode,
    expected: null,
  },
  {
    name: "deleted:messages-not-array",
    payload: { snapshot: { messages: "m1" } },
    mode: deletedMode,
    expected: null,
  },
  {
    name: "message:filter-string-ids",
    payload: { snapshot: { messages: [{ id: "a" }, { plain: 1 }, { id: 2 }, "text"] } },
    mode: messageMode,
    expected: { snapshot: { messages: [{ plain: 1 }, { id: 2 }, "text"] } },
  },
  {
    name: "message:appended-string-id",
    payload: { appendedMessage: { id: "a" }, keep: true },
    mode: messageMode,
    expected: { keep: true, changedMessages: [] },
  },
  {
    name: "message:appended-numeric-id-kept",
    payload: { appendedMessage: { id: 7 } },
    mode: messageMode,
    expected: null,
  },
];

for (const entry of scrubCases) {
  const native = scrubbedPayloadNative(entry.payload, entry.mode);
  record(`scrub:${entry.name}`, same(native, entry.expected), native !== undefined);
}

const root = await mkdtemp(join(tmpdir(), "openbot-deleted-messages-native-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
database.connection
  .prepare(
    "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?)",
  )
  .run("t1", "agent-1", "Thread", "2026-01-01T00:00:00.000Z", "2026-01-01T00:00:00.000Z", 1);
database.connection
  .prepare("INSERT INTO projection_deleted_thread_messages (thread_id, message_id, deleted_at) VALUES (?, ?, ?)")
  .run("t1", "b", "2026-01-01T00:00:00.000Z");
database.connection
  .prepare("INSERT INTO projection_deleted_thread_messages (thread_id, message_id, deleted_at) VALUES (?, ?, ?)")
  .run("t1", "d", "2026-01-01T00:00:00.000Z");

interface WiredOutcome {
  ids: string[];
  kept: Array<{ id: string }>;
  keptEmpty: Array<{ id: string }>;
  keptNone: Array<{ id: string }>;
}

const wiredActual: WiredOutcome = {
  ids: [...deletedThreadMessageIds(database.connection, "t1")].sort(),
  kept: withoutDeletedMessages(database.connection, "t1", [{ id: "a" }, { id: "b" }, { id: "c" }, { id: "d" }]),
  keptEmpty: withoutDeletedMessages(database.connection, "t1", []),
  keptNone: withoutDeletedMessages(database.connection, "t2", [{ id: "a" }]),
};
record(
  "wired:without-deleted",
  same(wiredActual, {
      ids: ["b", "d"],
      kept: [{ id: "a" }, { id: "c" }],
      keptEmpty: [],
      keptNone: [{ id: "a" }],
    }),
  true,
);
database.close();

const nonascii = scrubbedPayloadNative({ snapshot: { messages: [{ id: "m1", text: "café" }] } }, deletedMode);
record("scrub:nonascii", same(nonascii, { snapshot: { messages: [] } }), true);

process.env.OPENBOT_DELETED_THREAD_MESSAGES_DISABLED = "1";
const disabledScrub = scrubbedPayloadNative({ changedMessages: [{ id: "m1" }] }, deletedMode);
delete process.env.OPENBOT_DELETED_THREAD_MESSAGES_DISABLED;
record("disabled:facade-fallback", disabledScrub === undefined, false);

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
  throw new Error(`${report.failed} deleted thread message case(s) differ. See ${join(outDir, "report.json")}`);
}
