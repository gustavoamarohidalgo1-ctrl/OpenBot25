import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "mailbox-delivery-gate-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "mailboxDeliveryGate.create" });
const instance = created.instance;
assert.equal(call<number>({ op: "mailboxDeliveryGate.version", instance, agentId: "agent-1" }), 0);
const initial = call<boolean>({
  op: "mailboxDeliveryGate.validate",
  instance,
  agentIds: ["agent-1", "agent-2"],
  versions: [0, 0],
});
assert.equal(initial, true);
call<null>({ op: "mailboxDeliveryGate.block", instance, agentId: "agent-1" });
assert.equal(call<number>({ op: "mailboxDeliveryGate.version", instance, agentId: "agent-1" }), 1);
const blocked = call<boolean>({
  op: "mailboxDeliveryGate.validate",
  instance,
  agentIds: ["agent-1"],
  versions: [1],
});
assert.equal(blocked, false);
call<null>({ op: "mailboxDeliveryGate.unblock", instance, agentId: "agent-1" });
const stale = call<boolean>({
  op: "mailboxDeliveryGate.validate",
  instance,
  agentIds: ["agent-1"],
  versions: [0],
});
assert.equal(stale, false);
const current = call<boolean>({
  op: "mailboxDeliveryGate.validate",
  instance,
  agentIds: ["agent-1"],
  versions: [1],
});
assert.equal(current, true);
call<null>({ op: "mailboxDeliveryGate.block", instance, agentId: "agent-2" });
call<null>({ op: "mailboxDeliveryGate.block", instance, agentId: "agent-2" });
call<null>({ op: "mailboxDeliveryGate.unblock", instance, agentId: "agent-2" });
const released = call<boolean>({
  op: "mailboxDeliveryGate.validate",
  instance,
  agentIds: ["agent-2"],
  versions: [2],
});
assert.equal(released, true);
call<null>({ op: "mailboxDeliveryGate.drop", instance });
const report = { ok: true, cases: 7 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
