import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { ConversationMessage, HostAnalyticsInput } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import {
  type AgentHistorySelection,
  HistoryReferenceUnavailable,
  readAgentHistoryInStoreProcess,
} from "../src/backend/database/agent-history-queries";
import { startLineProcess } from "../src/backend/database/line-process";
import { STORAGE_PLACEMENT_PAGE, storageReads } from "../src/backend/database/storage-usage-queries";
import { readUsageReport, readUsageReportInNativeProcess } from "../src/backend/database/usage-report";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { readInStoreProcess } from "../src/backend/store-reader";
import { agentOf } from "./rust-stores/reading";

const OUTPUT = resolve(import.meta.dirname, "../.openbot-build/store-reader-native-e2e");
const NATIVE = join(
  resolve(import.meta.dirname, "../native/target/release"),
  process.platform === "win32" ? "openbot-store-read.exe" : "openbot-store-read",
);
const START = Date.parse("2026-03-04T05:06:07.000Z");
const at = (seconds: number) => new Date(START + seconds * 1000).toISOString();

assert.ok(existsSync(NATIVE), "Build openbot-store-read first.");
mkdirSync(OUTPUT, { recursive: true });
const root = mkdtempSync(join(tmpdir(), "openbot-store-reader-José ñ 🚀-"));
const database = new OpenBotDatabase(root, undefined, NATIVE, NATIVE);
const checks: string[] = [];

function outcome(run: () => unknown) {
  try {
    return { value: run() };
  } catch (error) {
    return { message: error instanceof Error ? error.message : String(error) };
  }
}

async function same(name: string, native: Effect.Effect<unknown, Error>, main: () => unknown) {
  const result = await Effect.runPromise(Effect.result(native));
  const actual = result._tag === "Success" ? { value: result.success } : { message: result.failure.message };
  assert.deepEqual(actual, outcome(main), name);
  checks.push(name);
}

const attachment = (id: string, name: string) => ({
  id,
  name,
  size: 12,
  mimeType: "text/plain",
  kind: "file" as const,
  previewKind: "none" as const,
  previewUrl: null,
});

function messages(): ConversationMessage[] {
  const words = ["café au lait", "日本語のテスト", "half 🚀 rocket\u2028next", "ΣΊΣΥΦΟΣ İstanbul 100%"];
  return Array.from({ length: 700 }, (_, index) => ({
    id: `m-${index}`,
    author: index % 2 ? "assistant" : "user",
    text: `${words[index % words.length]} ${index}`,
    createdAt: at(index),
    status: "completed",
    turnId: `turn-${index >> 1}`,
    ...(index === 350 ? { author: "system" as const, itemType: "context-reset" } : {}),
    ...(index % 10 ? {} : { reaction: "👍🏽" }),
    ...(index % 2 ? {} : { attachments: [attachment(`file-${index}`, `Résumé ${index} ΣΊΣ.txt`)] }),
  }));
}

function seed() {
  database.replaceAgents("seed-agents", [agentOf("agent-1", "thread-1")], "agents.seeded");
  database.persistConversation(
    { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 0, messages: messages() },
    "seeded",
    {},
    "seed",
  );
  for (const [index, provider] of ["codex", "claude", "opencode"].entries())
    database.usage.record({
      agentId: `agent-${index % 2}`,
      sessionId: `session-${index}`,
      turnId: `turn-${index}`,
      provider,
      model: index ? "claude-opus-4-8" : "gpt-5.6-luna",
      counterId: `counter-${index}`,
      tokens: { uncachedInput: 1000 * index, cachedInput: 200, cacheCreation: 0, output: 100 },
      baseline: false,
      occurredAt: at(index * 40_000),
    });
  database.backfillMessageSearchBatch(5000);
}

try {
  await runCauseEffect(database.initialize());
  seed();
  const source = { databasePath: database.path, nativePath: NATIVE };

  const history: [string, AgentHistorySelection][] = [
    ["thread-1", { limit: 20 }],
    ["thread-1", { limit: 500, acrossResets: true, author: "assistant" }],
    ["thread-1", { limit: 3, before: "m-600" }],
    ["thread-1", { limit: 3, messageId: "m-10" }],
    ["thread-2", { limit: 3 }],
  ];
  for (const [threadId, selection] of history)
    await same(
      `history ${threadId} ${JSON.stringify(selection)}`,
      readAgentHistoryInStoreProcess(source, "agent-1", threadId, selection).pipe(
        Effect.mapError((error) => (error instanceof Error ? error : new Error(String(error)))),
      ),
      () => database.readAgentHistory("agent-1", threadId, selection),
    );
  const change = database.connection.prepare(
    "UPDATE projection_thread_messages SET message_json = json_set(message_json, '$.reaction', ?) WHERE message_id = 'm-690'",
  );
  for (const reaction of ["ok", "🎉"]) {
    change.run(reaction);
    await same(
      `history with reaction ${reaction}`,
      readAgentHistoryInStoreProcess(source, "agent-1", "thread-1", { limit: 20 }),
      () => database.readAgentHistory("agent-1", "thread-1", { limit: 20 }),
    );
  }
  const refused = await Effect.runPromise(
    Effect.result(database.readAgentHistoryAsync("agent-1", "thread-1", { limit: 3, messageId: "none" })),
  );
  assert.ok(refused._tag === "Failure" && refused.failure instanceof HistoryReferenceUnavailable);
  checks.push("history refusal keeps its class");

  for (const [query, cursor, limit] of [
    ["", undefined, 50],
    ["résumé 1", undefined, 5],
    ["σίς", undefined, 50],
    ["none", undefined, 50],
  ] as const)
    await same(`files ${query}`, database.searchConversationFilesAsync(query, cursor, limit), () =>
      database.searchConversationFiles(query, cursor, limit),
    );

  for (const input of [
    { startDate: "2026-03-01", endDate: "2026-03-10", timeZone: "America/New_York" },
    { startDate: "2026-03-01", endDate: "2026-03-10", timeZone: "Asia/Kathmandu", agentId: "agent-1" },
  ] satisfies HostAnalyticsInput[])
    await same(`usage ${input.timeZone}`, readUsageReportInNativeProcess(source, input), () =>
      readUsageReport(database, input),
    );

  const storage = storageReads(database.connection);
  await same("storage threads", readInStoreProcess(source, "storage usage", "storage.threads", []), () =>
    storage.threads(),
  );
  await same("storage size", readInStoreProcess(source, "storage usage", "storage.threadSize", ["thread-1"]), () =>
    storage.threadSize("thread-1"),
  );
  await same(
    "storage placements",
    readInStoreProcess(source, "storage usage", "storage.placementPage", ["", STORAGE_PLACEMENT_PAGE]),
    () => storage.placementPage("", STORAGE_PLACEMENT_PAGE),
  );

  const lines = await startLineProcess("conversation search", NATIVE, ["--serve"]);
  for (const query of ["café", "日本", "100%", "half 🚀", "none"]) {
    const plan = database.prepareMessageSearch(query, undefined, undefined, 5);
    if (!plan) throw new Error("The search has no plan.");
    const found = await lines.run(
      { databasePath: database.path, operation: "reading.search.messages", input: [plan] },
      new AbortController().signal,
    );
    assert.deepEqual(found, database.searchConversationMessages(query, undefined, undefined, 5), query);
    checks.push(`messages ${query}`);
  }
  await lines.close();

  const damaged = join(root, "damaged.db");
  writeFileSync(damaged, "not a database");
  for (const [name, broken] of [
    ["missing database", { ...source, databasePath: join(root, "missing.db") }],
    ["damaged database", { ...source, databasePath: damaged }],
    ["missing program", { ...source, nativePath: join(root, "missing-program") }],
    ["unknown operation", source],
  ] as const) {
    const operation = name === "unknown operation" ? "storage.none" : "storage.threads";
    const result = await Effect.runPromise(Effect.result(readInStoreProcess(broken, "storage", operation, [])));
    assert.equal(result._tag, "Failure", name);
    checks.push(name);
  }
  assert.ok(!existsSync(join(root, "missing.db")), "The reader must not make a database.");

  writeFileSync(join(OUTPUT, "report.json"), `${JSON.stringify({ passed: true, checks }, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ passed: true, checks: checks.length })}\n`);
} finally {
  database.close();
  rmSync(root, { recursive: true, force: true });
}
