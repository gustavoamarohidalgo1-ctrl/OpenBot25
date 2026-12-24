import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "delta-buffer-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface BufferedMessage {
  readonly text: string;
  readonly bytes: number;
  readonly unsavedBytes: number;
  readonly unsent: boolean;
}
interface BufferResult {
  readonly key: string;
  readonly message: BufferedMessage;
  readonly sendNow: boolean;
}
interface Captured {
  readonly key: string;
  readonly message: BufferedMessage;
}

const created = call<{ readonly instance: number }>({ op: "deltaBuffer.create" });
const instance = created.instance;
const delta = {
  agentId: "agent-1",
  externalThreadId: "thread-1",
  publicThreadId: "thread-1",
  turnId: "turn-1",
  messageId: "message-1",
  text: "hello",
  createdAt: "2026-12-15T00:00:00.000Z",
};
const first = call<BufferResult>({ op: "deltaBuffer.buffer", instance, delta });
assert.equal(first.key, "thread-1:turn-1:message-1");
assert.equal(first.message.text, "hello");
assert.equal(first.message.bytes, 5);
assert.equal(first.message.unsavedBytes, 5);
assert.equal(first.message.unsent, true);
assert.equal(first.sendNow, false);
const second = call<BufferResult>({ op: "deltaBuffer.buffer", instance, delta: { ...delta, text: " world" } });
assert.equal(second.message.text, "hello world");
assert.equal(second.message.bytes, 11);
assert.equal(second.message.unsavedBytes, 11);
assert.equal(call<string[]>({ op: "deltaBuffer.turnKeys", instance, turnId: "turn-1" }).length, 1);
assert.equal(call<string[]>({ op: "deltaBuffer.agentKeys", instance, agentId: "agent-1" }).length, 1);
assert.equal(call<Captured[]>({ op: "deltaBuffer.unsent", instance }).length, 1);
const captured = call<Captured | null>({ op: "deltaBuffer.capture", instance, key: first.key });
assert.ok(captured);
assert.equal(call<null>({ op: "deltaBuffer.capture", instance, key: first.key }), null);
call<null>({ op: "deltaBuffer.keep", instance, key: captured.key, message: captured.message });
call<null>({ op: "deltaBuffer.markLive", instance, key: captured.key });
assert.equal(call<Captured[]>({ op: "deltaBuffer.unsent", instance }).length, 0);
assert.equal(call<number>({ op: "deltaBuffer.count", instance }), 1);
const all = call<Captured[]>({ op: "deltaBuffer.takeAll", instance });
assert.equal(all.length, 1);
assert.equal(call<number>({ op: "deltaBuffer.count", instance }), 0);
const largeText = "a".repeat(70_000);
for (const count of [1, 2]) {
  const large = call<BufferResult>({ op: "deltaBuffer.buffer", instance, delta: { ...delta, text: largeText } });
  assert.equal(large.message.bytes, count * largeText.length);
  assert.equal(large.message.text, largeText.repeat(count));
}
const largeBatch = call<Captured[]>({ op: "deltaBuffer.takeAll", instance });
assert.equal(largeBatch.length, 1);
assert.equal(largeBatch[0]?.message.text, largeText.repeat(2));
assert.deepEqual(call<Captured[]>({ op: "deltaBuffer.takeAll", instance }), []);
for (let index = 0; index < 10; index++) {
  call<BufferResult>({
    op: "deltaBuffer.buffer",
    instance,
    delta: { ...delta, messageId: String(index), text: String(index).repeat(7000) },
  });
}
const batch = call<Captured[]>({ op: "deltaBuffer.takeAll", instance });
assert.equal(batch.length, 10);
for (const [index, item] of batch.entries()) assert.equal(item.message.text, String(index).repeat(7000));
call<BufferResult>({ op: "deltaBuffer.buffer", instance, delta: { ...delta, text: "A" } });
const pending = call<Captured>({ op: "deltaBuffer.capture", instance, key: first.key });
call<BufferResult>({ op: "deltaBuffer.buffer", instance, delta: { ...delta, text: "B" } });
call<null>({ op: "deltaBuffer.keep", instance, key: pending.key, message: pending.message });
const retry = call<Captured>({ op: "deltaBuffer.capture", instance, key: first.key });
assert.equal(retry.message.text, "AB");
assert.equal(retry.message.unsavedBytes, 2);
assert.equal(retry.message.bytes, 2);
assert.equal(retry.message.unsent, true);
call<null>({ op: "deltaBuffer.setSaveFailing", instance, value: true });
assert.equal(call<boolean>({ op: "deltaBuffer.saveFailing", instance }), true);
call<null>({ op: "deltaBuffer.setSaveFailing", instance, value: false });
assert.equal(call<boolean>({ op: "deltaBuffer.saveFailing", instance }), false);
assert.equal(call<boolean>({ op: "deltaBuffer.storageFailure", code: "ERR_SQLITE_ERROR", errcode: 5 }), true);
assert.equal(call<boolean>({ op: "deltaBuffer.storageFailure", code: "ERR_SQLITE_ERROR", errcode: 3 }), false);
call<null>({ op: "deltaBuffer.drop", instance });
const report = {
  ok: true,
  key: first.key,
  bytes: second.message.bytes,
  largeBytes: largeBatch[0]?.message.bytes,
  drained: batch.length,
  retryText: retry.message.text,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
