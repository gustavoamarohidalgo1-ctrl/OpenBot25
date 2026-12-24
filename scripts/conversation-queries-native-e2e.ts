import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  decodeSearchCursor,
  messageSearchPage,
  messageSearchQuery,
  normalizeSearchQuery,
  searchTermCanUseIndex,
} from "../src/backend/database/conversation-message-search";
import {
  conversationMarkerSqlFilter,
  decodeConversationFileSearchPage,
  prepareConversationFileSearch,
} from "../src/backend/database/conversation-queries";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

const adapter = nativeAdapter("database/conversation-queries");

function runOp<T>(payload: DynamicRecord): T | undefined {
  const result = adapter(payload);
  return result === undefined ? undefined : JSON.parse(JSON.stringify(result));
}

type ConversationPageCursorFields = NativeRecord<"ConversationPageCursorFields">;

type ConversationPageCursorDecoded = ConversationPageCursorFields | {
  readonly version: 1;
  readonly createdAt: string;
  readonly ordinal: number;
  readonly messageId: string;
};

function decodeConversationCursorNative(value: string): ConversationPageCursorDecoded | undefined {
  return runOp<{
    cursor: ConversationPageCursorDecoded;
  }>({ op: "decodeCursor", value })?.cursor;
}

function opValue<T>(request: DynamicRecord): T | undefined {
  return runOp<{
    value: T;
  }>(request)?.value;
}

function encodePageCursorNative(cursor: DynamicRecord): string | undefined {
  return opValue<string>({ op: "encodePageCursor", cursor });
}

function escapeLikeNative(value: string): string | undefined {
  return opValue<string>({ op: "escapeLike", value });
}

function pageKeyValuesNative(cursor: unknown): [
  string,
  number,
  string,
  number,
  string,
  number,
  string
] | undefined {
  return runOp<{
    values: [
      string,
      number,
      string,
      number,
      string,
      number,
      string
    ];
  }>({ op: "pageKeyValues", cursor })?.values;
}

function pageLimitNative(value: number): number | undefined {
  return opValue<number>({ op: "pageLimit", value });
}

function rowCursorNative(row: DynamicRecord): ConversationPageCursorFields | undefined {
  return runOp<{
    cursor: ConversationPageCursorFields;
  }>({ op: "rowCursor", row })?.cursor;
}

function encodeSearchCursor(offset: number): string {
  return Buffer.from(JSON.stringify({ version: 1, offset }), "utf8").toString("base64url");
}

function escapeLike(value: string): string {
  return escapeLikeNative(value) ?? value.replace(/[\\%_]/g, (character) => `\\${character}`);
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-queries-native-e2e");

function libraryFile():
  | "openbot_conversation_queries.dll"
  | "libopenbot_conversation_queries.dylib"
  | "libopenbot_conversation_queries.so" {
  if (process.platform === "win32") return "openbot_conversation_queries.dll";
  if (process.platform === "darwin") return "libopenbot_conversation_queries.dylib";
  return "libopenbot_conversation_queries.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const VALID_ATTACHMENT = {
  id: "att-1",
  name: "notes.txt",
  size: 12,
  kind: "file",
  mimeType: "text/plain",
  previewKind: "text",
  previewUrl: null,
};

interface FileRowOverrides {
  readonly message_id?: string;
  readonly metadata_json?: string;
}

function fileRow(attachment: unknown, overrides: FileRowOverrides = {}): DynamicRecord {
  return {
    agent_id: "agent-1",
    message_id: "msg-1",
    created_at: "2026-01-01T00:00:00.000Z",
    metadata_json: JSON.stringify(attachment),
    ...overrides,
  };
}

const MESSAGE_ONE = {
  id: "m1",
  turnId: "t1",
  author: "user",
  text: "hi",
  createdAt: "2026-01-01T00:00:00.000Z",
  status: "completed",
};

const CASES: readonly DecodeCase[] = [
  {
    name: "prepare-file-search-plain",
    run: () => outcome(() => prepareConversationFileSearch("  Hello   World%_\\  ")),
  },
  {
    name: "prepare-file-search-empty",
    run: () => outcome(() => prepareConversationFileSearch("   ")),
  },
  {
    name: "prepare-file-search-exclusions",
    run: () => outcome(() => prepareConversationFileSearch("report", undefined, 10, new Set(["agent-9", "agent-8"]))),
  },
  {
    name: "prepare-file-search-with-cursor",
    run: () => outcome(() => prepareConversationFileSearch("report", encodeSearchCursor(40), 25, new Set())),
  },
  {
    name: "prepare-file-search-bad-cursor-throws",
    run: () => outcome(() => prepareConversationFileSearch("report", "not-a-cursor")),
  },
  {
    name: "prepare-file-search-limit-capped",
    run: () => outcome(() => prepareConversationFileSearch("x", undefined, 500)),
  },
  {
    name: "prepare-file-search-limit-zero-throws",
    run: () => outcome(() => prepareConversationFileSearch("x", undefined, 0)),
  },
  {
    name: "prepare-file-search-limit-fraction-throws",
    run: () => outcome(() => prepareConversationFileSearch("x", undefined, 2.5)),
  },
  {
    name: "decode-file-page-valid",
    run: () =>
      outcome(() =>
        decodeConversationFileSearchPage(
          [
            fileRow(VALID_ATTACHMENT),
            fileRow({ id: "att-2" }, { message_id: "msg-2" }),
            fileRow(VALID_ATTACHMENT, { message_id: "msg-3" }),
          ],
          prepareConversationFileSearch("notes", undefined, 2),
        ),
      ),
  },
  {
    name: "decode-file-page-no-more",
    run: () =>
      outcome(() =>
        decodeConversationFileSearchPage(
          [fileRow(VALID_ATTACHMENT)],
          prepareConversationFileSearch("notes", encodeSearchCursor(2), 2),
        ),
      ),
  },
  {
    name: "decode-file-page-bad-json-throws",
    run: () =>
      outcome(() =>
        decodeConversationFileSearchPage(
          [fileRow(VALID_ATTACHMENT, { metadata_json: "{oops" })],
          prepareConversationFileSearch("notes", undefined, 5),
        ),
      ),
  },
  {
    name: "marker-filter-none",
    run: () => outcome(() => conversationMarkerSqlFilter({})),
  },
  {
    name: "marker-filter-all",
    run: () =>
      outcome(() =>
        conversationMarkerSqlFilter({
          excludeRoutineEvents: true,
          excludeRoutineRunEvents: true,
          excludeHostedSiteEvents: true,
          excludeRoutineQuietAnswers: true,
          excludeSettingLinks: true,
        }),
      ),
  },
  {
    name: "marker-filter-one",
    run: () => outcome(() => conversationMarkerSqlFilter({ excludeRoutineQuietAnswers: true })),
  },
  {
    name: "normalize-basic",
    run: () => outcome(() => normalizeSearchQuery("  Foo\t BAR\n\nBaz ")),
  },
  {
    name: "normalize-nbsp",
    run: () => outcome(() => normalizeSearchQuery("a b c")),
  },
  {
    name: "normalize-greek",
    run: () => outcome(() => normalizeSearchQuery("ΟΣ ΣΣ")),
  },
  {
    name: "normalize-empty",
    run: () => outcome(() => normalizeSearchQuery("   ")),
  },
  {
    name: "term-short",
    run: () => outcome(() => searchTermCanUseIndex("ab cd")),
  },
  {
    name: "term-longest-wins",
    run: () => outcome(() => searchTermCanUseIndex("ab abcde x")),
  },
  {
    name: "term-astral",
    run: () => outcome(() => searchTermCanUseIndex("a 😀😀")),
  },
  {
    name: "term-astral-three",
    run: () => outcome(() => searchTermCanUseIndex("😀😀😀 x")),
  },
  {
    name: "escape-like",
    run: () => outcome(() => escapeLike("a%b_c\\d%e")),
  },
  {
    name: "decode-search-cursor-roundtrip",
    run: () => outcome(() => decodeSearchCursor(encodeSearchCursor(17))),
  },
  {
    name: "decode-search-cursor-garbage-throws",
    run: () => outcome(() => decodeSearchCursor("@@@not-base64@@@")),
  },
  {
    name: "decode-search-cursor-negative-throws",
    run: () =>
      outcome(() =>
        decodeSearchCursor(Buffer.from(JSON.stringify({ version: 1, offset: -3 }), "utf8").toString("base64url")),
      ),
  },
  {
    name: "decode-search-cursor-version2-throws",
    run: () =>
      outcome(() =>
        decodeSearchCursor(Buffer.from(JSON.stringify({ version: 2, offset: 3 }), "utf8").toString("base64url")),
      ),
  },
  {
    name: "search-page-mixed-rows",
    run: () =>
      outcome(() =>
        messageSearchPage(
          [
            {
              count: 2,
              agent_id: "agent-1",
              message_json: JSON.stringify(MESSAGE_ONE),
              task_id: null,
            },
            { count: 2, agent_id: "agent-1", message_json: null, task_id: "task-9" },
          ],
          0,
        ),
      ),
  },
  {
    name: "search-page-last-page",
    run: () =>
      outcome(() =>
        messageSearchPage(
          [
            {
              count: 2,
              agent_id: "agent-1",
              message_json: JSON.stringify(MESSAGE_ONE),
              task_id: "task-9",
            },
          ],
          1,
        ),
      ),
  },
  {
    name: "search-page-empty",
    run: () => outcome(() => messageSearchPage([], 0)),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "prepare-file-search-plain": {
    value: {
      sql: "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             AND openbot_lowercase(openbot_collapse_whitespace(attachment.name)) LIKE ? ESCAPE '\\'\n             \n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
      parameters: ["%hello world\\%\\_\\\\%"],
      limit: 50,
      offset: 0,
    },
  },
  "prepare-file-search-empty": {
    value: {
      sql: "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             \n             \n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
      parameters: [],
      limit: 50,
      offset: 0,
    },
  },
  "prepare-file-search-exclusions": {
    value: {
      sql: "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             AND openbot_lowercase(openbot_collapse_whitespace(attachment.name)) LIKE ? ESCAPE '\\'\n             AND thread.agent_id NOT IN (SELECT value FROM json_each(?))\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
      parameters: ["%report%", "[\"agent-9\",\"agent-8\"]"],
      limit: 10,
      offset: 0,
    },
  },
  "prepare-file-search-with-cursor": {
    value: {
      sql: "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             AND openbot_lowercase(openbot_collapse_whitespace(attachment.name)) LIKE ? ESCAPE '\\'\n             \n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
      parameters: ["%report%"],
      limit: 25,
      offset: 40,
    },
  },
  "prepare-file-search-bad-cursor-throws": { error: "Native operation is unavailable." },
  "prepare-file-search-limit-capped": {
    value: {
      sql: "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             AND openbot_lowercase(openbot_collapse_whitespace(attachment.name)) LIKE ? ESCAPE '\\'\n             \n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
      parameters: ["%x%"],
      limit: 100,
      offset: 0,
    },
  },
  "prepare-file-search-limit-zero-throws": { error: "Native operation is unavailable." },
  "prepare-file-search-limit-fraction-throws": { error: "Native operation is unavailable." },
  "decode-file-page-valid": {
    value: {
      results: [
        {
          agentId: "agent-1",
          messageId: "msg-1",
          createdAt: "2026-01-01T00:00:00.000Z",
          attachment: {
            id: "att-1",
            name: "notes.txt",
            size: 12,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "text",
            previewUrl: null,
          },
        },
      ],
      nextCursor: "eyJ2ZXJzaW9uIjoxLCJvZmZzZXQiOjJ9",
    },
  },
  "decode-file-page-no-more": {
    value: {
      results: [
        {
          agentId: "agent-1",
          messageId: "msg-1",
          createdAt: "2026-01-01T00:00:00.000Z",
          attachment: {
            id: "att-1",
            name: "notes.txt",
            size: 12,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "text",
            previewUrl: null,
          },
        },
      ],
      nextCursor: null,
    },
  },
  "decode-file-page-bad-json-throws": { error: "Native operation is unavailable." },
  "marker-filter-none": { value: "AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')" },
  "marker-filter-all": {
    value: "AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')\nAND COALESCE(item_type, '') NOT LIKE 'skill-event:%' AND COALESCE(item_type, '') NOT LIKE 'routine-event:%' AND COALESCE(item_type, '') NOT LIKE 'marketplace-suggestion:%'\nAND COALESCE(item_type, '') NOT LIKE 'routine-run-event:%'\nAND COALESCE(item_type, '') NOT LIKE 'hosted-site-event:%'\nAND COALESCE(item_type, '') != 'routine_quiet_answer'\nAND COALESCE(item_type, '') NOT LIKE 'setting-link:%'",
  },
  "marker-filter-one": {
    value: "AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')\nAND COALESCE(item_type, '') != 'routine_quiet_answer'",
  },
  "normalize-basic": { value: "foo bar baz" },
  "normalize-nbsp": { value: "a b c" },
  "normalize-greek": { value: "ος σς" },
  "normalize-empty": { value: "" },
  "term-short": { value: false },
  "term-longest-wins": { value: true },
  "term-astral": { value: false },
  "term-astral-three": { value: true },
  "escape-like": { value: "a\\%b\\_c\\\\d\\%e" },
  "decode-search-cursor-roundtrip": { value: 17 },
  "decode-search-cursor-garbage-throws": { error: "The conversation search cursor is invalid." },
  "decode-search-cursor-negative-throws": { error: "The conversation search cursor is invalid." },
  "decode-search-cursor-version2-throws": { error: "The conversation search cursor is invalid." },
  "search-page-mixed-rows": {
    value: {
      results: [
        {
          agentId: "agent-1",
          message: {
            id: "m1",
            turnId: "t1",
            author: "user",
            text: "hi",
            createdAt: "2026-01-01T00:00:00.000Z",
            status: "completed",
          },
        },
      ],
      total: 2,
      nextCursor: "eyJ2ZXJzaW9uIjoxLCJvZmZzZXQiOjF9",
    },
  },
  "search-page-last-page": {
    value: {
      results: [
        {
          agentId: "agent-1",
          message: {
            id: "m1",
            turnId: "t1",
            author: "user",
            text: "hi",
            createdAt: "2026-01-01T00:00:00.000Z",
            status: "completed",
          },
          taskId: "task-9",
        },
      ],
      total: 2,
      nextCursor: null,
    },
  },
  "search-page-empty": { value: { results: [], total: 0, nextCursor: null } },
};

function compare(entry: DecodeCase): void {
  const pass = entry.name in EXPECTED && JSON.stringify(entry.run()) === JSON.stringify(EXPECTED[entry.name]);
  results.push({ name: entry.name, pass });
}

function directChecks(): void {
  const cursor = {
    version: 2 as const,
    groupStart: "2026-01-01T00:00:00.000Z",
    groupFirst: 0,
    groupId: "turn-1",
    turnRank: 3,
    createdAt: "2026-01-01T01:00:00.000Z",
    ordinal: 7,
    messageId: "msg-7",
  };
  const row = {
    group_start: cursor.groupStart,
    group_first: 0,
    group_id: "turn-1",
    turn_rank: 3,
    created_at: cursor.createdAt,
    ordinal: 7,
    message_id: "msg-7",
  };
  let pass = true;
  try {
    assert.strictEqual(pageLimitNative(150), 100);
    assert.strictEqual(pageLimitNative(7), 7);
    assert.strictEqual(pageLimitNative(0), undefined);
    assert.deepStrictEqual(rowCursorNative(row), cursor);
    assert.strictEqual(rowCursorNative({ group_start: "x" }), undefined);
    assert.deepStrictEqual(pageKeyValuesNative(cursor), [
      cursor.groupStart,
      cursor.groupFirst,
      cursor.groupId,
      cursor.turnRank,
      cursor.createdAt,
      cursor.ordinal,
      cursor.messageId,
    ]);
    const encoded = Buffer.from(JSON.stringify(cursor), "utf8").toString("base64url");
    assert.strictEqual(encodePageCursorNative(cursor), encoded);
    assert.deepStrictEqual(decodeConversationCursorNative(encoded), cursor);
    const legacy = { version: 1, createdAt: cursor.createdAt, ordinal: 7, messageId: "msg-7" };
    assert.deepStrictEqual(
      decodeConversationCursorNative(Buffer.from(JSON.stringify(legacy), "utf8").toString("base64url")),
      legacy,
    );
    assert.strictEqual(decodeConversationCursorNative("garbage!!"), undefined);
  } catch {
    pass = false;
  }
  results.push({ name: "direct-internal-helpers", pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CONVERSATION_QUERIES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `conversation queries library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  directChecks();

  {
    const plan = {
      normalized: "budget report",
      agentId: "agent-1",
      limit: 20,
      offset: 40,
      includeSideThreads: false,
      excludedAgentIds: ["agent-x"],
      useIndex: true,
    };
    const digest = createHash("sha256")
      .update(JSON.stringify(messageSearchQuery(plan, true)))
      .digest("hex");
    results.push({
      name: "message-search-sql",
      pass: digest === "ccca61fe2c6b17d484a2c7baf0eb49a37451121f621330fe75646a5bb7d7b444",
    });
  }

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
