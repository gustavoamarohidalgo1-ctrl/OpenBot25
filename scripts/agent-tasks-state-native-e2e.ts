import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-tasks-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "agentTasks.create" });
const instance = created.instance;
assert.equal(call<string | null>({ op: "agentTasks.progressGet", instance, taskId: "task-1" }), null);
call<null>({ op: "agentTasks.progressSet", instance, taskId: "task-1", detail: "reading files" });
assert.equal(call<string | null>({ op: "agentTasks.progressGet", instance, taskId: "task-1" }), "reading files");
call<null>({ op: "agentTasks.markStopped", instance, taskId: "task-1", turnId: "turn-1", byUser: true });
assert.equal(call<string | null>({ op: "agentTasks.stoppedTurnGet", instance, taskId: "task-1" }), "turn-1");
assert.equal(call<boolean>({ op: "agentTasks.userStopHas", instance, taskId: "task-1" }), true);
assert.equal(call<boolean>({ op: "agentTasks.userStopMatches", instance, taskId: "task-1", turnId: "turn-1" }), true);
call<null>({ op: "agentTasks.turnStarted", instance, taskId: "task-1", turnId: "turn-1" });
assert.equal(call<string | null>({ op: "agentTasks.progressGet", instance, taskId: "task-1" }), null);
assert.equal(call<boolean>({ op: "agentTasks.userStopHas", instance, taskId: "task-1" }), true);
call<null>({ op: "agentTasks.turnStarted", instance, taskId: "task-1", turnId: "turn-2" });
assert.equal(call<boolean>({ op: "agentTasks.userStopHas", instance, taskId: "task-1" }), false);
call<null>({ op: "agentTasks.markStopped", instance, taskId: "task-1", turnId: "turn-2", byUser: false });
assert.equal(call<boolean>({ op: "agentTasks.userStopMatches", instance, taskId: "task-1", turnId: "turn-1" }), false);
assert.equal(call<string | null>({ op: "agentTasks.stoppedTurnGet", instance, taskId: "task-1" }), "turn-2");
call<null>({ op: "agentTasks.forgetTask", instance, taskId: "task-1" });
assert.equal(call<string | null>({ op: "agentTasks.stoppedTurnGet", instance, taskId: "task-1" }), null);
assert.equal(call<boolean>({ op: "agentTasks.reportingHas", instance, taskId: "task-1" }), false);
call<null>({ op: "agentTasks.pendingReportBegin", instance, taskId: "task-1" });
call<null>({ op: "agentTasks.pendingReportBegin", instance, taskId: "task-1" });
assert.equal(call<number | null>({ op: "agentTasks.pendingReportCount", instance, taskId: "task-1" }), 2);
assert.equal(call<boolean>({ op: "agentTasks.reportingHas", instance, taskId: "task-1" }), true);
call<null>({ op: "agentTasks.pendingReportEnd", instance, taskId: "task-1" });
assert.equal(call<number | null>({ op: "agentTasks.pendingReportCount", instance, taskId: "task-1" }), 1);
call<null>({ op: "agentTasks.pendingReportEnd", instance, taskId: "task-1" });
assert.equal(call<number | null>({ op: "agentTasks.pendingReportCount", instance, taskId: "task-1" }), null);
call<null>({ op: "agentTasks.pendingReportEnd", instance, taskId: "task-1" });
call<null>({ op: "agentTasks.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
