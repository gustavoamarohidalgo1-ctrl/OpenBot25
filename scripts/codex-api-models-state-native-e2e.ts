import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "codex-api-models-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface ListedModels {
  readonly at: number;
  readonly models: readonly { readonly id: string }[];
}

call<null>({ op: "codexApiModels.clear" });
assert.equal(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-1" }), null);
call<null>({
  op: "codexApiModels.put",
  listing: "listing-1",
  at: 1000,
  ttlMs: 100,
  models: [{ id: "m1" }],
});
assert.deepEqual(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-1" }), {
  at: 1000,
  models: [{ id: "m1" }],
});
call<null>({
  op: "codexApiModels.put",
  listing: "listing-2",
  at: 1200,
  ttlMs: 100,
  models: [{ id: "m2" }],
});
assert.equal(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-1" }), null);
assert.deepEqual(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-2" }), {
  at: 1200,
  models: [{ id: "m2" }],
});
call<null>({
  op: "codexApiModels.put",
  listing: "listing-2",
  at: 1250,
  ttlMs: 100,
  models: [{ id: "m2" }, { id: "m3" }],
});
assert.deepEqual(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-2" }), {
  at: 1250,
  models: [{ id: "m2" }, { id: "m3" }],
});
call<null>({ op: "codexApiModels.clear" });
assert.equal(call<ListedModels | null>({ op: "codexApiModels.get", listing: "listing-2" }), null);
const report = { ok: true, cases: 7 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
