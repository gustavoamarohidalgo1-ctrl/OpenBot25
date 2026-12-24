import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "memory-hold-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface MemoryHoldState {
  readonly criticalReleased: boolean;
  readonly releasing: boolean;
  readonly releaseFailed: boolean;
  readonly toldCount: number;
}

const created = call<{ readonly instance: number }>({ op: "memoryHold.create" });
const instance = created.instance;
assert.deepEqual(call<MemoryHoldState>({ op: "memoryHold.state", instance }), {
  criticalReleased: false,
  releasing: false,
  releaseFailed: false,
  toldCount: 0,
});
assert.equal(call<boolean>({ op: "memoryHold.toldHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "memoryHold.toldAdd", instance, agentId: "agent-1" });
call<null>({ op: "memoryHold.toldAdd", instance, agentId: "agent-2" });
assert.equal(call<boolean>({ op: "memoryHold.toldHas", instance, agentId: "agent-1" }), true);
assert.deepEqual(call<MemoryHoldState>({ op: "memoryHold.state", instance }), {
  criticalReleased: false,
  releasing: false,
  releaseFailed: false,
  toldCount: 2,
});
call<null>({ op: "memoryHold.setCriticalReleased", instance, value: true });
call<null>({ op: "memoryHold.setReleasing", instance, value: true });
call<null>({ op: "memoryHold.setReleaseFailed", instance, value: true });
assert.deepEqual(call<MemoryHoldState>({ op: "memoryHold.state", instance }), {
  criticalReleased: true,
  releasing: true,
  releaseFailed: true,
  toldCount: 2,
});
call<null>({ op: "memoryHold.setReleasing", instance, value: false });
call<null>({ op: "memoryHold.setReleaseFailed", instance, value: false });
call<null>({ op: "memoryHold.setCriticalReleased", instance, value: false });
call<null>({ op: "memoryHold.toldClear", instance });
assert.deepEqual(call<MemoryHoldState>({ op: "memoryHold.state", instance }), {
  criticalReleased: false,
  releasing: false,
  releaseFailed: false,
  toldCount: 0,
});
assert.equal(call<boolean>({ op: "memoryHold.toldHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "memoryHold.drop", instance });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
