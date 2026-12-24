import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "memory-review-cursors-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface CursorEntry {
  readonly agentId: string;
  readonly threadId: string | null;
  readonly cursor: string;
}

assert.equal(call<string>({ op: "memoryReviewCursors.key", agentId: "agent-1", threadId: null }), "agent-1");
assert.equal(
  call<string>({ op: "memoryReviewCursors.key", agentId: "agent-1", threadId: "thread-9" }),
  "agent-1\u0000thread-9",
);
const created = call<{ readonly instance: number }>({ op: "memoryReviewCursors.create" });
const instance = created.instance;
call<null>({
  op: "memoryReviewCursors.replaceAll",
  instance,
  cursors: [
    { agentId: "agent-1", threadId: null, cursor: "first" },
    { agentId: "agent-2", threadId: null, cursor: "other" },
    { agentId: "agent-1", threadId: null, cursor: "second" },
    { agentId: "agent-1", threadId: "thread-1", cursor: "thread" },
  ],
});
assert.deepEqual(call<CursorEntry[]>({ op: "memoryReviewCursors.values", instance }), [
  { agentId: "agent-1", threadId: null, cursor: "second" },
  { agentId: "agent-2", threadId: null, cursor: "other" },
  { agentId: "agent-1", threadId: "thread-1", cursor: "thread" },
]);
assert.equal(
  call<string | null>({ op: "memoryReviewCursors.get", instance, agentId: "agent-1", threadId: null }),
  "second",
);
assert.equal(
  call<string | null>({
    op: "memoryReviewCursors.get",
    instance,
    agentId: "agent-1",
    threadId: "thread-1",
  }),
  "thread",
);
assert.equal(
  call<string | null>({ op: "memoryReviewCursors.get", instance, agentId: "agent-9", threadId: null }),
  null,
);
assert.equal(
  call<boolean>({
    op: "memoryReviewCursors.set",
    instance,
    agentId: "agent-1",
    threadId: null,
    cursor: "second",
  }),
  false,
);
assert.equal(
  call<boolean>({
    op: "memoryReviewCursors.set",
    instance,
    agentId: "agent-1",
    threadId: null,
    cursor: "third",
  }),
  true,
);
assert.equal(
  call<boolean>({
    op: "memoryReviewCursors.set",
    instance,
    agentId: "agent-1",
    threadId: null,
    cursor: null,
  }),
  true,
);
assert.equal(
  call<boolean>({
    op: "memoryReviewCursors.set",
    instance,
    agentId: "agent-1",
    threadId: null,
    cursor: null,
  }),
  false,
);
assert.equal(call<boolean>({ op: "memoryReviewCursors.forgetAgent", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "memoryReviewCursors.forgetAgent", instance, agentId: "agent-1" }), false);
assert.deepEqual(call<CursorEntry[]>({ op: "memoryReviewCursors.values", instance }), [
  { agentId: "agent-2", threadId: null, cursor: "other" },
]);
call<null>({ op: "memoryReviewCursors.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
