import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import type { ProviderHistoryFragment } from "../src/backend/provider-history";

const out = resolve(import.meta.dirname, "../.openbot-build/history-transactions-e2e");
const binary = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-conversation-writer.exe" : "openbot-conversation-writer",
);
const sessionId = "synthetic";
const threadId = "history";
const now = "2026-12-01T00:00:00.000Z";
const hash = (text: string) => createHash("sha256").update(text).digest("hex");
const run = Effect.runPromise;

class WriterDatabase extends OpenBotDatabase {
  override stageProviderHistoryFragment(): never {
    throw new Error("Unexpected stage fallback.");
  }
  override compactImportedProviderHistory(): never {
    throw new Error("Unexpected compaction fallback.");
  }
}

async function exercise(native: boolean) {
  const folder = await mkdtemp(join(out, "history-"));
  const database = native
    ? new WriterDatabase(folder, undefined, undefined, undefined, undefined, binary)
    : new OpenBotDatabase(folder);
  try {
    await run(database.initialize());
    const db = database.connection;
    db.prepare(
      "INSERT INTO projection_threads (thread_id,agent_id,title,created_at,updated_at,last_event_sequence) VALUES (?, 'agent', 'History', ?, ?, 1)",
    ).run(threadId, now, now);
    const ensure = (id: string, provider: string) =>
      database.ensureProviderHistoryImport({ sessionId: id, threadId, provider, externalSessionId: id });
    ensure(sessionId, "claude");
    const stage = async (fragment: ProviderHistoryFragment, id = sessionId) => {
      const { turnImported, rewroteItems, compactedItems } = native
        ? await run(database.stageProviderHistoryFragmentAsync(id, fragment))
        : database.stageProviderHistoryFragment({ sessionId: id, fragment });
      return { turnImported, rewroteItems, compactedItems };
    };
    const compact = async (after = 0) =>
      native
        ? run(database.compactImportedProviderHistoryAsync(after))
        : database.compactImportedProviderHistory(after);
    const read = () => ({
      imports: db
        .prepare(
          "SELECT session_id,thread_id,provider,cursor_json,state FROM provider_history_imports ORDER BY session_id",
        )
        .all(),
      turns: db
        .prepare(
          "SELECT session_id,turn_id,turn_status,turn_started_at,complete,imported FROM provider_history_turns ORDER BY session_id,turn_id",
        )
        .all(),
      items: db
        .prepare(
          "SELECT rowid,session_id,turn_id,item_key,item_index,item_json,imported FROM provider_history_staging ORDER BY rowid",
        )
        .all(),
    });
    const fingerprint = () => hash(JSON.stringify(read()));
    const initial = fingerprint();
    const item = (id: string, text: string) => ({ type: "agentMessage", id, text });
    const turnId = "Échange";
    const first = {
      ...item("🌎", "one"),
      extra: { tiny: 1e-7, normal: 1e-6, large: 1e21, nested: [true, null, "a\nb"] },
    };
    const fragment = {
      turnId,
      complete: true,
      status: "completed",
      startedAt: 100,
      itemOffset: 0,
      items: [first, item("b", "two")],
    };
    await assert.rejects(stage(fragment, "missing"), /Unknown provider history session/);
    db.exec(
      "CREATE TRIGGER fail_second BEFORE INSERT ON provider_history_staging WHEN NEW.item_key='b' BEGIN SELECT RAISE(ABORT,'reject item'); END",
    );
    await assert.rejects(stage(fragment), /reject item/);
    assert.equal(fingerprint(), initial);
    db.exec("DROP TRIGGER fail_second");
    await stage(fragment);
    const raw = JSON.stringify(first);
    assert.equal(read().items[0]?.item_json, raw);
    database.markProviderHistoryTurnImported(sessionId, turnId);
    database.markProviderHistoryImportState(sessionId, "complete", { resume: "é" });
    const prior = fingerprint();
    const repeated = await stage(fragment);
    assert.ok(repeated.turnImported);
    assert.equal(fingerprint(), prior);
    db.exec(
      "CREATE TRIGGER fail_compact BEFORE INSERT ON provider_history_staging WHEN NEW.item_key='b' BEGIN SELECT RAISE(ABORT,'reject digest'); END",
    );
    await assert.rejects(compact(), /reject digest/);
    assert.equal(fingerprint(), prior);
    db.exec("DROP TRIGGER fail_compact");
    const firstBatch = await compact();
    assert.deepEqual(firstBatch, {
      rows: 2,
      bytes: Buffer.byteLength(raw) + Buffer.byteLength(JSON.stringify(fragment.items[1])),
      lastRowId: 2,
    });
    assert.equal(read().items[0]?.item_json, JSON.stringify(`sha256:${hash(raw)}`));
    const digest = fingerprint();
    assert.deepEqual(await stage(fragment), { turnImported: true, rewroteItems: false, compactedItems: true });
    assert.equal(fingerprint(), digest);
    const edit = { ...fragment, items: [first, item("b", "edited")] };
    assert.deepEqual(await stage(edit), { turnImported: false, rewroteItems: true, compactedItems: false });
    assert.equal(read().items[0]?.item_json, raw);
    await stage({
      turnId,
      complete: false,
      items: [item("🌎", " + two"), item("🌎", "!"), item("🌎", "!"), { type: "agentMessage", text: "anon" }],
    });
    const merged = JSON.stringify({ ...first, text: "one + two!" });
    assert.equal(read().items[0]?.item_json, merged);
    assert.equal(read().items[2]?.item_key, "agentMessage:5");
    assert.equal(read().imports[0]?.cursor_json, JSON.stringify({ resume: "é" }));
    const duplicate = fingerprint();
    ensure("other", "acp");
    await stage(fragment, "other");
    database.markProviderHistoryTurnImported("other", turnId);
    await stage({ turnId: "partial", complete: false, items: [item("u", "new")] });
    assert.equal((await compact()).rows, 0);
    const batchTurn = "batch";
    await stage({
      turnId: batchTurn,
      complete: true,
      items: Array.from({ length: 257 }, (_, i) => item(`key-${i}`, `value ${i}`)),
    });
    database.markProviderHistoryTurnImported(sessionId, batchTurn);
    const page1 = await compact();
    assert.equal(page1.rows, 256);
    assert.ok(page1.lastRowId);
    const page2 = await compact(page1.lastRowId);
    assert.equal(page2.rows, 1);
    assert.ok(page2.lastRowId);
    assert.deepEqual(await compact(page2.lastRowId), { lastRowId: null, rows: 0, bytes: 0 });
    const big = {
      turnId: "large",
      complete: true,
      items: [item("large", "é".repeat(2 * 1024 * 1024)), item("tail", "end")],
    };
    await stage(big);
    database.markProviderHistoryTurnImported(sessionId, big.turnId);
    const full = await compact();
    assert.equal(full.rows, 1);
    assert.equal(full.bytes, Buffer.byteLength(JSON.stringify(big.items[0])));
    assert.ok(full.lastRowId);
    const tail = await compact(full.lastRowId);
    assert.equal(tail.rows, 1);
    assert.equal((await compact()).rows, 0);
    assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(), []);
    assert.equal(db.prepare("PRAGMA integrity_check").get()?.integrity_check, "ok");
    return {
      initial,
      prior,
      digest,
      duplicate,
      final: fingerprint(),
      firstBatch,
      rowLimit: [page1, page2],
      byteLimit: [full, tail],
      stageRollback: true,
      compactionRollback: true,
      integrity: "ok",
    };
  } finally {
    database.close();
    await rm(folder, { recursive: true, force: true });
  }
}

await mkdir(out, { recursive: true });
const reference = await exercise(false);
if (process.argv.includes("--reference")) {
  await writeFile(join(out, "reference.json"), JSON.stringify(reference, null, 2));
} else {
  const actual = await exercise(true);
  assert.deepEqual(actual, reference);
  await writeFile(join(out, "report.json"), JSON.stringify({ passed: true, ...actual }, null, 2));
}
