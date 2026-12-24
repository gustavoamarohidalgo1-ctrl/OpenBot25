import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { operations as conversationWriterKeysOps } from "../src/backend/database/conversation-writer-keys-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-writer-keys-native-e2e");

function libraryFile():
  | "openbot_conversation_writer_keys.dll"
  | "libopenbot_conversation_writer_keys.dylib"
  | "libopenbot_conversation_writer_keys.so" {
  if (process.platform === "win32") return "openbot_conversation_writer_keys.dll";
  if (process.platform === "darwin") return "libopenbot_conversation_writer_keys.dylib";
  return "libopenbot_conversation_writer_keys.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("turn-events", () => {
    assert.strictEqual(conversationWriterKeysOps.isTurnEndEventNative("turn.completed"), true);
    assert.strictEqual(conversationWriterKeysOps.isTurnEndEventNative("turn.started"), false);
    assert.strictEqual(
      conversationWriterKeysOps.activityTurnIdNative({
        eventType: "turn.completed",
        detailTurnId: "t9",
        activeTurnId: "t1",
      }),
      "t9",
    );
    assert.strictEqual(
      conversationWriterKeysOps.activityTurnIdNative({
        eventType: "turn.started",
        detailTurnId: "t9",
        activeTurnId: "t1",
      }),
      "t1",
    );
    assert.strictEqual(
      conversationWriterKeysOps.activityTurnIdNative({
        eventType: "turn.completed",
        detailTurnId: null,
        activeTurnId: null,
      }),
      null,
    );
  });
  check("stored-key-and-merge", () => {
    assert.strictEqual(
      conversationWriterKeysOps.hasStoredKeyNative({
        storedTurnId: "t1",
        turnId: "t1",
        storedAuthor: "user",
        author: "user",
        storedItemType: null,
        itemType: null,
        storedCreatedAt: "2026-01-01T00:00:00.000Z",
        createdAt: "2026-01-01T00:00:00.000Z",
      }),
      true,
    );
    assert.strictEqual(
      conversationWriterKeysOps.hasStoredKeyNative({
        storedTurnId: "t1",
        turnId: "t2",
        storedAuthor: "user",
        author: "user",
        storedItemType: null,
        itemType: null,
        storedCreatedAt: "2026-01-01T00:00:00.000Z",
        createdAt: "2026-01-01T00:00:00.000Z",
      }),
      false,
    );
    assert.deepStrictEqual(conversationWriterKeysOps.mergeValueKeysNative(["a", "b"], ["b", "c"]), ["a", "b", "c"]);
    assert.strictEqual(
      conversationWriterKeysOps.streamedEventKeyNative({ threadId: "th1", eventType: "turn.step", messageId: "m1" }),
      '["th1","turn.step","m1"]',
    );
    assert.strictEqual(conversationWriterKeysOps.updateActivityIdNative("42"), "conversation.snapshot-updated:42");
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CONVERSATION_WRITER_KEYS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `conversation writer keys library not found at ${libraryPath}`);

  directChecks();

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
