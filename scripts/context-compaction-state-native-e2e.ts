import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "context-compaction-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "contextCompaction.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "contextCompaction.awaitingPostHas", instance, threadId: "thread-1" }), false);
call<null>({ op: "contextCompaction.awaitingPostAdd", instance, threadId: "thread-1" });
assert.equal(call<boolean>({ op: "contextCompaction.awaitingPostHas", instance, threadId: "thread-1" }), true);
assert.equal(call<boolean>({ op: "contextCompaction.awaitingPostDelete", instance, threadId: "thread-1" }), true);
assert.equal(call<boolean>({ op: "contextCompaction.awaitingPostDelete", instance, threadId: "thread-1" }), false);
call<null>({ op: "contextCompaction.awaitingPostAdd", instance, threadId: "thread-2" });
call<null>({ op: "contextCompaction.awaitingPostClear", instance });
assert.equal(call<boolean>({ op: "contextCompaction.awaitingPostHas", instance, threadId: "thread-2" }), false);
assert.equal(call<boolean>({ op: "contextCompaction.estimatingHas", instance, threadId: "thread-1" }), false);
call<null>({ op: "contextCompaction.estimatingAdd", instance, threadId: "thread-1" });
assert.equal(call<boolean>({ op: "contextCompaction.estimatingHas", instance, threadId: "thread-1" }), true);
call<null>({ op: "contextCompaction.estimatingDelete", instance, threadId: "thread-1" });
assert.equal(call<boolean>({ op: "contextCompaction.estimatingHas", instance, threadId: "thread-1" }), false);
call<null>({ op: "contextCompaction.estimatingAdd", instance, threadId: "thread-2" });
call<null>({ op: "contextCompaction.estimatingClear", instance });
assert.equal(call<boolean>({ op: "contextCompaction.estimatingHas", instance, threadId: "thread-2" }), false);
assert.equal(call<number | null>({ op: "contextCompaction.durationGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "contextCompaction.durationSet", instance, threadId: "thread-1", value: 12.5 });
assert.equal(call<number | null>({ op: "contextCompaction.durationGet", instance, threadId: "thread-1" }), 12.5);
call<null>({ op: "contextCompaction.durationDelete", instance, threadId: "thread-1" });
assert.equal(call<number | null>({ op: "contextCompaction.durationGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "contextCompaction.durationSet", instance, threadId: "thread-1", value: 99 });
call<null>({ op: "contextCompaction.durationClear", instance });
assert.equal(call<number | null>({ op: "contextCompaction.durationGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "contextCompaction.deadlineSet", instance, threadId: "thread-1", value: 5000 });
assert.equal(call<number | null>({ op: "contextCompaction.deadlineGet", instance, threadId: "thread-1" }), 5000);
call<null>({ op: "contextCompaction.deadlineDelete", instance, threadId: "thread-1" });
assert.equal(call<number | null>({ op: "contextCompaction.deadlineGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "contextCompaction.deadlineSet", instance, threadId: "thread-1", value: 6000 });
call<null>({ op: "contextCompaction.deadlineClear", instance });
assert.equal(call<number | null>({ op: "contextCompaction.deadlineGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "contextCompaction.retriedAdd", instance, threadId: "thread-1" });
assert.equal(call<boolean>({ op: "contextCompaction.retriedHas", instance, threadId: "thread-1" }), true);
call<null>({ op: "contextCompaction.retriedDelete", instance, threadId: "thread-1" });
assert.equal(call<boolean>({ op: "contextCompaction.retriedHas", instance, threadId: "thread-1" }), false);
call<null>({ op: "contextCompaction.retriedAdd", instance, threadId: "thread-2" });
call<null>({ op: "contextCompaction.retriedClear", instance });
assert.equal(call<boolean>({ op: "contextCompaction.retriedHas", instance, threadId: "thread-2" }), false);
call<null>({ op: "contextCompaction.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
