import assert from "node:assert/strict";
import { link, lstat, mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { STORAGE_LIMITS, type StorageCategory } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import type { MailboxStoredFile } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { StorageUsageScanner, StorageUsageService } from "../src/backend/storage-usage";
import type { StorageUsageSources } from "../src/backend/storage-usage-types";

const output = resolve(import.meta.dirname, "../.openbot-build/storage-usage-accounting-e2e");
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const database = new OpenBotDatabase(root);
const workspace = join(root, "workspace");
const logs = join(root, "logs");
const same = join(root, "café.bin");
const generated = join(root, "generated.bin");
const small = join(root, "small.bin");
const missing = join(root, "missing.bin");
const outside = join(root, "elsewhere.bin");
const indirect = join(workspace, "indirect");
const time = "2026-02-01T00:00:00.000Z";
const earlier = "2026-01-01T00:00:00.000Z";
const title = "🌲".repeat(130);
const longId = "🌍".repeat(65);
const workflow = { id: "w", name: "Synthetic", folder: null };
const run = Effect.runPromise;

function file(
  id: string,
  path: string,
  agentId: string | null = null,
  source: MailboxStoredFile["source"] = "attachment",
): MailboxStoredFile {
  return {
    attachment: { id, name: id, size: 99, kind: "file", mimeType: "text/plain", previewKind: "none", previewUrl: null },
    source,
    path,
    agentId,
    messageId: null,
    createdAt: null,
  };
}

const files = [
  file("shared", same),
  file("alias", same),
  file("other-source", same, null, "generated"),
  file("output", generated, "alpha", "generated"),
  file("private", small, "beta"),
  file("lost", missing),
  file("indirect", indirect, "alpha"),
  file("shared", outside),
];
const agents = ["alpha", "beta", longId].map((id) => ({ id, workspacePath: workspace }));
const library = new Set<string>();
const sources: StorageUsageSources = {
  roots: {
    database: database.path,
    data: root,
    downloads: join(root, "downloads"),
    logs: [logs],
    caches: [],
    runtimes: null,
  },
  database: () => database.connection,
  mailbox: { listStoredFiles: () => files, deleteStoredFile: () => Effect.die(new Error("Unexpected file deletion.")) },
  agents: () => agents,
  libraryFiles: () => library,
  workflowFiles: () => new Map([["output", { workflow, createdAt: earlier }]]),
  channelFiles: (id) =>
    id === "channel"
      ? [
          { attachmentId: "alias", messageId: "old" },
          { attachmentId: "output", messageId: "new" },
          { attachmentId: "alias", messageId: "last" },
        ]
      : null,
};
const service = new StorageUsageService(new StorageUsageScanner(sources), sources);
const category = (category: StorageCategory, bytes: number, removable = false) => ({ category, bytes, removable });
const ids = (rows: readonly { id: string }[]) => rows.map((row) => row.id);

async function prepareFiles() {
  await mkdir(workspace);
  await mkdir(logs);
  await writeFile(same, Buffer.alloc(11));
  await writeFile(generated, Buffer.alloc(7));
  await writeFile(small, Buffer.alloc(4));
  await writeFile(outside, Buffer.alloc(8192));
  const local = join(workspace, "local");
  await writeFile(local, Buffer.alloc(16000));
  await link(local, join(workspace, "hard-link"));
  if (process.platform === "win32") await mkdir(indirect);
  else await symlink(outside, indirect);
  await writeFile(join(logs, "host.log"), "abc");
  await writeFile(join(logs, "host.log.7"), "12345");
  await writeFile(join(logs, "skip.log.tmp"), "ignore");
  return Number((await lstat(local, { bigint: true })).blocks * 512n);
}

function seed() {
  const db = database.connection;
  const thread = db.prepare(`INSERT INTO projection_threads
    (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
    VALUES (?, ?, ?, ?, ?, 1)`);
  const message = db.prepare(`INSERT INTO projection_thread_messages
    (thread_id, message_id, author, status, created_at, ordinal, message_json, last_event_sequence)
    VALUES (?, 'm1', 'user', 'complete', ?, 0, ?, 1)`);
  const attachment = db.prepare(`INSERT INTO projection_attachments
    (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
    VALUES (?, 'thread-message', ?, 'file', ?, '{}', ?, 1)`);
  const row = (id: string, agent: string, name: string, text: string) => {
    const json = JSON.stringify({ text });
    thread.run(id, agent, name, time, time);
    message.run(id, time, json);
    return Buffer.byteLength(json);
  };
  const place = (owner: string, id: string, createdAt = time) =>
    attachment.run(`${owner}:${id}`, owner, same, createdAt);
  return withTransaction(db, () => {
    const one = row("one", "alpha", title, "é".repeat(42));
    const two = row("two", "alpha", "Second", "A long note");
    const three = row("three", "beta", "Third", "🌐");
    thread.run(longId, longId, "Invalid identifier", time, time);
    place("one:m1", "shared");
    place("one:m2", "shared");
    place("two:m1", "shared");
    place("three:m1", "shared", earlier);
    place("one:m1", "alias");
    place("one:m1", "other-source");
    place("two:m1", "lost");
    return { one, two, three };
  });
}

async function databaseBytes() {
  let bytes = 0;
  for (const suffix of ["", "-wal", "-shm"]) {
    const size = await lstat(database.path + suffix).catch(() => null);
    if (size) bytes += size.size;
  }
  return bytes;
}

async function checkLimits() {
  const db = database.connection;
  const add = db.prepare(`INSERT INTO projection_threads
    (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
    VALUES (?, 'other', 'Extra', ?, ?, 1)`);
  withTransaction(db, () => {
    for (let n = 0; n < STORAGE_LIMITS.conversations; n++) add.run(`z${String(n).padStart(4, "0")}`, time, time);
  });
  for (let n = 0; n < STORAGE_LIMITS.agents; n++) agents.push({ id: `extra-${n}`, workspacePath: workspace });
  for (let n = 0; n < STORAGE_LIMITS.files; n++) files.push(file(`file-${n}`, missing));
  const limited = await run(service.usage({ scope: "host", force: true }));
  assert.equal(limited.truncated, true);
  assert.equal(limited.files.length, STORAGE_LIMITS.files);
  assert.equal(limited.conversations.length, STORAGE_LIMITS.conversations);
  assert.equal(limited.agents.length, STORAGE_LIMITS.agents);
  assert.equal(limited.agents.at(-1)?.agentId, `extra-${STORAGE_LIMITS.agents - 3}`);
  assert.equal(limited.conversations.at(-1)?.id, `z${String(STORAGE_LIMITS.conversations - 4).padStart(4, "0")}`);
  const full = await run(service.hostFiles());
  assert.equal(full.files.length, STORAGE_LIMITS.files + 7);
  const last = `file-${STORAGE_LIMITS.files - 1}`;
  assert.equal(full.files.at(-1)?.id, last);
  assert.ok(!ids(limited.files).includes(last));
  library.add(last);
  const priority = await run(service.usage({ scope: "host" }));
  assert.deepEqual(ids(priority.files), [...ids(limited.files.slice(0, -1)), last]);
  const filtered = await run(service.usage({ scope: "host" }, (row) => row.id !== last && row.id !== "shared"));
  assert.deepEqual(ids(filtered.files), ids(full.files.slice(1, STORAGE_LIMITS.files + 1)));
  return {
    files: limited.files.length,
    conversations: limited.conversations.length,
    agents: limited.agents.length,
    hostFiles: full.files.length,
  };
}

try {
  await run(database.initialize());
  const workspaceBytes = await prepareFiles();
  const { one, two, three } = seed();
  database.close();
  await run(database.initialize());
  database.connection.exec("PRAGMA wal_checkpoint(FULL)");
  const chatBytes = await databaseBytes();
  const host = await run(service.usage({ scope: "host" }));
  assert.equal(host.truncated, false);
  assert.deepEqual(host.breakdown, [
    category("workspaces", workspaceBytes),
    category("attachments", 15),
    category("generated", 18),
    category("chats", chatBytes),
    category("downloads", 0),
    category("caches", 0, true),
    category("runtimes", 0),
    category("logs", 8, true),
  ]);
  assert.deepEqual(host.agents, [
    { agentId: "alpha", bytes: workspaceBytes + 18 + one + two, fileCount: 6, conversationCount: 2 },
    { agentId: "beta", bytes: workspaceBytes + 15 + three, fileCount: 2, conversationCount: 1 },
  ]);
  assert.deepEqual(host.conversations, [
    {
      id: "one",
      title: title.slice(0, STORAGE_LIMITS.title - 1),
      agentId: "alpha",
      bytes: one + 11,
      fileCount: 3,
      messageCount: 1,
    },
    { id: "two", title: "Second", agentId: "alpha", bytes: two + 11, fileCount: 2, messageCount: 1 },
    { id: "three", title: "Third", agentId: "beta", bytes: three + 11, fileCount: 1, messageCount: 1 },
  ]);
  assert.deepEqual(ids(host.files), ["shared", "alias", "other-source", "output", "private", "lost", "indirect"]);
  assert.deepEqual(host.files[0]?.conversation, { id: "three", title: "Third" });
  assert.equal(host.files[0]?.agentId, "beta");
  assert.equal(host.files[0]?.size, 99);
  assert.equal(host.files[0]?.createdAt, earlier);
  assert.deepEqual(host.files[3]?.workflow, workflow);
  assert.equal(host.files[3]?.createdAt, earlier);
  assert.deepEqual(
    host.files.slice(-2).map((row) => row.status),
    ["missing", "missing"],
  );
  const agent = await run(service.usage({ scope: "agent", agentId: "alpha" }));
  assert.deepEqual(agent.agents, host.agents.slice(0, 1));
  assert.deepEqual(agent.breakdown, [
    category("workspaces", workspaceBytes),
    category("attachments", 11),
    category("generated", 18),
    category("chats", one + two),
  ]);
  assert.equal(agent.files[0]?.conversation?.id, "one");
  const conversation = await run(service.usage({ scope: "conversation", conversationId: "one", agentId: "alpha" }));
  assert.deepEqual(conversation.conversations, host.conversations.slice(0, 1));
  assert.deepEqual(conversation.breakdown, [
    category("attachments", 11),
    category("generated", 11),
    category("chats", one),
  ]);
  const channel = await run(service.usage({ scope: "channel", channelId: "channel" }));
  assert.deepEqual(channel.breakdown, [category("attachments", 11), category("generated", 7), category("chats", 0)]);
  assert.deepEqual(
    channel.files.map((row) => [row.id, row.messageId]),
    [
      ["alias", "last"],
      ["output", "new"],
    ],
  );
  assert.deepEqual(channel.conversations, []);
  assert.equal((await run(Effect.result(service.usage({ scope: "channel", channelId: "absent" }))))._tag, "Failure");
  assert.equal((await run(Effect.result(service.usage({ scope: "agent", agentId: "absent" }))))._tag, "Failure");
  const limits = await checkLimits();
  const report = {
    ok: true,
    scopes: [host.scope, agent.scope, conversation.scope, channel.scope],
    host: host.agents,
    limits,
    hardLink: true,
    symlink: process.platform !== "win32",
    libraryPriority: true,
    visibility: true,
  };
  await writeFile(join(output, "report.json"), JSON.stringify(report, null, 2));
  process.stdout.write(`${JSON.stringify(report)}\n`);
} finally {
  await run(service.dispose());
  database.close();
  await rm(root, { recursive: true, force: true });
}
