import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import {
  readStoragePlacementPageInNativeProcess,
  readStorageThreadsInNativeProcess,
  type StorageUsageNativeSource,
} from "../src/backend/database/storage-usage-native";
import {
  STORAGE_PLACEMENT_PAGE,
  type StoragePlacement,
  storagePlacementPage,
  storageThreadSize,
  storageThreads,
} from "../src/backend/database/storage-usage-queries";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/storage-usage-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-storage-usage.exe" : "openbot-storage-usage",
);
const NOW = "2026-09-01T12:00:00.000Z";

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
      "openbot-storage-usage",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The storage usage binary did not build.");
}

const root = await mkdtemp(join(tmpdir(), "openbot-storage-usage-José ñ 😀-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;

const insertThread = db.prepare(
  `INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
   VALUES (?, ?, ?, ?, ?, 1)`,
);
insertThread.run("t1", "agent-1", "Chat one", NOW, NOW);
insertThread.run("t2", "agent-1", "Chat two", NOW, NOW);
insertThread.run("t3", "agent-2", "Chat three", NOW, NOW);
insertThread.run("t-channel", "agent-1", "Channel chat", NOW, NOW);
db.prepare(`INSERT INTO projection_channels (channel_id, channel_json) VALUES ('channel-1', '{}')`).run();
db.prepare(
  `INSERT INTO projection_channel_contexts (channel_id, agent_id, thread_id) VALUES ('channel-1', 'agent-1', 't-channel')`,
).run();

const insertMessage = db.prepare(
  `INSERT INTO projection_thread_messages
     (thread_id, message_id, author, status, created_at, ordinal, message_json, last_event_sequence)
   VALUES (?, ?, 'user', 'complete', ?, ?, ?, 1)`,
);
insertMessage.run("t1", "m1", NOW, 0, JSON.stringify({ text: "héllo" }));
insertMessage.run("t1", "m2", NOW, 1, JSON.stringify({ text: "ß" }));
insertMessage.run("t3", "m1", NOW, 0, JSON.stringify({ text: "three" }));

const insertAttachment = db.prepare(
  `INSERT INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
   VALUES (?, ?, ?, 'file.txt', '/tmp/file.txt', '{}', ?, 1)`,
);
insertAttachment.run("bad-1", "thread-message", "nocolon", NOW);
insertAttachment.run("t1:m1:", "thread-message", "t1:m1", NOW);
insertAttachment.run("t1:m1:att-1", "thread-message", "t1:m1", NOW);
insertAttachment.run("t1:m1:att-other", "other", "t1:m1", NOW);
insertAttachment.run("x-1", "thread-message", "t1:m1", NOW);
for (let index = 0; index <= 500; index += 1) {
  insertAttachment.run(`t1:m1:gen-${String(index).padStart(4, "0")}`, "thread-message", "t1:m1", NOW);
}

const expectedThreads = storageThreads(db);
const expectedAgentThreads = storageThreads(db, "agent-1");
const expectedSizes = new Map(
  expectedThreads.map((thread) => [thread.threadId, storageThreadSize(db, thread.threadId)]),
);
const expectedMissingSize = storageThreadSize(db, "t-missing");

interface PlacementPage {
  placements: StoragePlacement[];
  nextId: string | null;
}

const expectedPages: PlacementPage[] = [];
let afterId = "";
for (;;) {
  const page = storagePlacementPage(db, afterId, STORAGE_PLACEMENT_PAGE);
  expectedPages.push(page);
  if (page.nextId === null) break;
  afterId = page.nextId;
}

database.close();

const source: StorageUsageNativeSource = { databasePath: join(root, "openbot.db"), nativePath: BINARY };
const nativeAll = await Effect.runPromise(readStorageThreadsInNativeProcess(source));
assert.deepEqual(nativeAll.threads, expectedThreads, "the native threads differ from the main-thread threads");
assert.deepEqual(nativeAll.sizes, expectedSizes, "the native sizes differ from the main-thread sizes");
const nativeAgent = await Effect.runPromise(readStorageThreadsInNativeProcess(source, "agent-1"));
assert.deepEqual(nativeAgent.threads, expectedAgentThreads, "the native agent threads differ");
assert.deepEqual(expectedMissingSize, { messageCount: 0, bytes: 0 }, "the missing thread size is not zero");

const nativePages: PlacementPage[] = [];
let nativeAfterId = "";
for (;;) {
  const page = await Effect.runPromise(readStoragePlacementPageInNativeProcess(source, nativeAfterId));
  nativePages.push(page);
  if (page.nextId === null) break;
  nativeAfterId = page.nextId;
}
assert.deepEqual(nativePages, expectedPages, "the native placement pages differ from the main-thread pages");

const missing = await Effect.runPromise(
  Effect.result(readStorageThreadsInNativeProcess({ databasePath: join(root, "missing.db"), nativePath: BINARY })),
);
assert.equal(missing._tag, "Failure", "a missing database must fail in the native process");

const corruptPath = join(root, "corrupt.db");
writeFileSync(corruptPath, "not a database");
const corrupt = await Effect.runPromise(
  Effect.result(readStorageThreadsInNativeProcess({ databasePath: corruptPath, nativePath: BINARY })),
);
assert.equal(corrupt._tag, "Failure", "a corrupt database must fail in the native process");

const missingBinary = await Effect.runPromise(
  Effect.result(readStorageThreadsInNativeProcess({ ...source, nativePath: join(root, "no-such-binary") })),
);
assert.equal(missingBinary._tag, "Failure", "a missing binary must fail closed");

const report = {
  passed: true,
  threads: expectedThreads.length,
  agentThreads: expectedAgentThreads.length,
  placementPages: expectedPages.length,
  placements: expectedPages.reduce((total, page) => total + page.placements.length, 0),
  totalBytes: [...expectedSizes.values()].reduce((total, size) => total + size.bytes, 0),
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
