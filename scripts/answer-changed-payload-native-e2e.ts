import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { WorkflowEdge, WorkflowGraph, WorkflowNode, WorkflowNodeKind } from "@openbot/contracts/ipc";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { StoredWorkflowRun, StoredWorkflowStep } from "../src/backend/workflows/workflow-run-store";
import { prepareRunNative } from "../src/backend/workflows/workflow-walk-native";

const createdAt = "2026-01-01T00:00:00.000Z";
const node = (id: string, kind: WorkflowNodeKind, fields: WorkflowNode["fields"] = {}): WorkflowNode => ({
  id,
  kind,
  at: { x: 0, y: 0 },
  fields,
});
const edge = (from: string, to: string): WorkflowEdge => ({ id: `${from}-${to}`, from, to, type: "text" });
const graphWith = (nodes: WorkflowNode[], edges: WorkflowEdge[]): WorkflowGraph => ({ nodes, edges, strokes: [] });
const chain = (fields: WorkflowNode["fields"], kind: WorkflowNodeKind = "agent") =>
  graphWith([node("t", "trigger"), node("a", kind, fields), node("z", "agent")], [edge("t", "a"), edge("a", "z")]);

function step(nodeId: string, kind: WorkflowNodeKind, extra: Partial<StoredWorkflowStep> = {}): StoredWorkflowStep {
  return {
    id: `step-${nodeId}`,
    workflowId: "wf-1",
    runId: "run-1",
    nodeId,
    attempt: 1,
    agentId: null,
    status: "done",
    output: `${nodeId}-out`,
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
    createdAt,
    sequence: nodeId === "t" ? 1 : 2,
    ...extra,
  };
}

const runOf = (graph: WorkflowGraph): StoredWorkflowRun => ({
  id: "run-1",
  workflowId: "wf-1",
  number: 1,
  triggerNodeId: "t",
  fromNodeId: null,
  source: "manual",
  scheduledFor: null,
  graph,
  payload: null,
  status: "done",
  error: null,
  startedAt: createdAt,
  endedAt: null,
});

async function kept(
  current: WorkflowGraph,
  answer: Partial<StoredWorkflowStep>,
  earlier: WorkflowGraph,
  steps: StoredWorkflowStep[] = [],
) {
  const answered = new Map([
    ["t", step("t", "trigger", { settings: {} })],
    ["a", step("a", "agent", answer)],
  ]);
  const { reused } = await runCauseEffect(
    prepareRunNative(current, { triggerNodeId: null, fromNodeId: "z" }, answered, {
      run: () => runOf(earlier),
      steps: () => steps,
      step: () => null,
    }),
  );
  return reused.toSorted();
}

const failedFirst = [step("a", "agent", { id: "step-a-1", status: "failed", attempt: 1 })];
const task = chain({ task: "x" });
const cases = [
  {
    name: "node-removed",
    run: () =>
      kept(graphWith([node("t", "trigger"), node("z", "agent")], [edge("t", "z")]), { settings: { task: "x" } }, task),
    expected: ["t"],
  },
  {
    name: "unchanged",
    run: () => kept(task, { settings: { task: "x" } }, task),
    expected: ["a"],
  },
  {
    name: "task-changed",
    run: () => kept(chain({ task: "y" }), { settings: { task: "x" } }, task),
    expected: ["t"],
  },
  {
    name: "kind-changed",
    run: () => kept(chain({}, "llm"), { settings: {} }, chain({})),
    expected: ["t"],
  },
  {
    name: "input-added",
    run: () =>
      kept(
        graphWith(
          [node("t", "trigger"), node("n", "note"), node("a", "agent", { task: "x" }), node("z", "agent")],
          [edge("t", "a"), edge("n", "a"), edge("a", "z")],
        ),
        { settings: { task: "x" } },
        task,
      ),
    expected: ["t"],
  },
  {
    name: "alone-without-settings",
    run: () => kept(chain({ task: "y" }), { runId: null, settings: null }, task),
    expected: ["a"],
  },
  {
    name: "alone-task-changed",
    run: () => kept(chain({ task: "y" }), { runId: null, settings: { task: "x" } }, task),
    expected: ["t"],
  },
  {
    name: "retry-resolved-settings-only",
    run: () => kept(task, { attempt: 2, settings: { task: "x", model: "m1", effort: "high" } }, task, failedFirst),
    expected: ["a"],
  },
  {
    name: "retry-task-changed",
    run: () => kept(chain({ task: "y" }), { attempt: 2, settings: { task: "x", model: "m1" } }, task, failedFirst),
    expected: ["t"],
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
const directory = join(import.meta.dirname, "..", ".openbot-build", "answer-changed-payload-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} answer-changed-payload-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
