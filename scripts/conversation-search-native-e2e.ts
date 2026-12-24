import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { mainThreadConversationSearch } from "../src/backend/conversation-search";
import { messageSearchPage, messageSearchQuery } from "../src/backend/database/conversation-message-search";
import { startLineProcess } from "../src/backend/database/line-process";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-search-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-search.exe" : "openbot-conversation-search",
);
const NOW = "2026-09-01T12:00:00.000Z";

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
      "openbot-conversation-search",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The conversation search binary did not build.");
}

function exists(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

async function seed(): Promise<{ database: OpenBotDatabase; root: string }> {
  const root = await mkdtemp(join(tmpdir(), "openbot-conversation-search-native-"));
  const database = new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  const thread = database.connection.prepare(
    `INSERT INTO projection_threads (thread_id, agent_id, title, active_turn_id, created_at, updated_at, last_event_sequence)
     VALUES (?, 'agent-chief', 'Chief', NULL, ?, ?, 1)`,
  );
  const message = database.connection.prepare(
    `INSERT INTO projection_thread_messages
       (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence,
        group_start, group_first, group_id, turn_rank)
     VALUES (?, ?, NULL, 'user', 'completed', NULL, ?, ?, ?, 1, ?, 0, ?, 0)`,
  );
  const texts = ["café au lait", "naïve approach", "日本語のテスト", "well-known fact", "emoji test"];
  thread.run("thread-1", NOW, NOW);
  texts.forEach((text, index) => {
    message.run(
      "thread-1",
      `message-${index + 1}`,
      NOW,
      index,
      JSON.stringify({
        id: `message-${index + 1}`,
        author: "agent",
        status: "completed",
        text,
        createdAt: NOW,
        senderAgentId: "agent-chief",
        replyToMessageId: "",
        exchange: {
          direction: "outgoing",
          messageId: `exchange-${index + 1}`,
          senderAgentId: "agent-chief",
          recipientAgentIds: ["agent-helper"],
          replyToMessageId: "",
          deliveries: [],
        },
      }),
      NOW,
      `message:message-${index + 1}`,
    );
  });
  return { database, root };
}

const { database, root } = await seed();
const plan = {
  normalized: "café",
  agentId: null,
  limit: 10,
  offset: 0,
  includeSideThreads: false,
  excludedAgentIds: [],
  useIndex: false,
};
const main = await Effect.runPromise(
  mainThreadConversationSearch({
    path: join(root, "openbot.db"),
    connection: database.connection,
    prepareMessageSearch: () => plan,
  }).messages({ query: "café" }),
);

const search = await startLineProcess("conversation search", BINARY, []);
const native = await search.run<DynamicRecord[]>(
  { kind: "search", databasePath: join(root, "openbot.db"), ...messageSearchQuery(plan, true) },
  new AbortController().signal,
);
await search.close();

const nativePage = messageSearchPage(native, plan.offset);
assert.deepEqual(nativePage, main, "the native page differs from the main-thread page");
const report = {
  passed: true,
  query: plan.normalized,
  total: main.total,
  results: main.results.length,
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
database.close();
