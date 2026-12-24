import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "crm-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

type Lookup = { readonly found: false } | { readonly found: true; readonly value: string | null };

const createdWrite = call<{ readonly instance: number }>({ op: "crmWrite.create" });
const write = createdWrite.instance;
assert.deepEqual(call<string[]>({ op: "crmWrite.touchedList", instance: write }), []);
call<null>({ op: "crmWrite.touchedAdd", instance: write, customerId: "cust-1" });
call<null>({ op: "crmWrite.touchedAdd", instance: write, customerId: "cust-2" });
call<null>({ op: "crmWrite.touchedAdd", instance: write, customerId: "cust-1" });
assert.deepEqual(call<string[]>({ op: "crmWrite.touchedList", instance: write }), ["cust-1", "cust-2"]);
call<null>({ op: "crmWrite.touchedClear", instance: write });
assert.deepEqual(call<string[]>({ op: "crmWrite.touchedList", instance: write }), []);
call<null>({ op: "crmWrite.drop", instance: write });

const createdSync = call<{ readonly instance: number }>({ op: "crmSourceSync.create" });
const sync = createdSync.instance;
assert.deepEqual(call<Lookup>({ op: "crmSourceSync.resolvedLookup", instance: sync, ref: "ref-1" }), {
  found: false,
});
call<null>({ op: "crmSourceSync.resolvedSet", instance: sync, ref: "ref-1", value: "cust-1" });
assert.deepEqual(call<Lookup>({ op: "crmSourceSync.resolvedLookup", instance: sync, ref: "ref-1" }), {
  found: true,
  value: "cust-1",
});
call<null>({ op: "crmSourceSync.resolvedSet", instance: sync, ref: "ref-2", value: null });
assert.deepEqual(call<Lookup>({ op: "crmSourceSync.resolvedLookup", instance: sync, ref: "ref-2" }), {
  found: true,
  value: null,
});
call<null>({ op: "crmSourceSync.resolvedClear", instance: sync });
assert.deepEqual(call<Lookup>({ op: "crmSourceSync.resolvedLookup", instance: sync, ref: "ref-1" }), {
  found: false,
});
call<null>({ op: "crmSourceSync.drop", instance: sync });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
