import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "mcp-handoff-log-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "mcpHandoffLog.create" });
const instance = created.instance;
assert.deepEqual(call<string[]>({ op: "mcpHandoffLog.namesList", instance }), []);
assert.deepEqual(call<string[]>({ op: "mcpHandoffLog.valuesList", instance }), []);
call<null>({ op: "mcpHandoffLog.namesAdd", instance, name: "github" });
call<null>({ op: "mcpHandoffLog.namesAddMany", instance, names: ["github", "browser"] });
assert.deepEqual(call<string[]>({ op: "mcpHandoffLog.namesList", instance }), ["github", "browser"]);
call<null>({ op: "mcpHandoffLog.valuesAdd", instance, value: "token-a" });
call<null>({ op: "mcpHandoffLog.valuesAddMany", instance, values: ["token-a", "token-b"] });
call<null>({ op: "mcpHandoffLog.recordSecret", instance, value: "abc" });
call<null>({ op: "mcpHandoffLog.recordSecret", instance, value: "abcd" });
assert.equal(call<boolean>({ op: "mcpHandoffLog.valueHas", instance, value: "abc" }), false);
assert.equal(call<boolean>({ op: "mcpHandoffLog.valueHas", instance, value: "abcd" }), true);
assert.deepEqual(call<string[]>({ op: "mcpHandoffLog.valuesList", instance }), ["token-a", "token-b", "abcd"]);
call<null>({ op: "mcpHandoffLog.drop", instance });
const report = { ok: true, cases: 7 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
