import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import type { ProviderHistoryFragment } from "../src/backend/provider-history";

const out = resolve(import.meta.dirname, "../.openbot-build/provider-history-staging-e2e");
const sessionId = "session-1";
const threadId = "thread-1";
const turnId = "main";
const time = "2026-12-01T00:00:00.000Z";
const hash = (text: string) => JSON.stringify(`sha256:${createHash("sha256").update(text).digest("hex")}`);

function exercise(database: OpenBotDatabase) {
  const db = database.connection;
  db.prepare(
    "INSERT INTO projection_threads (thread_id, agent_id, title, created_at, updated_at, last_event_sequence) VALUES (?, 'agent-1', 'Staging', ?, ?, 1)",
  ).run(threadId, time, time);
  const session = { sessionId, threadId, provider: "codex", externalSessionId: "external-1" };
  assert.equal(database.ensureProviderHistoryImport(session).state, "pending");
  const stage = (fragment: ProviderHistoryFragment, cursor?: unknown) =>
    database.stageProviderHistoryFragment({ sessionId, fragment, cursor });
  const rows = () =>
    db
      .prepare(
        "SELECT item_key, item_index, item_json, imported FROM provider_history_staging WHERE session_id = ? AND turn_id = ? ORDER BY item_index, item_key",
      )
      .all(sessionId, turnId)
      .map((row) => [row.item_key, row.item_index, row.item_json, row.imported]);
  const cursorJson = () =>
    db.prepare("SELECT cursor_json FROM provider_history_imports WHERE session_id = ?").get(sessionId)?.cursor_json;
  const first = { type: "agentMessage", id: "first", text: "café 🌎", extra: { z: 1e-7, a: "line\n2" } };
  const second = { type: "agentMessage", id: "second", text: "second" };
  const fragment = {
    turnId,
    startedAt: 20,
    complete: true,
    status: "completed",
    itemOffset: 0,
    items: [first, second],
  };
  const cursor = { offset: 2, label: "á 🌎" };
  const initial = stage(fragment, cursor);
  assert.equal(initial.state, "active");
  assert.equal(initial.turnImported, false);
  assert.equal(cursorJson(), JSON.stringify(cursor));
  const rawFirst = JSON.stringify(first);
  const rawSecond = JSON.stringify(second);
  assert.deepEqual(rows(), [
    ["first", 0, rawFirst, 0],
    ["second", 1, rawSecond, 0],
  ]);
  database.markProviderHistoryTurnImported(sessionId, turnId);
  database.markProviderHistoryImportState(sessionId, "complete");
  const compact = database.compactImportedProviderHistory(0);
  assert.equal(compact.rows, 2);
  assert.equal(compact.bytes, Buffer.byteLength(rawFirst) + Buffer.byteLength(rawSecond));
  const compacted = [
    ["first", 0, hash(rawFirst), 1],
    ["second", 1, hash(rawSecond), 1],
  ];
  assert.deepEqual(rows(), compacted);
  const repeated = stage(fragment);
  assert.equal(repeated.state, "complete");
  assert.equal(repeated.turnImported, true);
  assert.equal(repeated.rewroteItems, false);
  assert.equal(repeated.compactedItems, true);
  assert.deepEqual(rows(), compacted);
  assert.equal(stage(fragment, null).state, "complete");
  assert.equal(cursorJson(), "null");
  assert.equal(stage(fragment, cursor).state, "complete");
  const edit = { ...second, text: "updated" };
  const edited = { ...fragment, items: [first, edit] };
  assert.throws(() => stage(edited, 1n), /Native operation is unavailable/);
  assert.deepEqual(rows(), compacted);
  assert.equal(cursorJson(), JSON.stringify(cursor));
  assert.equal(database.providerHistoryImport(sessionId)?.state, "complete");
  assert.equal(database.stagedProviderHistoryTurns(sessionId)[0]?.imported, true);
  const restored = stage(edited);
  assert.equal(restored.state, "active");
  assert.equal(restored.turnImported, false);
  assert.equal(restored.rewroteItems, true);
  assert.equal(restored.compactedItems, false);
  assert.deepEqual(rows(), [
    ["first", 0, rawFirst, 0],
    ["second", 1, JSON.stringify(edit), 0],
  ]);
  assert.equal(cursorJson(), JSON.stringify(cursor));
  database.markProviderHistoryTurnImported(sessionId, turnId);
  stage({
    turnId,
    complete: false,
    items: [
      { ...second, text: " + more" },
      { ...second, text: "!" },
      { type: "agentMessage", text: "anonymous" },
    ],
  });
  const pending = database.stagedProviderHistoryItems({ sessionId, turnId, pendingOnly: true });
  assert.deepEqual(
    pending.map(({ itemKey, itemIndex, item }) => [itemKey, itemIndex, item.text]),
    [
      ["second", 1, "updated + more!"],
      ["agentMessage:4", 4, "anonymous"],
    ],
  );
  assert.equal(database.stagedProviderHistoryTurns(sessionId)[0]?.complete, true);
  stage({ turnId, complete: true, itemOffset: 9, items: [second] });
  assert.deepEqual(
    database
      .stagedProviderHistoryItems({ sessionId, turnId, afterIndex: 4 })
      .map(({ itemKey, itemIndex, item }) => [itemKey, itemIndex, item.text]),
    [["second", 9, "second"]],
  );
  database.markProviderHistoryTurnImported(sessionId, turnId);
  const statusOnly = stage({ turnId, complete: true, status: "interrupted", items: [] });
  assert.equal(statusOnly.turnImported, false);
  stage({ turnId: "other", startedAt: 20, complete: true, items: [] });
  stage({ turnId: "unknown-a", complete: true, items: [] });
  stage({ turnId: "unknown-b", complete: true, items: [] });
  const page = database.stagedProviderHistoryTurnPage(sessionId, { limit: 1 });
  assert.deepEqual(page.nextCursor, { turnId: "other", startedAt: 20 });
  assert.ok(page.nextCursor);
  const next = database.stagedProviderHistoryTurnPage(sessionId, { limit: 2, after: page.nextCursor });
  assert.deepEqual(
    next.turns.map((turn) => turn.turnId),
    ["main", "unknown-b"],
  );
  assert.deepEqual(next.nextCursor, { turnId: "unknown-b", startedAt: null });
  assert.ok(next.nextCursor);
  const last = database.stagedProviderHistoryTurnPage(sessionId, { limit: 2, after: next.nextCursor });
  assert.deepEqual(
    last.turns.map((turn) => turn.turnId),
    ["unknown-a"],
  );
  assert.equal(last.nextCursor, null);
  assert.throws(
    () => database.stageProviderHistoryFragment({ sessionId: "missing", fragment }),
    /Unknown provider history session/,
  );
  return {
    passed: true,
    compactedRows: compact.rows,
    compactedBytes: compact.bytes,
    restored: restored.rewroteItems,
    pendingIndices: pending.map((item) => item.itemIndex),
    turns: database.stagedProviderHistoryTurns(sessionId).map((turn) => turn.turnId),
  };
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
