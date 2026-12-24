import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "routine-scheduler-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "routineScheduler.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "routineScheduler.deletionAgentHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "routineScheduler.deletionAgentAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "routineScheduler.deletionAgentHas", instance, agentId: "agent-1" }), true);
call<null>({ op: "routineScheduler.deletionAgentDelete", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "routineScheduler.deletionAgentHas", instance, agentId: "agent-1" }), false);
assert.equal(call<string | null>({ op: "routineScheduler.deliveryTimezoneGet", instance, deliveryId: "d1" }), null);
call<null>({ op: "routineScheduler.deliveryTimezoneSet", instance, deliveryId: "d1", timezone: "UTC", limit: 2 });
call<null>({
  op: "routineScheduler.deliveryTimezoneSet",
  instance,
  deliveryId: "d2",
  timezone: "Europe/Madrid",
  limit: 2,
});
assert.equal(call<string | null>({ op: "routineScheduler.deliveryTimezoneGet", instance, deliveryId: "d1" }), "UTC");
call<null>({
  op: "routineScheduler.deliveryTimezoneSet",
  instance,
  deliveryId: "d3",
  timezone: "America/New_York",
  limit: 2,
});
assert.equal(call<string | null>({ op: "routineScheduler.deliveryTimezoneGet", instance, deliveryId: "d1" }), null);
assert.deepEqual(call<string[]>({ op: "routineScheduler.deliveryTimezoneKeys", instance }), ["d2", "d3"]);
assert.equal(call<boolean>({ op: "routineScheduler.checkingRoutineHas", instance, key: "agent-1:routine-1" }), false);
call<null>({ op: "routineScheduler.checkingRoutineAdd", instance, key: "agent-1:routine-1" });
assert.equal(call<boolean>({ op: "routineScheduler.checkingRoutineHas", instance, key: "agent-1:routine-1" }), true);
call<null>({ op: "routineScheduler.checkingRoutineDelete", instance, key: "agent-1:routine-1" });
assert.equal(call<boolean>({ op: "routineScheduler.checkingRoutineHas", instance, key: "agent-1:routine-1" }), false);
call<null>({ op: "routineScheduler.drop", instance });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
