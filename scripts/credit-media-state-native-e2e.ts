import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "credit-media-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "creditMediaState.create" });
const instance = created.instance;
assert.equal(call<unknown>({ op: "creditMediaState.catalogGet", instance }), null);
assert.equal(call<boolean>({ op: "creditMediaState.failedHas", instance, jobId: "job-1" }), false);
call<null>({ op: "creditMediaState.failedAdd", instance, jobId: "job-1" });
assert.equal(call<boolean>({ op: "creditMediaState.failedHas", instance, jobId: "job-1" }), true);
call<null>({ op: "creditMediaState.failedDelete", instance, jobId: "job-1" });
assert.equal(call<boolean>({ op: "creditMediaState.failedHas", instance, jobId: "job-1" }), false);
call<null>({
  op: "creditMediaState.catalogSet",
  instance,
  at: 1000,
  models: [
    ["m1", { id: "m1", name: "Model 1", kind: "image" }],
    ["m2", { id: "m2", name: "Model 2", kind: "video" }],
  ],
  unavailable: [{ id: "m3", name: "Model 3", kinds: ["image"] }],
});
assert.deepEqual(call<unknown>({ op: "creditMediaState.catalogGet", instance }), {
  at: 1000,
  models: [
    ["m1", { id: "m1", name: "Model 1", kind: "image" }],
    ["m2", { id: "m2", name: "Model 2", kind: "video" }],
  ],
  unavailable: [{ id: "m3", name: "Model 3", kinds: ["image"] }],
});
call<null>({
  op: "creditMediaState.catalogSet",
  instance,
  at: 2000,
  models: null,
  unavailable: [],
});
assert.deepEqual(call<unknown>({ op: "creditMediaState.catalogGet", instance }), {
  at: 2000,
  models: null,
  unavailable: [],
});
call<null>({ op: "creditMediaState.drop", instance });
const report = { ok: true, cases: 9 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
