import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { readConversationFileSearchInNativeProcess } from "../src/backend/database/conversation-file-search-native";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-file-search-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-file-search.exe" : "openbot-file-search",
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
      "openbot-file-search",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The file search binary did not build.");
}

const root = await mkdtemp(join(tmpdir(), "openbot-file-search-José ñ 😀-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
const db = database.connection;

const insertThread = db.prepare(
  `INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence)
   VALUES (?, ?, ?, ?, ?, 1)`,
);
insertThread.run("t1", "agent-1", "Chat one", D(0), D(0));
insertThread.run("t2", "agent-2", "Chat two", D(0), D(0));
insertThread.run("t-side", "agent-1", "Side", D(0), D(0));
insertThread.run("t-channel", "agent-1", "Channel", D(0), D(0));
db.prepare(
  `INSERT INTO projection_agent_threads (thread_id, agent_id, origin, title, title_source, created_at, updated_at, last_event_sequence)
   VALUES ('t-side', 'agent-1', 'user', 'Side', 'user', ?, ?, 1)`,
).run(D(0), D(0));
db.prepare(`INSERT INTO projection_channels (channel_id, channel_json) VALUES ('ch1', '{}')`).run();
db.prepare(
  `INSERT INTO projection_channel_contexts (channel_id, agent_id, thread_id) VALUES ('ch1', 'agent-1', 't-channel')`,
).run();

const insertMessage = db.prepare(
  `INSERT INTO projection_thread_messages
     (thread_id, message_id, author, status, created_at, ordinal, message_json, last_event_sequence)
   VALUES (?, ?, 'user', 'completed', ?, 0, '{"text":"x"}', 1)`,
);
for (const [threadId, messageId] of [
  ["t1", "m1"],
  ["t1", "m2"],
  ["t1", "m3"],
  ["t1", "m4"],
  ["t1", "m5"],
  ["t2", "m1"],
  ["t-side", "m1"],
  ["t-channel", "m1"],
] as const) {
  insertMessage.run(threadId, messageId, D(0));
}

function summary(id: string, name: string): string {
  return JSON.stringify({
    id,
    name,
    size: 10,
    kind: "file",
    mimeType: "text/plain",
    previewKind: "none",
    previewUrl: null,
  });
}

const insertAttachment = db.prepare(
  `INSERT INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
   VALUES (?, ?, ?, ?, '/tmp/file', ?, ?, 1)`,
);
const attachments: [string, string, string, string, number, string][] = [
  ["att-1", "thread-message", "t1:m1", "Résumé.Final.PDF", 1, summary("att-1", "Résumé.Final.PDF")],
  ["att-2", "thread-message", "t1:m2", "ΣΊΣΥΦΟΣ notes.txt", 2, summary("att-2", "ΣΊΣΥΦΟΣ notes.txt")],
  ["att-3", "thread-message", "t1:m3", "İSTANBUL guide.txt", 3, summary("att-3", "İSTANBUL guide.txt")],
  ["att-4", "thread-message", "t1:m4", "Straße und Café.docx", 4, summary("att-4", "Straße und Café.docx")],
  ["att-5", "thread-message", "t2:m1", "Résumé final copy.pdf", 5, summary("att-5", "Résumé final copy.pdf")],
  ["att-6", "thread-message", "t-side:m1", "Side résumé draft.txt", 6, summary("att-6", "Side résumé draft.txt")],
  ["att-7", "thread-message", "t1:m5", "  Spaced   Résumé  v2.txt ", 7, summary("att-7", "  Spaced   Résumé  v2.txt ")],
  ["att-8", "thread-message", "t1:m1", "Résumé invalid.txt", 8, "{}"],
  ["att-9", "other", "t1:m1", "Résumé other.txt", 9, summary("att-9", "Résumé other.txt")],
  ["att-10", "thread-message", "t-channel:m1", "Résumé channel.txt", 10, summary("att-10", "Résumé channel.txt")],
];
for (const [id, kind, ownerId, name, second, metadata] of attachments) {
  insertAttachment.run(id, kind, ownerId, name, metadata, D(second));
}

interface SearchCase {
  name: string;
  query: string;
  cursor?: string;
  limit: number;
  excluded?: string[];
}

const cases: SearchCase[] = [
  { name: "resume", query: "résumé", limit: 50 },
  { name: "greek-final-sigma", query: "ΣΊΣΥΦΟΣ", limit: 50 },
  { name: "dotted-capital-i", query: "İSTANBUL", limit: 50 },
  { name: "sharp-s", query: "straße", limit: 50 },
  { name: "accented-upper", query: "CAFÉ", limit: 50 },
  { name: "spanish-capital-i", query: "INFORME ıİ “ñ” 😀", limit: 50 },
  { name: "spaced", query: "spaced résumé", limit: 50 },
  { name: "excluded-agent", query: "résumé", limit: 50, excluded: ["agent-2"] },
  { name: "no-match", query: "zzz-no-file", limit: 50 },
  { name: "invalid-cursor", query: "résumé", cursor: "!!!", limit: 50 },
  { name: "invalid-limit", query: "résumé", limit: 0 },
];

type Outcome = { ok: true; ids: string[]; nextCursor: string | null } | { ok: false; name: string; message: string };

function idsOf(page: { results: { attachment: { id: string } }[] }): string[] {
  return page.results.map((row) => row.attachment.id);
}

function toOutcome(error: unknown): Outcome {
  const err = error instanceof Error ? error : new Error(String(error));
  return { ok: false, name: err.constructor.name, message: err.message };
}

function syncOutcome(entry: SearchCase): Outcome {
  try {
    const page = database.searchConversationFiles(
      entry.query,
      entry.cursor,
      entry.limit,
      new Set(entry.excluded ?? []),
    );
    return { ok: true, ids: idsOf(page), nextCursor: page.nextCursor };
  } catch (error) {
    return toOutcome(error);
  }
}

const expected = new Map(cases.map((entry) => [entry.name, syncOutcome(entry)]));

function syncPages(): { ids: string[]; nextCursor: string | null }[] {
  const pages: { ids: string[]; nextCursor: string | null }[] = [];
  let cursor: string | undefined;
  for (let index = 0; index < 10; index += 1) {
    const page = database.searchConversationFiles("", cursor, 2, new Set());
    pages.push({ ids: idsOf(page), nextCursor: page.nextCursor });
    if (page.nextCursor === null) break;
    cursor = page.nextCursor;
  }
  return pages;
}

const expectedPages = syncPages();
database.close();

const source = { databasePath: join(root, "openbot.db"), nativePath: BINARY };
async function nativeOutcome(entry: SearchCase): Promise<Outcome> {
  const result = await Effect.runPromise(
    Effect.result(
      readConversationFileSearchInNativeProcess(
        source,
        entry.query,
        entry.cursor,
        entry.limit,
        new Set(entry.excluded ?? []),
      ),
    ),
  );
  return result._tag === "Success"
    ? { ok: true, ids: idsOf(result.success), nextCursor: result.success.nextCursor }
    : toOutcome(result.failure);
}

for (const entry of cases) {
  assert.deepEqual(
    await nativeOutcome(entry),
    expected.get(entry.name),
    `native file search differs for ${entry.name}`,
  );
}

const resume = expected.get("resume");
assert.ok(resume?.ok);
assert.deepEqual(resume.ids, ["att-7", "att-5", "att-1"]);
const greek = expected.get("greek-final-sigma");
assert.ok(greek?.ok);
assert.deepEqual(greek.ids, ["att-2"]);
const dotted = expected.get("dotted-capital-i");
assert.ok(dotted?.ok);
assert.deepEqual(dotted.ids, ["att-3"]);

const nativePages: { ids: string[]; nextCursor: string | null }[] = [];
let nativeCursor: string | undefined;
for (let index = 0; index < 10; index += 1) {
  const result = await Effect.runPromise(
    Effect.result(readConversationFileSearchInNativeProcess(source, "", nativeCursor, 2)),
  );
  assert.equal(result._tag, "Success", "native paged search failed");
  nativePages.push({ ids: idsOf(result.success), nextCursor: result.success.nextCursor });
  if (result.success.nextCursor === null) break;
  nativeCursor = result.success.nextCursor;
}
assert.deepEqual(nativePages, expectedPages, "native paged search differs");

const missingDb = await Effect.runPromise(
  Effect.result(
    readConversationFileSearchInNativeProcess(
      { databasePath: join(root, "missing.db"), nativePath: BINARY },
      "résumé",
      undefined,
      50,
    ),
  ),
);
assert.equal(missingDb._tag, "Failure", "a missing database must fail in the native process");

const missingBinary = await Effect.runPromise(
  Effect.result(
    readConversationFileSearchInNativeProcess(
      { ...source, nativePath: join(root, "no-such-binary") },
      "résumé",
      undefined,
      50,
    ),
  ),
);
assert.equal(missingBinary._tag, "Failure", "a missing binary must fail closed");

const report = {
  passed: true,
  cases: cases.length,
  pages: expectedPages.length,
  resumeIds: resume.ids,
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
