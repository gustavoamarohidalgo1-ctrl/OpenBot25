import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "boot-recovery-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "bootRecovery.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "bootRecovery.orphanHas", instance, deliveryId: "a" }), false);
call<null>({ op: "bootRecovery.orphanAdd", instance, deliveryId: "a" });
call<null>({ op: "bootRecovery.orphanAdd", instance, deliveryId: "b" });
assert.equal(call<boolean>({ op: "bootRecovery.orphanHas", instance, deliveryId: "b" }), true);
assert.equal(call<boolean>({ op: "bootRecovery.orphanForProviderExit", instance, deliveryId: "c" }), true);
assert.equal(call<boolean>({ op: "bootRecovery.orphanForProviderExit", instance, deliveryId: "c" }), false);
assert.equal(call<boolean>({ op: "bootRecovery.lostHas", instance, deliveryId: "c" }), true);
assert.deepEqual(call<string[]>({ op: "bootRecovery.orphanKeys", instance }), ["a", "b", "c"]);
call<null>({ op: "bootRecovery.orphanRetain", instance, ids: ["b", "c"] });
assert.equal(call<boolean>({ op: "bootRecovery.orphanHas", instance, deliveryId: "a" }), false);
assert.deepEqual(call<string[]>({ op: "bootRecovery.orphanKeys", instance }), ["b", "c"]);
call<null>({ op: "bootRecovery.lostRetain", instance, ids: ["x"] });
assert.equal(call<boolean>({ op: "bootRecovery.lostHas", instance, deliveryId: "c" }), false);
call<null>({ op: "bootRecovery.lostDelete", instance, deliveryId: "a" });
assert.equal(call<boolean>({ op: "bootRecovery.orphanDelete", instance, deliveryId: "b" }), true);
assert.equal(call<boolean>({ op: "bootRecovery.orphanDelete", instance, deliveryId: "b" }), false);
assert.equal(call<boolean>({ op: "bootRecovery.unreadableHas", instance, key: "codex:s1" }), false);
call<null>({ op: "bootRecovery.unreadableAdd", instance, key: "codex:s1" });
assert.equal(call<boolean>({ op: "bootRecovery.unreadableHas", instance, key: "codex:s1" }), true);
assert.equal(call<boolean>({ op: "bootRecovery.historyCompactedGet", instance }), false);
call<null>({ op: "bootRecovery.historyCompactedSet", instance, value: true });
assert.equal(call<boolean>({ op: "bootRecovery.historyCompactedGet", instance }), true);
call<null>({ op: "bootRecovery.historyCompactedSet", instance, value: false });
assert.equal(call<boolean>({ op: "bootRecovery.historyCompactedGet", instance }), false);
assert.equal(call<boolean>({ op: "bootRecovery.threadEventsCompactedGet", instance }), false);
call<null>({ op: "bootRecovery.threadEventsCompactedSet", instance, value: true });
assert.equal(call<boolean>({ op: "bootRecovery.threadEventsCompactedGet", instance }), true);
assert.equal(call<boolean>({ op: "bootRecovery.messageSearchBackfillingGet", instance }), false);
call<null>({ op: "bootRecovery.messageSearchBackfillingSet", instance, value: true });
assert.equal(call<boolean>({ op: "bootRecovery.messageSearchBackfillingGet", instance }), true);
const second = call<{ instance: number }>({ op: "bootRecovery.create" }).instance;
const boot = <T>(name: string, details: DynamicRecord = {}) =>
  call<T>({ op: `bootRecovery.${name}`, instance: second, ...details });
boot("orphanDeliveries", { ids: ["old", "initial"], exited: false });
boot("orphanDeliveries", { ids: ["initial", "b", "c", "d", "gone"], exited: true });
assert.deepEqual(boot("orphanKeys"), ["old", "initial", "b", "c", "d", "gone"]);
assert.equal(boot("lostHas", { deliveryId: "initial" }), false);
const start = (id: string, lane: string) => ({ id, lane, status: "starting", turnId: null });
const own = "A\u0000";
const task = "A\u0000one";
assert.deepEqual(
  boot("prepare", {
    entries: [
      start("initial", own),
      start("b", task),
      start("c", own),
      { ...start("d", task), turnId: "known" },
      start("c", own),
      { ...start("e", own), status: "running" },
      start("f", "東京"),
    ],
  }),
  [
    [own, ["initial", "c"]],
    [task, ["b"]],
    ["東京", ["f"]],
  ],
);
assert.deepEqual(boot("orphanKeys"), ["initial", "b", "c", "d"]);
assert.equal(boot("lostHas", { deliveryId: "gone" }), false);
assert.equal(boot("lostHas", { deliveryId: "b" }), true);
boot("settled", { deliveryId: "b", current: "initial" });
assert.equal(boot("lostHas", { deliveryId: "b" }), false);
assert.deepEqual(boot("orphanKeys"), ["initial", "c", "d"]);
assert.deepEqual(call<string[]>({ op: "bootRecovery.orphanKeys", instance }), ["c"]);
for (const job of ["events", "history", "search"]) {
  assert.equal(boot("maintenance", { job, active: true }), true);
  assert.equal(boot("maintenance", { job, active: true }), false);
  assert.equal(boot("maintenance", { job, active: false }), true);
  assert.equal(boot("maintenance", { job, active: true }), true);
}
boot("drop");
call<null>({ op: "bootRecovery.drop", instance });
const report = { ok: true, cases: 11, groupedDeliveries: true, retainedOnlyUnresolved: true, independentJobs: 3 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
