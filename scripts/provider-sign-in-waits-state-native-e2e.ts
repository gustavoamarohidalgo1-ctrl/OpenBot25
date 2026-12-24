import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "provider-sign-in-waits-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "providerSignInWaits.create" });
const instance = created.instance;
assert.equal(call<string | null>({ op: "providerSignInWaits.get", instance, agentId: "agent-1" }), null);
assert.equal(call<boolean>({ op: "providerSignInWaits.note", instance, agentId: "agent-1", provider: "codex" }), true);
assert.equal(call<boolean>({ op: "providerSignInWaits.note", instance, agentId: "agent-1", provider: "codex" }), false);
assert.equal(call<boolean>({ op: "providerSignInWaits.note", instance, agentId: "agent-1", provider: "claude" }), true);
assert.equal(call<boolean>({ op: "providerSignInWaits.note", instance, agentId: "agent-2", provider: "codex" }), true);
assert.deepEqual(call<Array<[string, string]>>({ op: "providerSignInWaits.entries", instance }), [
  ["agent-1", "claude"],
  ["agent-2", "codex"],
]);
call<null>({ op: "providerSignInWaits.delete", instance, agentId: "agent-1" });
assert.equal(call<string | null>({ op: "providerSignInWaits.get", instance, agentId: "agent-1" }), null);
assert.deepEqual(call<Array<[string, string]>>({ op: "providerSignInWaits.entries", instance }), [
  ["agent-2", "codex"],
]);
call<null>({ op: "providerSignInWaits.drop", instance });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
