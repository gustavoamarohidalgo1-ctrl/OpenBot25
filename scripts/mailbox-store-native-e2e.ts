import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/mailbox-store-native-e2e");

function libraryFile(): "openbot_mailbox_store.dll" | "libopenbot_mailbox_store.dylib" | "libopenbot_mailbox_store.so" {
  if (process.platform === "win32") return "openbot_mailbox_store.dll";
  if (process.platform === "darwin") return "libopenbot_mailbox_store.dylib";
  return "libopenbot_mailbox_store.so";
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
  check("lanes-and-delivery", () => {
    assert.strictEqual(mailboxStoreOps.channelLaneNative("chan-1"), "\u0001channel:chan-1");
    assert.strictEqual(mailboxStoreOps.laneChannelIdNative("\u0001channel:chan-1"), "chan-1");
    assert.strictEqual(mailboxStoreOps.laneChannelIdNative("other"), null);
    assert.strictEqual(mailboxStoreOps.laneChannelIdNative(null), null);
    assert.strictEqual(mailboxStoreOps.waitsPlanContinuationNative("queued", true), true);
    assert.strictEqual(mailboxStoreOps.waitsPlanContinuationNative("running", true), false);
    assert.strictEqual(mailboxStoreOps.isActiveDeliveryNative("starting"), true);
    assert.strictEqual(mailboxStoreOps.isActiveDeliveryNative("done"), false);
  });
  check("queue-order-and-marks", () => {

    assert.strictEqual(
      mailboxStoreOps.sameIdempotencyMarkNative({ sameSourceRef: true, leftRevision: 2, rightRevision: 2 }),
      true,
    );
    assert.strictEqual(
      mailboxStoreOps.sameIdempotencyMarkNative({ sameSourceRef: true, leftRevision: 2, rightRevision: 3 }),
      false,
    );
  });
  check("keys-and-times", () => {

    assert.strictEqual(mailboxStoreOps.voiceTransferIdNative("m1"), "voice-m1");
    assert.strictEqual(
      mailboxStoreOps.conversationTimeNative({ ownMessage: false, createdAt: "c1", steeredAt: "s1" }),
      "s1",
    );
    assert.strictEqual(
      mailboxStoreOps.conversationTimeNative({ ownMessage: true, createdAt: "c1", steeredAt: "s1" }),
      "c1",
    );
    assert.strictEqual(
      mailboxStoreOps.isTaskRequestNative({ hasSenderTaskId: true, senderKindAgent: true, expectsReplyNotFalse: true }),
      true,
    );
    assert.strictEqual(
      mailboxStoreOps.isTaskRequestNative({
        hasSenderTaskId: true,
        senderKindAgent: true,
        expectsReplyNotFalse: false,
      }),
      false,
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MAILBOX_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `mailbox store library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_MAILBOX_STORE_DISABLED = "1";
  
  delete process.env.OPENBOT_MAILBOX_STORE_DISABLED;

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
