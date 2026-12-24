import assert from "node:assert/strict";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { FIRST_RETENTION_PRUNE_CURSOR, type RetentionPruneCursor } from "../src/backend/database/retention-pruner";
import type { RetentionPruneBatch } from "../src/backend/database/retention-pruner-types";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const output = resolve(import.meta.dirname, "../.openbot-build/database-maintenance-e2e");
const binary = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-writer.exe" : "openbot-conversation-writer",
);
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const run = Effect.runPromise;

class NativeDatabase extends OpenBotDatabase {
  fallbacks = 0;
  override backfillMessageSearchBatch(): never {
    this.fallbacks++;
    throw new Error("Unexpected synchronous search fallback.");
  }
  override pruneRetentionBatch(): never {
    this.fallbacks++;
    throw new Error("Unexpected synchronous retention fallback.");
  }
}

const native = new NativeDatabase(join(root, "native"), undefined, undefined, undefined, undefined, binary);
const reference = new OpenBotDatabase(join(root, "reference"));
const now = Date.now();
const daysAgo = (days: number) => new Date(now - days * 86_400_000).toISOString();
const recent = daysAgo(29);
const old = daysAgo(31);

function seed(database: OpenBotDatabase) {
  const db = database.connection;
  withTransaction(db, () => {
    const thread = db.prepare(`INSERT INTO projection_threads
      (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, ?, 'Example', ?, ?, 1)`);
    for (const id of ["bulk", "reject", "search"]) thread.run(id, id, old, recent);
    db.exec("INSERT INTO projection_channels (channel_id, channel_json) VALUES ('bulk', '{}')");
    const message = db.prepare(`INSERT INTO projection_thread_messages
      (thread_id, message_id, author, status, created_at, ordinal, message_json, last_event_sequence)
      VALUES ('search', ?, 'assistant', 'completed', ?, ?, ?, 1)`);
    for (let n = 1; n <= 6; n++) {
      const id = `item-${n}`;
      message.run(
        id,
        recent,
        n,
        JSON.stringify({ id, text: `Búsqueda 🌎 ${n}`, author: "assistant", status: "completed", createdAt: recent }),
      );
    }
    db.exec(`DELETE FROM thread_message_search WHERE rowid IN
        (SELECT search_rowid FROM thread_message_search_map WHERE message_id <> 'item-2');
      DELETE FROM thread_message_search_map WHERE message_id <> 'item-2';
      CREATE TRIGGER reject_search BEFORE INSERT ON thread_message_search_state
        BEGIN SELECT RAISE(ABORT, 'reject search state'); END;`);
    const series = "WITH RECURSIVE numbers(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM numbers WHERE n < ?)";
    const activities = db.prepare(`${series} INSERT INTO projection_thread_activities
      (activity_id, thread_id, activity_type, payload_json, created_at, last_event_sequence)
      SELECT ? || '-' || n, ?, 'example', '{}', CASE WHEN n = 1 THEN ? ELSE ? END, n FROM numbers`);
    activities.run(2502, "bulk", "bulk", recent, old);
    activities.run(501, "reject", "reject", old, old);
    const changes = db.prepare(`${series} INSERT INTO sync_message_changes (scope, owner_id, message_id, deleted)
      SELECT ?, ?, 'change-' || n, CASE WHEN n = 1 THEN ? ELSE 1 END FROM numbers ORDER BY n`);
    changes.run(3004, "thread", "bulk", 0);
    changes.run(1003, "thread", "reject", 1);
    changes.run(1003, "channel", "bulk", 1);
    db.exec(`CREATE TRIGGER reject_tombstone BEFORE DELETE ON sync_message_changes
      WHEN OLD.owner_id = 'reject' BEGIN SELECT RAISE(ABORT, 'reject tombstone'); END;`);
  });
}

function searchState(database: OpenBotDatabase) {
  const db = database.connection;
  return {
    state: db.prepare("SELECT backfilled, after_rowid FROM thread_message_search_state WHERE id = 1").get(),
    map: db.prepare("SELECT * FROM thread_message_search_map ORDER BY search_rowid").all(),
    hits: db
      .prepare(`SELECT message_id FROM thread_message_search
      JOIN thread_message_search_map ON search_rowid = thread_message_search.rowid
      WHERE thread_message_search MATCH 'Búsqueda' ORDER BY message_id`)
      .all()
      .map((row) => row.message_id),
    indexedRows: db.prepare("SELECT rowid FROM thread_message_search ORDER BY rowid").all(),
  };
}

async function checkSearch() {
  assert.equal(native.isMessageSearchReady(), false);
  assert.equal(reference.isMessageSearchReady(), false);
  const before = searchState(reference);
  assert.deepEqual(before.hits, ["item-2"]);
  assert.throws(() => reference.backfillMessageSearchBatch(2), /reject search state/);
  assert.equal((await run(Effect.result(native.runMessageSearchBatch(2))))._tag, "Failure");
  for (const database of [native, reference]) {
    assert.deepEqual(searchState(database), before);
    database.connection.exec("DROP TRIGGER reject_search");
  }
  const batches = [];
  for (const size of [2, 0, 2, 2, 2]) {
    const indexed = reference.backfillMessageSearchBatch(size);
    const ready = indexed < Math.max(1, size) && reference.isMessageSearchReady();
    const batch = await run(native.runMessageSearchBatch(size));
    assert.deepEqual(batch, { indexed, ready });
    const expected = searchState(reference);
    assert.deepEqual(searchState(native), expected);
    if (ready || expected.hits.length < 6) {
      assert.equal(native.isMessageSearchReady(), ready);
      assert.deepEqual(searchState(native), expected);
    }
    batches.push({ indexed, ready, after: expected.state?.after_rowid });
  }
  assert.deepEqual(batches, [
    { indexed: 2, ready: false, after: 3 },
    { indexed: 1, ready: false, after: 4 },
    { indexed: 2, ready: false, after: 6 },
    { indexed: 0, ready: true, after: 6 },
    { indexed: 0, ready: true, after: 6 },
  ]);
  const hits = searchState(native).hits;
  assert.deepEqual(hits, ["item-1", "item-2", "item-3", "item-4", "item-5", "item-6"]);
  return { batches, hits, rollback: true };
}

type Prune = (cursor: RetentionPruneCursor) => Promise<RetentionPruneBatch>;

async function drain(prune: Prune) {
  let cursor: RetentionPruneCursor | null = FIRST_RETENTION_PRUNE_CURSOR;
  let activities = 0;
  let thread = 0;
  let channel = 0;
  let pages = 0;
  while (cursor) {
    pages++;
    assert.ok(pages <= 10, "Retention cursor did not finish.");
    const batch: RetentionPruneBatch = await prune(cursor);
    activities += batch.threadActivitiesRemoved;
    if (cursor.scope === "channel") {
      assert.equal(batch.threadActivitiesRemoved, 0);
      channel += batch.syncTombstonesRemoved;
    } else {
      thread += batch.syncTombstonesRemoved;
    }
    cursor = batch.next;
  }
  return { activities, thread, channel };
}

function compareRetention() {
  for (const sql of [
    "SELECT activity_id, created_at, last_event_sequence FROM projection_thread_activities ORDER BY activity_id",
    "SELECT sequence, scope, owner_id, message_id, deleted FROM sync_message_changes ORDER BY sequence",
  ]) {
    assert.deepEqual(native.connection.prepare(sql).all(), reference.connection.prepare(sql).all());
  }
}

async function checkRetention() {
  const nativePrune: Prune = (cursor) => run(native.runRetentionBatch(cursor));
  const syncPrune: Prune = (cursor) => Promise.resolve(reference.pruneRetentionBatch(cursor));
  const first = await nativePrune(FIRST_RETENTION_PRUNE_CURSOR);
  assert.deepEqual(first, await syncPrune(FIRST_RETENTION_PRUNE_CURSOR));
  assert.deepEqual(first, {
    threadActivitiesRemoved: 2000,
    syncTombstonesRemoved: 2000,
    next: FIRST_RETENTION_PRUNE_CURSOR,
  });
  compareRetention();
  await assert.rejects(() => drain(syncPrune), /reject tombstone/);
  await assert.rejects(() => drain(nativePrune));
  compareRetention();
  const db = native.connection;
  const activities = db.prepare(
    "SELECT last_event_sequence AS n FROM projection_thread_activities WHERE thread_id = ? ORDER BY n",
  );
  const changes = db.prepare(
    "SELECT message_id, deleted FROM sync_message_changes WHERE scope = ? AND owner_id = ? ORDER BY sequence",
  );
  const kept = activities.all("bulk").map((row) => row.n);
  assert.deepEqual(kept, [1, ...Array.from({ length: 500 }, (_, i) => i + 2003)]);
  const sync = changes.all("thread", "bulk");
  assert.equal(sync.length, 1003);
  assert.equal(sync[0]?.message_id, "change-1");
  assert.equal(sync[0]?.deleted, 0);
  assert.equal(sync[1]?.message_id, "change-2003");
  assert.equal(activities.all("reject").length, 501);
  assert.equal(changes.all("thread", "reject").length, 1003);
  assert.equal(changes.all("channel", "bulk").length, 1003);
  for (const database of [native, reference]) database.connection.exec("DROP TRIGGER reject_tombstone");
  const retry = await drain(nativePrune);
  assert.deepEqual(retry, await drain(syncPrune));
  assert.deepEqual(retry, { activities: 1, thread: 1, channel: 1 });
  assert.equal(activities.all("reject").length, 500);
  assert.equal(changes.all("thread", "reject").length, 1002);
  assert.equal(changes.all("channel", "bulk").length, 1002);
  assert.deepEqual(await drain(nativePrune), { activities: 0, thread: 0, channel: 0 });
  compareRetention();
  return { first, retainedActivities: kept.length, retainedChanges: sync.length, ownerRollback: true, retry };
}

try {
  for (const database of [native, reference]) {
    await run(database.initialize());
    seed(database);
  }
  const search = await checkSearch();
  const retention = await checkRetention();
  assert.equal(native.fallbacks, 0);
  assert.deepEqual(native.connection.prepare("PRAGMA foreign_key_check").all(), []);
  assert.equal(native.connection.prepare("PRAGMA integrity_check").get()?.integrity_check, "ok");
  const report = { search, retention, fallbacks: native.fallbacks, integrity: "ok" };
  await writeFile(join(output, "report.json"), JSON.stringify(report, null, 2));
} finally {
  native.close();
  reference.close();
}
