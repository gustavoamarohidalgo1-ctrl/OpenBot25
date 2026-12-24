import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "media-catalog-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface PriceEntry {
  readonly at: number;
  readonly ttl: number;
  readonly credits: number | null;
}

const created = call<{ readonly instance: number }>({ op: "mediaCatalog.create" });
const instance = created.instance;
assert.equal(call<PriceEntry | null>({ op: "mediaCatalog.priceGet", instance, key: "k1" }), null);
call<null>({ op: "mediaCatalog.priceSet", instance, key: "k1", at: 100, ttl: 50, credits: 12, limit: 2 });
assert.deepEqual(call<PriceEntry | null>({ op: "mediaCatalog.priceGet", instance, key: "k1" }), {
  at: 100,
  ttl: 50,
  credits: 12,
});
call<null>({ op: "mediaCatalog.priceSet", instance, key: "k2", at: 200, ttl: 50, credits: null, limit: 2 });
assert.equal(call<number>({ op: "mediaCatalog.priceSize", instance }), 2);
call<null>({ op: "mediaCatalog.priceSet", instance, key: "k3", at: 300, ttl: 50, credits: 3, limit: 2 });
assert.equal(call<number>({ op: "mediaCatalog.priceSize", instance }), 2);
assert.equal(call<PriceEntry | null>({ op: "mediaCatalog.priceGet", instance, key: "k1" }), null);
assert.deepEqual(call<PriceEntry | null>({ op: "mediaCatalog.priceGet", instance, key: "k2" }), {
  at: 200,
  ttl: 50,
  credits: null,
});
call<null>({ op: "mediaCatalog.priceSet", instance, key: "k2", at: 250, ttl: 50, credits: 9, limit: 2 });
assert.deepEqual(call<PriceEntry | null>({ op: "mediaCatalog.priceGet", instance, key: "k2" }), {
  at: 250,
  ttl: 50,
  credits: 9,
});
call<null>({ op: "mediaCatalog.priceClear", instance });
assert.equal(call<number>({ op: "mediaCatalog.priceSize", instance }), 0);
call<null>({ op: "mediaCatalog.drop", instance });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
