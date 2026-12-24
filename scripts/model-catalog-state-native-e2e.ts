import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "model-catalog-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface ModelItem {
  readonly provider: string;
  readonly id: string;
  readonly name: string;
}

interface ModelSource {
  readonly label: string;
}

const created = call<{ readonly instance: number }>({ op: "modelCatalog.create" });
const instance = created.instance;
assert.deepEqual(call<ModelItem[]>({ op: "modelCatalog.list", instance }), []);
call<null>({
  op: "modelCatalog.replaceModels",
  instance,
  models: [
    { provider: "claude", id: "c1", name: "Claude 1" },
    { provider: "codex", id: "x1", name: "Codex 1" },
  ],
});
assert.deepEqual(call<ModelItem[]>({ op: "modelCatalog.list", instance }), [
  { provider: "claude", id: "c1", name: "Claude 1" },
  { provider: "codex", id: "x1", name: "Codex 1" },
]);
assert.equal(call<boolean>({ op: "modelCatalog.lists", instance, provider: "codex", id: "x1" }), true);
assert.equal(call<boolean>({ op: "modelCatalog.lists", instance, provider: "codex", id: "c1" }), false);
assert.deepEqual(call<ModelItem[]>({ op: "modelCatalog.modelsForProvider", instance, provider: "codex" }), [
  { provider: "codex", id: "x1", name: "Codex 1" },
]);
call<null>({
  op: "modelCatalog.replaceProviderModels",
  instance,
  provider: "codex",
  models: [{ provider: "codex", id: "x2", name: "Codex 2" }],
  providerOrder: ["claude", "codex"],
});
assert.deepEqual(call<ModelItem[]>({ op: "modelCatalog.list", instance }), [
  { provider: "claude", id: "c1", name: "Claude 1" },
  { provider: "codex", id: "x2", name: "Codex 2" },
]);
assert.equal(call<ModelSource | null>({ op: "modelCatalog.sourceGet", instance, provider: "codex" }), null);
assert.equal(
  call<boolean>({
    op: "modelCatalog.updateSource",
    instance,
    provider: "codex",
    source: { label: "s1" },
  }),
  true,
);
assert.equal(
  call<boolean>({
    op: "modelCatalog.updateSource",
    instance,
    provider: "codex",
    source: { label: "s1" },
  }),
  false,
);
call<null>({
  op: "modelCatalog.updateSource",
  instance,
  provider: "codex",
  source: { label: "s2" },
});
assert.deepEqual(call<ModelSource | null>({ op: "modelCatalog.sourceGet", instance, provider: "codex" }), {
  label: "s2",
});
assert.equal(
  call<boolean>({
    op: "modelCatalog.updateSource",
    instance,
    provider: "codex",
    source: null,
  }),
  true,
);
assert.equal(call<ModelSource | null>({ op: "modelCatalog.sourceGet", instance, provider: "codex" }), null);
assert.equal(
  call<boolean>({
    op: "modelCatalog.updateSource",
    instance,
    provider: "codex",
    source: null,
  }),
  false,
);
call<null>({ op: "modelCatalog.drop", instance });
const report = { ok: true, cases: 10 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
