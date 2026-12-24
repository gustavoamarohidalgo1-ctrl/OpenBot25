import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "duplication-gate-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "duplicationGate.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "duplicationGate.mayDrain", instance, agentId: "agent-1" }), true);
call<null>({ op: "duplicationGate.duplicatingAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "duplicationGate.duplicatingHas", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "duplicationGate.mayDrain", instance, agentId: "agent-1" }), false);
call<null>({ op: "duplicationGate.duplicatingDelete", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "duplicationGate.mayDrain", instance, agentId: "agent-1" }), true);
call<null>({ op: "duplicationGate.pendingAdd", instance, agentId: "agent-2" });
assert.equal(call<boolean>({ op: "duplicationGate.pendingHas", instance, agentId: "agent-2" }), true);
assert.equal(call<boolean>({ op: "duplicationGate.mayDrain", instance, agentId: "agent-2" }), false);
assert.deepEqual(call<string[]>({ op: "duplicationGate.pendingKeys", instance }), ["agent-2"]);
call<null>({
  op: "duplicationGate.operationSet",
  instance,
  agentId: "agent-2",
  operationId: "op-1",
  sourceAgentId: "agent-src",
});
assert.equal(
  call<{ operationId: string; sourceAgentId: string } | null>({
    op: "duplicationGate.operationGet",
    instance,
    agentId: "agent-2",
  })?.operationId,
  "op-1",
);
assert.equal(
  call<{ operationId: string; sourceAgentId: string } | null>({
    op: "duplicationGate.operationGet",
    instance,
    agentId: "agent-2",
  })?.sourceAgentId,
  "agent-src",
);
call<null>({ op: "duplicationGate.pendingDelete", instance, agentId: "agent-2" });
call<null>({ op: "duplicationGate.operationDelete", instance, agentId: "agent-2" });
assert.equal(call<boolean>({ op: "duplicationGate.pendingHas", instance, agentId: "agent-2" }), false);
assert.equal(call<unknown>({ op: "duplicationGate.operationGet", instance, agentId: "agent-2" }), null);
assert.deepEqual(call<string[]>({ op: "duplicationGate.pendingKeys", instance }), []);
call<null>({ op: "duplicationGate.drop", instance });
const report = { ok: true, cases: 9 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
