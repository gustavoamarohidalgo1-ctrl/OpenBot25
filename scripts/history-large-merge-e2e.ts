import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = resolve(import.meta.dirname, "../.openbot-build/history-large-merge-e2e");
const sessionId = "large-merge";
const threadId = "synthetic-thread";
const turnId = "synthetic-turn";
const now = "2026-12-01T00:00:00.000Z";
const item = (text: string) => ({ type: "agentMessage", id: "repeated", text });
const hash = (text: string) => createHash("sha256").update(text).digest("hex");

function exercise(database: OpenBotDatabase) {
  const db = database.connection;
  db.prepare(
    "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, 'agent-1', 'Large merge', ?, ?, 1)",
  ).run(threadId, now, now);
  database.ensureProviderHistoryImport({ sessionId, threadId, provider: "codex", externalSessionId: "external" });
  database.stageProviderHistoryFragment({ sessionId, fragment: { turnId, complete: false, items: [item("start:")] } });
  const block = "x".repeat(6 * 1024 * 1024);
  const tail = { type: "agentMessage", text: "tail" };
  const staged = database.stageProviderHistoryFragment({
    sessionId,
    fragment: { turnId, complete: true, items: [item(block), item(":two"), item(":three"), tail] },
  });
  assert.equal(staged.state, "active");
  assert.equal(staged.turnImported, false);
  const rows = db
    .prepare(
      "SELECT item_key, item_index, item_json FROM provider_history_staging WHERE session_id = ? AND turn_id = ? ORDER BY item_index",
    )
    .all(sessionId, turnId);
  assert.deepEqual(
    rows.map((row) => [row.item_key, row.item_index]),
    [
      ["repeated", 0],
      ["agentMessage:4", 4],
    ],
  );
  const stored = rows[0]?.item_json;
  assert.ok(typeof stored === "string");
  const digest = hash(stored);
  assert.equal(digest, hash(JSON.stringify(item(`start:${block}:two:three`))));
  assert.equal(rows[1]?.item_json, JSON.stringify(tail));
  return { passed: true, rows: rows.length, mergedBytes: Buffer.byteLength(stored), digest };
}

await mkdir(out, { recursive: true });
const root = await mkdtemp(join(out, "fixture-"));
const database = new OpenBotDatabase(root);
try {
  await runCauseEffect(database.initialize());
  const report = exercise(database);
  await writeFile(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}
