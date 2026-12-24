import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "user-browsing-log-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface Step {
  readonly at: number;
  readonly kind: string;
  readonly host: string;
  readonly path: string;
}

const created = call<{ readonly instance: number }>({ op: "userBrowsingLog.create" });
const instance = created.instance;
const firstStep: Step = { at: 1, kind: "page", host: "example.com", path: "/" };
const secondStep: Step = { at: 2, kind: "click", host: "example.com", path: "/next" };
assert.equal(call<Step[] | null>({ op: "userBrowsingLog.stepsGet", instance, agentId: "agent-1" }), null);
call<null>({ op: "userBrowsingLog.stepsSet", instance, agentId: "agent-1", steps: [firstStep] });
assert.deepEqual(call<Step[] | null>({ op: "userBrowsingLog.stepsGet", instance, agentId: "agent-1" }), [firstStep]);
call<null>({ op: "userBrowsingLog.stepsSet", instance, agentId: "agent-2", steps: [] });
assert.deepEqual(call<Array<[string, Step[]]>>({ op: "userBrowsingLog.entries", instance }), [
  ["agent-1", [firstStep]],
  ["agent-2", []],
]);
call<null>({ op: "userBrowsingLog.stepsSet", instance, agentId: "agent-1", steps: [firstStep, secondStep] });
assert.deepEqual(call<Array<[string, Step[]]>>({ op: "userBrowsingLog.entries", instance }), [
  ["agent-1", [firstStep, secondStep]],
  ["agent-2", []],
]);
assert.equal(call<boolean>({ op: "userBrowsingLog.stepsDelete", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "userBrowsingLog.stepsDelete", instance, agentId: "agent-1" }), false);
assert.equal(call<Step[] | null>({ op: "userBrowsingLog.stepsGet", instance, agentId: "agent-1" }), null);
call<null>({ op: "userBrowsingLog.stepsClear", instance });
assert.deepEqual(call<Array<[string, Step[]]>>({ op: "userBrowsingLog.entries", instance }), []);
call<null>({ op: "userBrowsingLog.drop", instance });
const report = { ok: true, cases: 8 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
