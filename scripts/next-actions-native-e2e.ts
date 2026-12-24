import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { WorkflowEdge, WorkflowGraph, WorkflowNode, WorkflowNodeKind } from "@openbot/contracts/ipc";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { StoredWorkflowStep } from "../src/backend/workflows/workflow-run-store";
import { planRunNative } from "../src/backend/workflows/workflow-walk-native";

const node = (id: string, kind: WorkflowNodeKind): WorkflowNode => ({ id, kind, at: { x: 0, y: 0 }, fields: {} });
const edge = (from: string, to: string): WorkflowEdge => ({ id: `${from}-${to}`, from, to, type: "text" });
const chain: WorkflowGraph = {
  nodes: [node("t", "trigger"), node("a", "agent"), node("b", "agent")],
  edges: [edge("t", "a"), edge("a", "b")],
  strokes: [],
};

function step(
  nodeId: string,
  kind: WorkflowNodeKind,
  status: StoredWorkflowStep["status"],
  sequence: number,
): StoredWorkflowStep {
  return {
    id: `step-${nodeId}`,
    workflowId: "wf-1",
    runId: "run-1",
    nodeId,
    attempt: 1,
    agentId: null,
    status,
    output: status === "done" ? `${nodeId}-out` : null,
    branch: null,
    error: null,
    startedAt: null,
    endedAt: null,
    kind,
    input: "",
    settings: null,
    sources: null,
    deliveryId: null,
    turnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    sequence,
  };
}

async function next(...steps: StoredWorkflowStep[]) {
  const plan = await runCauseEffect(
    planRunNative(
      { id: "run-1", graph: chain, status: "running", triggerNodeId: "t", fromNodeId: null },
      new Map(steps.map((entry) => [entry.nodeId, entry])),
    ),
  );
  if (!("actions" in plan)) return plan;
  return plan.actions.map((action) =>
    action.status === "running" ? { run: action.nodeId, inputs: action.inputs } : { skip: action.nodeId },
  );
}

const trigger = step("t", "trigger", "done", 1);
const cases = [
  { name: "next-actions-first-node", run: () => next(), expected: [{ run: "t", inputs: [] }] },
  { name: "next-actions-chain", run: () => next(trigger), expected: [{ run: "a", inputs: ["t-out"] }] },
  {
    name: "next-actions-open-step",
    run: () => next(trigger, step("a", "agent", "running", 2)),
    expected: { status: "running", stepKinds: ["trigger", "agent"] },
  },
  {
    name: "next-actions-after-answer",
    run: () => next(trigger, step("a", "agent", "done", 2)),
    expected: [{ run: "b", inputs: ["a-out"] }],
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = await run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "next-actions-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} next-actions-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
