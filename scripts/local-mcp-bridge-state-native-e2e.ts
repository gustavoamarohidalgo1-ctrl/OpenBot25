import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "local-mcp-bridge-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "localMcpBridge.create" });
const instance = created.instance;
assert.equal(call<string | null>({ op: "localMcpBridge.sharedGet", instance, key: "dir:ns" }), null);
call<null>({ op: "localMcpBridge.sharedSet", instance, key: "dir:ns", value: "token-1" });
call<null>({ op: "localMcpBridge.sharedSet", instance, key: "dir:ns2", value: "token-2" });
assert.equal(call<string | null>({ op: "localMcpBridge.sharedGet", instance, key: "dir:ns" }), "token-1");
assert.deepEqual(call<string[]>({ op: "localMcpBridge.sharedKeys", instance }), ["dir:ns", "dir:ns2"]);
call<null>({ op: "localMcpBridge.sharedDelete", instance, key: "dir:ns" });
assert.equal(call<string | null>({ op: "localMcpBridge.sharedGet", instance, key: "dir:ns" }), null);
call<null>({ op: "localMcpBridge.sharedClear", instance });
assert.equal(call<string | null>({ op: "localMcpBridge.sharedGet", instance, key: "dir:ns2" }), null);
call<null>({ op: "localMcpBridge.trafficEventAdd", instance, kind: "connections", at: 10, limit: 3 });
call<null>({ op: "localMcpBridge.trafficEventAdd", instance, kind: "connections", at: 20, limit: 3 });
call<null>({ op: "localMcpBridge.trafficEventAdd", instance, kind: "refused", at: 30, limit: 3 });
call<null>({ op: "localMcpBridge.trafficEventAdd", instance, kind: "connections", at: 40, limit: 3 });
assert.equal(call<number>({ op: "localMcpBridge.trafficCountSince", instance, kind: "connections", from: 0 }), 2);
assert.equal(call<number>({ op: "localMcpBridge.trafficCountSince", instance, kind: "connections", from: 30 }), 1);
assert.equal(call<number>({ op: "localMcpBridge.trafficCountSince", instance, kind: "refused", from: 0 }), 1);
call<null>({ op: "localMcpBridge.trafficClear", instance });
assert.equal(call<number>({ op: "localMcpBridge.trafficCountSince", instance, kind: "connections", from: 0 }), 0);
call<null>({ op: "localMcpBridge.drop", instance });
const report = { ok: true, cases: 9 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
