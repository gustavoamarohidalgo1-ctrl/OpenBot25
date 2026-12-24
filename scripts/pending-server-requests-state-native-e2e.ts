import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "pending-server-requests-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "pendingServerRequests.create" });
const instance = created.instance;
assert.equal(call<number>({ op: "pendingServerRequests.count", instance }), 0);
call<null>({ op: "pendingServerRequests.add", instance, id: "request-a" });
call<null>({ op: "pendingServerRequests.add", instance, id: 7 });
call<null>({ op: "pendingServerRequests.add", instance, id: "request-b" });
assert.equal(call<boolean>({ op: "pendingServerRequests.has", instance, id: "request-a" }), true);
assert.equal(call<boolean>({ op: "pendingServerRequests.has", instance, id: 7 }), true);
assert.equal(call<boolean>({ op: "pendingServerRequests.has", instance, id: "missing" }), false);
assert.deepEqual(call<Array<string | number>>({ op: "pendingServerRequests.list", instance }), [
  "request-a",
  7,
  "request-b",
]);
assert.equal(call<number>({ op: "pendingServerRequests.count", instance }), 3);
assert.equal(call<boolean>({ op: "pendingServerRequests.remove", instance, id: 7 }), true);
assert.equal(call<boolean>({ op: "pendingServerRequests.remove", instance, id: 7 }), false);
call<null>({ op: "pendingServerRequests.add", instance, id: "request-a" });
assert.deepEqual(call<Array<string | number>>({ op: "pendingServerRequests.list", instance }), [
  "request-a",
  "request-b",
]);
assert.deepEqual(call<Array<string | number>>({ op: "pendingServerRequests.takeAll", instance }), [
  "request-a",
  "request-b",
]);
assert.equal(call<number>({ op: "pendingServerRequests.count", instance }), 0);
call<null>({ op: "pendingServerRequests.add", instance, id: "request-c" });
call<null>({ op: "pendingServerRequests.clear", instance });
assert.deepEqual(call<Array<string | number>>({ op: "pendingServerRequests.list", instance }), []);
call<null>({ op: "pendingServerRequests.drop", instance });
const report = { ok: true, cases: 9 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
