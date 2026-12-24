import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { readProviderHistoryStagedItemsInNativeProcess, readProviderHistoryStagedTurnPageInNativeProcess } from "../src/backend/database/provider-history-native";
import type { ProviderHistoryNativeSource } from "../src/backend/database/provider-history-native-types";
import {
  compactedItemJson,
  type ProviderHistoryStagedTurnPage,
  type ProviderHistoryTurnCursor,
} from "../src/backend/database/provider-history-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-history-read-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-provider-history-read.exe" : "openbot-provider-history-read",
);
const NOW = "2026-09-01T12:00:00.000Z";
const SESSION = "session-1";
const TURN = "t-new-a";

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
      "openbot-provider-history-read",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The provider history read binary did not build.");
}

const root = await mkdtemp(join(tmpdir(), "openbot-provider-history-read-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;

db.prepare(
  `INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
   VALUES ('thread-1', 'agent-1', 'Chat one', ?, ?, 1)`,
).run(NOW, NOW);
db.prepare(
  `INSERT INTO provider_history_imports
     (session_id, thread_id, provider, external_session_id, cursor_json, state, created_at, updated_at)
   VALUES (?, 'thread-1', 'codex', 'external-1', NULL, 'active', ?, ?)`,
).run(SESSION, NOW, NOW);

const insertTurn = db.prepare(
  `INSERT INTO provider_history_turns
     (session_id, turn_id, turn_status, turn_started_at, complete, imported, updated_at)
   VALUES (?, ?, ?, ?, ?, ?, ?)`,
);
insertTurn.run(SESSION, "t-old", null, null, 0, 0, NOW);
insertTurn.run(SESSION, "t-null-a", "completed", null, 1, 0, NOW);
insertTurn.run(SESSION, "t-null-b", null, null, 0, 1, NOW);
insertTurn.run(SESSION, "t-mid", "completed", 2000, 1, 1, NOW);
insertTurn.run(SESSION, "t-new-a", "completed", 3000, 1, 0, NOW);
insertTurn.run(SESSION, "t-new-b", null, 3000, 0, 0, NOW);
insertTurn.run(SESSION, "t-top", "completed", 4000, 1, 1, NOW);
insertTurn.run(SESSION, "t-compact", "completed", 5000, 1, 1, NOW);

const insertItem = db.prepare(
  `INSERT INTO provider_history_staging
     (session_id, turn_id, item_key, item_index, item_json, imported, updated_at)
   VALUES (?, ?, ?, ?, ?, ?, ?)`,
);
insertItem.run(SESSION, TURN, "k2", 2, JSON.stringify({ type: "userMessage", text: "third" }), 1, NOW);
insertItem.run(SESSION, TURN, "k0", 0, JSON.stringify({ type: "userMessage", text: "héllo" }), 1, NOW);
insertItem.run(SESSION, TURN, "k3", 3, JSON.stringify({ type: "assistantMessage", text: "vierte ß" }), 0, NOW);
insertItem.run(SESSION, TURN, "k1", 1, JSON.stringify({ type: "userMessage", text: "ß" }), 0, NOW);
insertItem.run(
  SESSION,
  "t-compact",
  "kc",
  0,
  compactedItemJson(JSON.stringify({ type: "userMessage", text: "hidden" })),
  1,
  NOW,
);

const expectedOrder = ["t-compact", "t-top", "t-new-b", "t-new-a", "t-mid", "t-old", "t-null-b", "t-null-a"];
const syncTurnsDefault = database.stagedProviderHistoryTurnPage(SESSION);
const syncTurnsLimit2 = database.stagedProviderHistoryTurnPage(SESSION, { limit: 2 });
const syncTurnsAfterNull = database.stagedProviderHistoryTurnPage(SESSION, {
  after: { startedAt: null, turnId: "t-old" },
});
const syncTurnsLimit0 = database.stagedProviderHistoryTurnPage(SESSION, { limit: 0 });
const syncTurnsLimitHuge = database.stagedProviderHistoryTurnPage(SESSION, { limit: 9999 });
const syncTurnsMissing = database.stagedProviderHistoryTurnPage("no-such-session");

const syncItemsDefault = database.stagedProviderHistoryItems({ sessionId: SESSION, turnId: TURN });
const syncItemsPage = database.stagedProviderHistoryItems({
  sessionId: SESSION,
  turnId: TURN,
  afterIndex: 1,
  limit: 2,
});
const syncItemsPending = database.stagedProviderHistoryItems({
  sessionId: SESSION,
  turnId: TURN,
  pendingOnly: true,
});
const syncItemsPendingAfter = database.stagedProviderHistoryItems({
  sessionId: SESSION,
  turnId: TURN,
  afterIndex: 2,
  pendingOnly: true,
});
const syncItemsLimit0 = database.stagedProviderHistoryItems({ sessionId: SESSION, turnId: TURN, limit: 0 });
const syncItemsHuge = database.stagedProviderHistoryItems({ sessionId: SESSION, turnId: TURN, limit: 9999 });
const syncItemsMissing = database.stagedProviderHistoryItems({ sessionId: "no-such-session", turnId: TURN });
const syncItemsMissingTurn = database.stagedProviderHistoryItems({ sessionId: SESSION, turnId: "no-such-turn" });

let compactedSyncMessage = "";
try {
  database.stagedProviderHistoryItems({ sessionId: SESSION, turnId: "t-compact" });
} catch (cause) {
  compactedSyncMessage = cause instanceof Error ? cause.message : String(cause);
}
assert.equal(compactedSyncMessage, "Native operation is unavailable.");

const syncPages: ProviderHistoryStagedTurnPage[] = [];
let syncCursor: ProviderHistoryTurnCursor | undefined;
for (;;) {
  const page = database.stagedProviderHistoryTurnPage(SESSION, {
    ...(syncCursor === undefined ? {} : { after: syncCursor }),
    limit: 2,
  });
  syncPages.push(page);
  if (!page.nextCursor) break;
  syncCursor = page.nextCursor;
}
assert.deepEqual(
  syncPages.flatMap((page) => page.turns.map((turn) => turn.turnId)),
  expectedOrder,
);
assert.deepEqual(
  syncTurnsDefault.turns.map((turn) => turn.turnId),
  expectedOrder,
);
assert.deepEqual(
  syncTurnsAfterNull.turns.map((turn) => turn.turnId),
  ["t-null-b", "t-null-a"],
);
assert.equal(syncTurnsLimit2.nextCursor?.turnId, "t-top");
assert.equal(syncTurnsLimit0.turns.length, 1);
assert.equal(syncTurnsLimit0.nextCursor?.turnId, "t-compact");
assert.equal(syncTurnsLimitHuge.nextCursor, null);
assert.deepEqual(
  syncItemsPage.map((item) => item.itemIndex),
  [2, 3],
);
assert.deepEqual(
  syncItemsPending.map((item) => item.itemIndex),
  [1, 3],
);
assert.deepEqual(
  syncItemsPendingAfter.map((item) => item.itemIndex),
  [3],
);

database.close();

const source: ProviderHistoryNativeSource = { databasePath: join(root, "openbot.db"), nativePath: BINARY };

assert.deepEqual(
  await Effect.runPromise(readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION)),
  syncTurnsDefault,
  "the native turn page differs from the sync turn page",
);
assert.deepEqual(
  await Effect.runPromise(readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION, { limit: 2 })),
  syncTurnsLimit2,
);
assert.deepEqual(
  await Effect.runPromise(
    readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION, { after: { startedAt: null, turnId: "t-old" } }),
  ),
  syncTurnsAfterNull,
);
assert.deepEqual(
  await Effect.runPromise(readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION, { limit: 0 })),
  syncTurnsLimit0,
);
assert.deepEqual(
  await Effect.runPromise(readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION, { limit: 9999 })),
  syncTurnsLimitHuge,
);
assert.deepEqual(
  await Effect.runPromise(readProviderHistoryStagedTurnPageInNativeProcess(source, "no-such-session")),
  syncTurnsMissing,
);

const nativePages: ProviderHistoryStagedTurnPage[] = [];
let nativeCursor: ProviderHistoryTurnCursor | undefined;
for (;;) {
  const page = await Effect.runPromise(
    readProviderHistoryStagedTurnPageInNativeProcess(source, SESSION, {
      ...(nativeCursor === undefined ? {} : { after: nativeCursor }),
      limit: 2,
    }),
  );
  nativePages.push(page);
  if (!page.nextCursor) break;
  nativeCursor = page.nextCursor;
}
assert.deepEqual(nativePages, syncPages, "the native cursor walk differs from the sync cursor walk");

const nativeItems = async (input: Parameters<typeof readProviderHistoryStagedItemsInNativeProcess>[1]) =>
  Effect.runPromise(readProviderHistoryStagedItemsInNativeProcess(source, input));
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: TURN }), syncItemsDefault);
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: TURN, afterIndex: 1, limit: 2 }), syncItemsPage);
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: TURN, pendingOnly: true }), syncItemsPending);
assert.deepEqual(
  await nativeItems({ sessionId: SESSION, turnId: TURN, afterIndex: 2, pendingOnly: true }),
  syncItemsPendingAfter,
);
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: TURN, limit: 0 }), syncItemsLimit0);
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: TURN, limit: 9999 }), syncItemsHuge);
assert.deepEqual(await nativeItems({ sessionId: "no-such-session", turnId: TURN }), syncItemsMissing);
assert.deepEqual(await nativeItems({ sessionId: SESSION, turnId: "no-such-turn" }), syncItemsMissingTurn);

const compactedNative = await Effect.runPromise(
  Effect.result(readProviderHistoryStagedItemsInNativeProcess(source, { sessionId: SESSION, turnId: "t-compact" })),
);
assert.equal(compactedNative._tag, "Failure", "a compacted item must fail in the native bridge");
if (compactedNative._tag === "Failure") assert.equal(compactedNative.failure.message, compactedSyncMessage);

const corruptPath = join(root, "corrupt.db");
writeFileSync(corruptPath, "not a database");
const corruptTurns = await Effect.runPromise(
  Effect.result(
    readProviderHistoryStagedTurnPageInNativeProcess({ databasePath: corruptPath, nativePath: BINARY }, SESSION),
  ),
);
assert.equal(corruptTurns._tag, "Failure", "a corrupt database must fail closed for turns");
const corruptItems = await Effect.runPromise(
  Effect.result(
    readProviderHistoryStagedItemsInNativeProcess(
      { databasePath: corruptPath, nativePath: BINARY },
      { sessionId: SESSION, turnId: TURN },
    ),
  ),
);
assert.equal(corruptItems._tag, "Failure", "a corrupt database must fail closed for items");
const missingDb = await Effect.runPromise(
  Effect.result(
    readProviderHistoryStagedTurnPageInNativeProcess(
      { databasePath: join(root, "missing.db"), nativePath: BINARY },
      SESSION,
    ),
  ),
);
assert.equal(missingDb._tag, "Failure", "a missing database must fail in the native process");
const missingBinary = await Effect.runPromise(
  Effect.result(
    readProviderHistoryStagedItemsInNativeProcess(
      { databasePath: source.databasePath, nativePath: join(root, "no-such-binary") },
      { sessionId: SESSION, turnId: TURN },
    ),
  ),
);
assert.equal(missingBinary._tag, "Failure", "a missing binary must fail closed");

const sleeperPath = join(root, "sleeper.sh");
writeFileSync(sleeperPath, "#!/bin/sh\nexec sleep 30\n");
chmodSync(sleeperPath, 0o755);
const startedAt = Date.now();
const killed = await Effect.runPromise(
  Effect.result(
    readProviderHistoryStagedTurnPageInNativeProcess(
      { databasePath: source.databasePath, nativePath: sleeperPath, deadlineMs: 150 },
      SESSION,
    ),
  ),
);
assert.equal(killed._tag, "Failure", "the deadline must kill the native process");
assert.ok(Date.now() - startedAt < 10_000, "the deadline kill took too long");
assert.deepEqual(
  await nativeItems({ sessionId: SESSION, turnId: TURN }),
  syncItemsDefault,
  "sync rows after the deadline kill differ",
);

const nativeDatabase = new OpenBotDatabase(root, undefined, undefined, undefined, undefined, undefined, BINARY);
await Effect.runPromise(Effect.result(nativeDatabase.initialize()).pipe(Effect.asVoid));
assert.deepEqual(
  await Effect.runPromise(nativeDatabase.stagedProviderHistoryTurnPageAsync(SESSION)),
  syncTurnsDefault,
  "the facade native turn page differs",
);
assert.deepEqual(
  await Effect.runPromise(nativeDatabase.stagedProviderHistoryItemsAsync({ sessionId: SESSION, turnId: TURN })),
  syncItemsDefault,
  "the facade native items differ",
);
nativeDatabase.close();

const fallbackDatabase = new OpenBotDatabase(
  root,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  join(root, "no-such-binary"),
);
await Effect.runPromise(Effect.result(fallbackDatabase.initialize()).pipe(Effect.asVoid));
assert.deepEqual(
  await Effect.runPromise(fallbackDatabase.stagedProviderHistoryTurnPageAsync(SESSION)),
  syncTurnsDefault,
  "the facade fallback turn page differs",
);
assert.deepEqual(
  await Effect.runPromise(fallbackDatabase.stagedProviderHistoryItemsAsync({ sessionId: SESSION, turnId: TURN })),
  syncItemsDefault,
  "the facade fallback items differ",
);
fallbackDatabase.close();

const report = {
  passed: true,
  turns: syncTurnsDefault.turns.length,
  items: syncItemsDefault.length,
  cursorPages: syncPages.length,
  turnOrder: syncPages.flatMap((page) => page.turns.map((turn) => turn.turnId)),
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
