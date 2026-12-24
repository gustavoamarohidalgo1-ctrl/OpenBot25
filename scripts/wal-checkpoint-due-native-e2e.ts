import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { observeCommits, withTransaction, withTransactionAsync } from "../src/backend/database/sqlite-transaction";
import { MAIN_THREAD_CHECKPOINT_PAGES, WalCheckpointer } from "../src/backend/database/wal-checkpointer";
import { nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("database/wal-checkpoint-due");
const checkpointDueNative = (request: object) => callNative.select("boolean", { op: "checkpointDue", ...request });

const outDir = join(import.meta.dir, "..", ".openbot-build", "wal-checkpoint-due-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly stopped: boolean;
  readonly requested: boolean;
  readonly commits: number;
  readonly perCheckpoint: number;
  readonly now: number;
  readonly lastRequestAt: number | null;
}

const cases: Case[] = [
  {
    name: "below-threshold",
    stopped: false,
    requested: false,
    commits: 63,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: 0,
  },
  {
    name: "at-threshold-gap-met",
    stopped: false,
    requested: false,
    commits: 64,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: 99000,
  },
  {
    name: "at-threshold-gap-short",
    stopped: false,
    requested: false,
    commits: 64,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: 99500,
  },
  {
    name: "never-requested",
    stopped: false,
    requested: false,
    commits: 64,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: null,
  },
  {
    name: "stopped",
    stopped: true,
    requested: false,
    commits: 1000,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: null,
  },
  {
    name: "already-requested",
    stopped: false,
    requested: true,
    commits: 1000,
    perCheckpoint: 64,
    now: 100000,
    lastRequestAt: null,
  },
  {
    name: "small-per-gap-met",
    stopped: false,
    requested: false,
    commits: 1,
    perCheckpoint: 1,
    now: 116,
    lastRequestAt: 100,
  },
  {
    name: "small-per-gap-short",
    stopped: false,
    requested: false,
    commits: 1,
    perCheckpoint: 1,
    now: 115,
    lastRequestAt: 100,
  },
];

function mirror(entry: Case): boolean {
  if (entry.stopped || entry.requested || entry.commits < entry.perCheckpoint) return false;
  const gap = (1000 * entry.perCheckpoint) / 64;
  return entry.lastRequestAt === null || entry.now - entry.lastRequestAt >= gap;
}

async function checkCommitsWithoutNativeScheduler() {
  const path = join(mkdtempSync(join(outDir, "synthetic-")), "checkpoint.db");
  const connection = new DatabaseSync(path);
  const checkpointer = new WalCheckpointer({ path, connection });
  const previous = process.env.OPENBOT_WAL_CHECKPOINT_DUE_DISABLED;
  try {
    connection.exec("PRAGMA journal_mode = WAL");
    connection.exec(`PRAGMA wal_autocheckpoint = ${MAIN_THREAD_CHECKPOINT_PAGES}`);
    connection.exec("CREATE TABLE messages (id INTEGER PRIMARY KEY)");
    observeCommits(connection, () => checkpointer.noteCommit());
    process.env.OPENBOT_WAL_CHECKPOINT_DUE_DISABLED = "1";
    const insert = connection.prepare("INSERT INTO messages VALUES (?)");
    assert.equal(
      withTransaction(connection, () => insert.run(1).changes),
      1,
    );
    assert.throws(
      () =>
        withTransaction(connection, () => {
          insert.run(2);
          insert.run(1);
        }),
      /UNIQUE constraint failed/,
    );
    assert.equal(await withTransactionAsync(connection, async () => insert.run(3).changes), 1);
    assert.equal(
      connection.prepare("PRAGMA wal_autocheckpoint").get()?.wal_autocheckpoint,
      MAIN_THREAD_CHECKPOINT_PAGES,
    );
  } finally {
    if (previous === undefined) delete process.env.OPENBOT_WAL_CHECKPOINT_DUE_DISABLED;
    else process.env.OPENBOT_WAL_CHECKPOINT_DUE_DISABLED = previous;
    checkpointer.close();
    connection.close();
  }
  const reopened = new DatabaseSync(path, { readOnly: true });
  try {
    const ids = reopened
      .prepare("SELECT id FROM messages ORDER BY id")
      .all()
      .map((row) => row.id);
    assert.deepEqual(ids, [1, 3]);
    return ids;
  } finally {
    reopened.close();
  }
}

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = mirror(entry);
  const native = checkpointDueNative(entry);
  results.push({ name: entry.name, pass: native === expected, nativeUsed: native !== undefined });
}
const failed = results.filter((entry) => !entry.pass);
const report = {
  committedIdsAfterRestart: await checkCommitsWithoutNativeScheduler(),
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
  throw new Error(`${report.failed} wal checkpoint due case(s) differ. See ${join(outDir, "report.json")}`);
}
