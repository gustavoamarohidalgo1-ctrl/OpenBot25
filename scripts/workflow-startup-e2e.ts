import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { readableAnswerInputs, stepAnswer, templateValues } from "../src/backend/workflows/workflow-answers";
import type { StoredWorkflowRun, StoredWorkflowStep } from "../src/backend/workflows/workflow-run-store";
import { prepareRunNative, prepareStepNative } from "../src/backend/workflows/workflow-walk-native";

const at = { x: 0, y: 0 };
const ask: WorkflowNode = {
  id: "ask",
  kind: "agent",
  at,
  fields: { task: "Extract facts", answer: "name: text; items: list; ready: yes/no; rate: number; missing?: text" },
};
const review: WorkflowNode = { id: "review", kind: "llm", at, fields: { prompt: "Review", answer: "name: text" } };
const end: WorkflowNode = { id: "end", kind: "output", at, fields: {} };
const graph: WorkflowGraph = {
  nodes: [ask, review, end],
  edges: [
    { id: "first", from: ask.id, to: end.id, type: "text" },
    { id: "second", from: review.id, to: end.id, type: "text" },
  ],
  strokes: [],
};
const previous: StoredWorkflowRun = {
  id: "previous",
  workflowId: "workflow",
  number: 1,
  triggerNodeId: null,
  fromNodeId: null,
  source: "manual",
  status: "done",
  error: null,
  startedAt: "2026-01-01T00:00:00Z",
  endedAt: "2026-01-01T00:00:30Z",
  scheduledFor: null,
  payload: null,
  graph,
};
const answer = { name: 'A "quote" 🌱', items: ["one", "two"], ready: false, rate: 1e-7 };
const raw = JSON.stringify(answer);
const first: StoredWorkflowStep = {
  id: "step-a",
  workflowId: previous.workflowId,
  runId: previous.id,
  nodeId: ask.id,
  attempt: 2,
  kind: ask.kind,
  input: "",
  output: raw,
  branch: null,
  error: null,
  status: "done",
  agentId: "agent",
  deliveryId: null,
  turnId: null,
  settings: ask.fields,
  sources: [],
  createdAt: previous.startedAt,
  startedAt: previous.startedAt,
  endedAt: previous.endedAt,
  sequence: 2,
};
const second: StoredWorkflowStep = {
  ...first,
  id: "step-b",
  nodeId: review.id,
  kind: review.kind,
  attempt: 1,
  output: '{"name":"earlier"}',
  settings: review.fields,
  sequence: 1,
};
function latest(...steps: StoredWorkflowStep[]) {
  return new Map(steps.map((step) => [step.nodeId, step]));
}
const known = latest(first, second);
const fromEnd = { triggerNodeId: null, fromNodeId: end.id };
const oldGraph: WorkflowGraph = {
  ...graph,
  nodes: [{ ...ask, fields: { ...ask.fields, task: "Earlier task" } }, review, end],
};
const stopped: StoredWorkflowStep = { ...first, id: "stop", status: "stopped", attempt: 1, output: null };
const history = (attempts: StoredWorkflowStep[], graph: WorkflowGraph = oldGraph) => ({
  run: (id: string) => (id === previous.id ? { ...previous, graph } : null),
  steps: () => attempts,
  step: (id: string) => attempts.find((step) => step.id === id) ?? null,
});

const reused = await Effect.runPromise(prepareRunNative(graph, fromEnd, known, history([stopped, first, second])));
assert.deepEqual([...reused.reused], ["ask", "review"]);
assert.equal(reused.unsupported, false);
const changed = await Effect.runPromise(prepareRunNative(graph, fromEnd, known, history([first, second])));
assert.deepEqual([...changed.reused], ["review"]);

const chain: WorkflowGraph = {
  ...graph,
  edges: [
    { id: "input", from: "ask", to: "review", type: "text" },
    { id: "out", from: "review", to: "end", type: "text" },
  ],
};
const older = { ...first, id: "older", output: "old" };
const used = {
  ...second,
  sources: [{ from: ask.id, type: "text", stepId: older.id, attachmentId: null }],
} satisfies StoredWorkflowStep;
const stale = await Effect.runPromise(
  prepareRunNative(chain, fromEnd, latest(first, used), history([older, first, used], chain)),
);
assert.deepEqual([...stale.reused], ["ask"]);
const blockedGraph = { ...graph, nodes: [...graph.nodes, { ...end, id: "file", fields: { target: "file" } }] };
const inactive = await Effect.runPromise(prepareRunNative(blockedGraph, fromEnd, known, history([], graph)));
assert.equal(inactive.unsupported, false);
const whole = await Effect.runPromise(
  prepareRunNative(blockedGraph, { ...fromEnd, fromNodeId: null }, known, history([], graph)),
);
assert.equal(whole.unsupported, true);
const blocked = await Effect.runPromise(prepareStepNative(graph, end, known, latest(stopped)));
assert.equal(blocked, null);
const single = await Effect.runPromise(prepareStepNative(graph, end, known, known));
assert.deepEqual(single?.inputs, [raw, second.output]);
assert.deepEqual(
  single?.sources.map((item) => item.stepId),
  [first.id, second.id],
);
const repeat = await Effect.runPromise(prepareStepNative(graph, end, known, null));
assert.equal(repeat?.inputs, null);
const agent = { ...end, kind: ask.kind };
const agentRetry = await Effect.runPromise(prepareStepNative(graph, agent, known, null));
assert.deepEqual(agentRetry?.inputs, single?.inputs);

assert.deepEqual(stepAnswer(graph, end.id, known), answer);
const model = templateValues(graph, end.id, known);
assert.deepEqual(
  [...model],
  [
    ["name", JSON.stringify(answer.name)],
    ["items", JSON.stringify(answer.items)],
    ["ready", "no"],
    ["rate", "1e-7"],
    ["missing", ""],
  ],
);
assert.equal(templateValues(graph, end.id, known, "person").get("items"), "one, two");
assert.equal(templateValues(graph, end.id, known, "lines").get("items"), "one\ntwo");
assert.equal(templateValues(graph, end.id, latest(stopped, second), "person").get("name"), "earlier");
const readable = readableAnswerInputs(graph, end.id, known, ["prefix", `  ${raw} `]);
assert.deepEqual(readable, ["prefix", `name: ${answer.name}\nitems: one, two\nready: no\nrate: 1e-7`]);

const out = join(import.meta.dirname, "..", ".openbot-build", "workflow-startup-e2e");
mkdirSync(out, { recursive: true });
const report = {
  reused: [...reused.reused],
  changed: [...changed.reused],
  stale: [...stale.reused],
  single,
  values: [...model],
  readable,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
