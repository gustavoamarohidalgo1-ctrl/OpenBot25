import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { continuationPlan, leavesWorkUndone, PlanContinuation, waitsForUser } from "../src/backend/agent/plan-continuation";

const out = join(import.meta.dirname, "..", ".openbot-build", "backend-bridge-plan-continuation-e2e");
mkdirSync(out, { recursive: true });

const plan = {
  explanation: "Plan",
  steps: [{ id: "s1", text: "Step one", status: "pending" as const }],
};
const cases: string[] = [];

assert.equal(waitsForUser("What should I do next?"), true);
assert.equal(waitsForUser("Shall I continue?"), false);
cases.push("waitsForUser");
assert.equal(leavesWorkUndone("I will fix it tomorrow."), true);
assert.equal(leavesWorkUndone("The tests pass now."), false);
cases.push("leavesWorkUndone");
assert.deepEqual(continuationPlan(null, "cleared"), { explanation: null, steps: [] });
cases.push("continuationPlan");

const planned = new PlanContinuation({ limit: 3 });
const planBase = {
  agentId: "agent-a",
  taskId: null,
  deliveryIds: ["d1"],
  plan,
  earlierPlan: null,
  answer: "Done.",
  worked: true,
  evidence: [],
};
assert.deepEqual(planned.consider({ ...planBase, finishCheck: "no" }), {
  kind: "plan",
  current: 1,
  limit: 3,
  last: false,
});
assert.deepEqual(planned.consider({ ...planBase, answer: "Done again.", finishCheck: "no" }), {
  kind: "plan",
  current: 2,
  limit: 3,
  last: false,
});
assert.match(planned.claim("agent-a", null, "d1", false) ?? "", /Step one/u);
assert.equal(planned.afterFinishCheck("agent-a", null, "not a check"), null);
cases.push("plan-sequence");

const checked = new PlanContinuation({ limit: 3 });
const checkBase = {
  agentId: "agent-b",
  taskId: null,
  deliveryIds: ["d2"],
  plan: null,
  earlierPlan: null,
  answer: "Done.",
  worked: true,
  evidence: [],
};
assert.deepEqual(checked.consider({ ...checkBase, finishCheck: "allowed" }), {
  kind: "check",
  continuations: 0,
  earlierGaps: [],
});
assert.equal(checked.waitsForCheck("agent-b", null), true);
assert.deepEqual(checked.afterFinishCheck("agent-b", null, "gap one"), {
  kind: "finishCheck",
  current: 1,
  limit: 3,
  last: false,
});
assert.deepEqual(
  checked.consider({ ...checkBase, deliveryIds: ["d2"], answer: "Done.", worked: false, finishCheck: "allowed" }),
  { kind: "check", continuations: 1, earlierGaps: ["gap one"] },
);
assert.deepEqual(checked.afterFinishCheck("agent-b", null, "gap two"), { kind: "limitReached" });
assert.equal(checked.waitsForCheck("agent-b", null), false);
cases.push("check-sequence");

const failed = new PlanContinuation({ limit: 2 });
assert.deepEqual(failed.afterFailedCompaction(configFailure("agent-c", "d3", plan)), {
  kind: "compaction",
  current: 1,
  limit: 1,
  last: true,
});
assert.match(failed.claim("agent-c", null, "d3", false) ?? "", /context was compacted/u);
assert.deepEqual(failed.afterProviderExit(configFailure("agent-c", "d3", plan)), null);
cases.push("failure-sequence");

const exited = new PlanContinuation({ limit: 2 });
assert.deepEqual(exited.afterProviderExit(configFailure("agent-d", "d4", null)), {
  kind: "providerExit",
  current: 1,
  limit: 1,
  last: true,
});
assert.match(exited.claim("agent-d", null, "d4", false) ?? "", /stopped before you finished/u);
cases.push("provider-exit-sequence");

const origin = new PlanContinuation({ limit: 2 });
const originBase = { ...planBase, agentId: "agent-o", deliveryIds: ["d5"], origin: "source-1" };
assert.deepEqual(origin.consider({ ...originBase, finishCheck: "no" }), {
  kind: "plan",
  current: 1,
  limit: 2,
  last: false,
});
origin.cancel("agent-o", null);
assert.deepEqual(origin.consider({ ...originBase, deliveryIds: ["d6"], finishCheck: "no" }), {
  kind: "plan",
  current: 2,
  limit: 2,
  last: true,
});
cases.push("origin-count");

cases.push("earlier-plan");

origin.dispose();
assert.equal(origin.limit, 2);
assert.equal(origin.waitsForCheck("agent-o", null), false);
cases.push("dispose");

writeFileSync(join(out, "report.json"), `${JSON.stringify({ ok: true, cases }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: true, cases })}\n`);

function configFailure(agentId: string, deliveryId: string, earlierPlan: typeof plan | null) {
  return { agentId, taskId: null, deliveryIds: [deliveryId], plan: earlierPlan, earlierPlan: null };
}
