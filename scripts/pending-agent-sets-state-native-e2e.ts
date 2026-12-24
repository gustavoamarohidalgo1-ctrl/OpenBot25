import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "pending-agent-sets-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

for (const prefix of ["profileSave", "sessionSettings"] as const) {
  const created = call<{ readonly instance: number }>({ op: `${prefix}.create` });
  const instance = created.instance;
  assert.equal(call<boolean>({ op: `${prefix}.has`, instance, agentId: "agent-1" }), false);
  call<null>({ op: `${prefix}.add`, instance, agentId: "agent-1" });
  call<null>({ op: `${prefix}.add`, instance, agentId: "agent-2" });
  assert.equal(call<boolean>({ op: `${prefix}.has`, instance, agentId: "agent-1" }), true);
  assert.deepEqual(call<string[]>({ op: `${prefix}.list`, instance }), ["agent-1", "agent-2"]);
  assert.equal(call<boolean>({ op: `${prefix}.delete`, instance, agentId: "agent-1" }), true);
  assert.equal(call<boolean>({ op: `${prefix}.delete`, instance, agentId: "agent-1" }), false);
  assert.deepEqual(call<string[]>({ op: `${prefix}.list`, instance }), ["agent-2"]);
  call<null>({ op: `${prefix}.clear`, instance });
  assert.equal(call<boolean>({ op: `${prefix}.has`, instance, agentId: "agent-2" }), false);
  call<null>({ op: `${prefix}.drop`, instance });
}
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
