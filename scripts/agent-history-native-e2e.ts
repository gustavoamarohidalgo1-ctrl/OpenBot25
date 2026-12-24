import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { AgentExchangeSummary, QueueDelivery } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { readAgentHistoryInNativeProcess } from "../src/backend/database/agent-history-native";
import {
  type AgentHistorySelection,
  HistoryReferenceUnavailable,
  prepareAgentHistoryRead,
} from "../src/backend/database/agent-history-queries";
import { refreshThreadOrder } from "../src/backend/database/thread-message-order";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-history-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-history-read.exe" : "openbot-history-read",
);
const D = (second: number) => `2026-09-01T12:00:${String(second).padStart(2, "0")}.000Z`;

function exists(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

mkdirSync(OUT, { recursive: true });
if (!exists(BINARY)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-history-read",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The history read binary did not build.");
}

const root = await mkdtemp(join(tmpdir(), "openbot-agent-history-native-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;

const insertThread = db.prepare(
  `INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
   VALUES (?, ?, ?, ?, ?, 1)`,
);
insertThread.run("t1", "agent-1", "Chat one", D(0), D(0));
insertThread.run("t2", "agent-2", "Chat two", D(0), D(0));

interface SeedMessageExtra {
  itemType?: string;
  source?: "user" | "assistant" | "agent" | "system";
  turnId?: string;
  exchange?: AgentExchangeSummary;
  delivery?: Pick<QueueDelivery, "id" | "recipientAgentId" | "status" | "position">;
}

function messageJson(
  id: string,
  author: string,
  text: string,
  createdAt: string,
  extra: SeedMessageExtra = {},
): string {
  return JSON.stringify({ id, author, text, status: "completed", createdAt, ...extra });
}

const insertMessage = db.prepare(
  `INSERT INTO projection_thread_messages
     (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence)
   VALUES ('t1', ?, ?, ?, 'completed', ?, ?, ?, ?, 1)`,
);
const seed: [string, string | null, string, string | null, string, number, string][] = [
  [
    "m-old-user",
    "turn-old",
    "user",
    null,
    D(1),
    0,
    messageJson("m-old-user", "user", "before reset question", D(1), { turnId: "turn-old" }),
  ],
  [
    "m-old-answer",
    "turn-old",
    "assistant",
    null,
    D(2),
    1,
    messageJson("m-old-answer", "assistant", "before reset answer", D(2), { turnId: "turn-old" }),
  ],
  [
    "m-reset",
    null,
    "system",
    "context-reset",
    D(3),
    2,
    messageJson("m-reset", "system", "Context reset", D(3), { itemType: "context-reset", source: "system" }),
  ],
  [
    "m-exchange",
    null,
    "system",
    "agent-exchange",
    D(4),
    3,
    messageJson("m-exchange", "system", "", D(4), {
      itemType: "agent-exchange",
      source: "agent",
      exchange: {
        direction: "outgoing",
        messageId: "ext-1",
        senderAgentId: "agent-1",
        recipientAgentIds: ["agent-2"],
        replyToMessageId: null,
        deliveries: [],
      },
    }),
  ],
  [
    "m-new-user",
    "turn-new",
    "user",
    null,
    D(5),
    4,
    messageJson("m-new-user", "user", "after reset question", D(5), { turnId: "turn-new" }),
  ],
  [
    "m-new-answer",
    "turn-new",
    "assistant",
    null,
    D(6),
    5,
    messageJson("m-new-answer", "assistant", "after reset answer", D(6), { turnId: "turn-new" }),
  ],
  [
    "m-commentary",
    "turn-new",
    "assistant",
    "commentary",
    D(7),
    6,
    messageJson("m-commentary", "assistant", "working", D(7), { itemType: "commentary", turnId: "turn-new" }),
  ],
  [
    "m-running",
    null,
    "user",
    null,
    D(8),
    7,
    messageJson("m-running", "user", "running question", D(8), {
      source: "user",
      delivery: { id: "d1", recipientAgentId: "agent-1", status: "running", position: 1 },
    }),
  ],
];
for (const row of seed) insertMessage.run(...row);
refreshThreadOrder(db, "t1");

type Outcome =
  | { ok: true; value: ReturnType<OpenBotDatabase["readAgentHistory"]> }
  | { ok: false; name: string; message: string; reference: boolean };

function syncOutcome(agentId: string, threadId: string, selection: AgentHistorySelection): Outcome {
  try {
    return { ok: true, value: database.readAgentHistory(agentId, threadId, selection) };
  } catch (error) {
    const err = error instanceof Error ? error : new Error(String(error));
    return {
      ok: false,
      name: err.constructor.name,
      message: err.message,
      reference: error instanceof HistoryReferenceUnavailable,
    };
  }
}

function nativeOutcome(
  result: Effect.Effect<ReturnType<OpenBotDatabase["readAgentHistory"]>, Error>,
): Promise<Outcome> {
  return Effect.runPromise(Effect.result(result)).then((resolved) => {
    if (resolved._tag === "Success") return { ok: true as const, value: resolved.success };
    const err = resolved.failure;
    return {
      ok: false as const,
      name: err.constructor.name,
      message: err.message,
      reference: err instanceof HistoryReferenceUnavailable,
    };
  });
}

const selections: { name: string; agentId: string; threadId: string; selection: AgentHistorySelection }[] = [
  { name: "latest", agentId: "agent-1", threadId: "t1", selection: { limit: 20 } },
  { name: "across-resets", agentId: "agent-1", threadId: "t1", selection: { limit: 20, acrossResets: true } },
  { name: "assistant-limit-1", agentId: "agent-1", threadId: "t1", selection: { limit: 1, author: "assistant" } },
  { name: "before-answer", agentId: "agent-1", threadId: "t1", selection: { limit: 20, before: "m-new-answer" } },
  { name: "by-message", agentId: "agent-1", threadId: "t1", selection: { limit: 20, messageId: "m-new-answer" } },
  {
    name: "by-exchange-across",
    agentId: "agent-1",
    threadId: "t1",
    selection: { limit: 20, acrossResets: true, outgoing: true, messageId: "ext-1" },
  },
  { name: "active-user", agentId: "agent-1", threadId: "t1", selection: { limit: 20, activeUserMessages: true } },
  { name: "outgoing", agentId: "agent-1", threadId: "t1", selection: { limit: 20, outgoing: true } },
  { name: "wrong-agent", agentId: "agent-2", threadId: "t1", selection: { limit: 20 } },
  { name: "missing-thread", agentId: "agent-1", threadId: "t-missing", selection: { limit: 20 } },
  { name: "unknown-before", agentId: "agent-1", threadId: "t1", selection: { limit: 20, before: "nope" } },
  { name: "unknown-message", agentId: "agent-1", threadId: "t1", selection: { limit: 20, messageId: "nope" } },
];

const expected = selections.map((entry) => syncOutcome(entry.agentId, entry.threadId, entry.selection));
const planSql = selections.map(
  (entry) => prepareAgentHistoryRead(entry.agentId, entry.threadId, entry.selection).rows(null).sql,
);
database.close();

const source = { databasePath: join(root, "openbot.db"), nativePath: BINARY };
for (let index = 0; index < selections.length; index += 1) {
  const entry = selections[index];
  assert.ok(entry);
  const actual = await nativeOutcome(
    readAgentHistoryInNativeProcess(source, entry.agentId, entry.threadId, entry.selection),
  );
  assert.deepEqual(actual, expected[index], `native history differs for ${entry.name}`);
  assert.equal(
    prepareAgentHistoryRead(entry.agentId, entry.threadId, entry.selection).rows(null).sql,
    planSql[index],
    `prepared SQL changed for ${entry.name}`,
  );
}

const missingDb = await nativeOutcome(
  readAgentHistoryInNativeProcess({ databasePath: join(root, "missing.db"), nativePath: BINARY }, "agent-1", "t1", {
    limit: 20,
  }),
);
assert.equal(missingDb.ok, false, "a missing database must fail in the native process");

const missingBinary = await nativeOutcome(
  readAgentHistoryInNativeProcess({ ...source, nativePath: join(root, "no-such-binary") }, "agent-1", "t1", {
    limit: 20,
  }),
);
assert.equal(missingBinary.ok, false, "a missing binary must fail closed");

const latest = expected[0];
assert.ok(latest);
if (!latest.ok) throw new Error("The latest selection failed on the main thread.");
assert.equal(latest.value.resetMessageId, "m-reset");
assert.deepEqual(
  latest.value.messages.map((row) => row.message.id),
  ["m-new-answer", "m-new-user"],
);

const report = {
  passed: true,
  selections: selections.length,
  messagesBySelection: expected.map((entry) => (entry.ok ? entry.value.messages.length : entry.name)),
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
