import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import {
  isWorkflowGraph,
  WORKFLOW_RUNTIME_FIELDS,
  type WorkflowGraph,
  type WorkflowNode,
  type WorkflowRunStatus,
  type WorkflowStepSource,
} from "@openbot/contracts/ipc";
import { Effect } from "effect";
import type { StoredWorkflowStep } from "../src/backend/workflows/workflow-run-store";
import { planRunNative, walk, walkSteps } from "../src/backend/workflows/workflow-walk-native";

type Steps = ReadonlyMap<string, StoredWorkflowStep>;
const nextActions = (graph: WorkflowGraph, scope: ReadonlySet<string>, latest: Steps) =>
  walk<object[]>("nextActions", { graph, scope: [...scope], latest: walkSteps(latest) });
const stepRecord = (graph: WorkflowGraph, node: WorkflowNode, latest: Steps) =>
  walk<{ sources: WorkflowStepSource[] }>("stepRecord", {
    graph,
    node,
    latest: walkSteps(latest),
    fieldNames: WORKFLOW_RUNTIME_FIELDS,
  });
const endedWithoutAnswer = (graph: WorkflowGraph, nodeId: string, latest: Steps) =>
  walk<boolean>("endedWithoutAnswer", { graph, nodeId, latest: walkSteps(latest) });
const endedWithoutAnswers = (graph: WorkflowGraph, latest: Steps) =>
  walk<string[]>("endedWithoutAnswers", { graph, latest: walkSteps(latest) });

function node(id: string, kind: WorkflowNode["kind"] = "agent"): WorkflowNode {
  return { id, kind, at: { x: 0, y: 0 }, fields: {} };
}

function step(
  nodeId: string,
  status: StoredWorkflowStep["status"],
  fields: Partial<StoredWorkflowStep> = {},
): StoredWorkflowStep {
  return {
    id: `step-${nodeId}`,
    nodeId,
    kind: "agent",
    status,
    workflowId: "workflow",
    runId: "run",
    attempt: 1,
    agentId: null,
    output: null,
    branch: null,
    error: null,
    startedAt: null,
    endedAt: null,
    input: "",
    settings: {},
    sources: [],
    deliveryId: null,
    turnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    sequence: 1,
    ...fields,
  };
}

function latest(...steps: StoredWorkflowStep[]) {
  return new Map(steps.map((item) => [item.nodeId, item]));
}

const passed: string[] = [];

function expectResult(name: string, actual: unknown, expected: unknown) {
  assert.deepStrictEqual(actual, expected, name);
  passed.push(name);
}

const graph: WorkflowGraph = {
  nodes: [node("entry", "trigger"), node("other", "trigger"), node("gate", "condition"), node("yes"), node("no")],
  edges: [
    { id: "start", from: "entry", to: "gate", type: "text" },
    { id: "take", from: "gate", to: "yes", type: "text", branch: "yes" },
    { id: "leave", from: "gate", to: "no", type: "text", branch: "no" },
  ],
  strokes: [],
};
const run = { id: "run", graph, triggerNodeId: "entry", fromNodeId: null, status: "running" } as const;
const entry = step("entry", "done", { kind: "trigger", output: "begin" });
const gate = step("gate", "done", { kind: "condition", sequence: 3, branch: "yes", output: "accepted" });
const stale = step("yes", "failed", { attempt: 2, sequence: 2 });
const branches = latest(entry, gate, stale);

expectResult("Only the selected trigger starts", await Effect.runPromise(planRunNative(run, latest())), {
  actions: [{ nodeId: "entry", requestId: "run:entry:1", status: "running", inputs: [], sources: [] }],
});
expectResult(
  "A new condition answer starts the next attempt and skips the other branch",
  await Effect.runPromise(planRunNative(run, branches)),
  {
    actions: [
      {
        nodeId: "yes",
        requestId: "run:yes:3",
        status: "running",
        inputs: ["accepted"],
        sources: [{ from: "gate", type: "text", stepId: "step-gate", attachmentId: null }],
      },
      { nodeId: "no", requestId: "run:no:1", status: "skipped" },
    ],
  },
);
expectResult(
  "The separate action operation retains its response",
  await Effect.runPromise(nextActions(graph, new Set(["entry", "gate", "yes", "no"]), branches)),
  [
    { nodeId: "yes", action: "run", inputs: ["accepted"] },
    { nodeId: "no", action: "skip" },
  ],
);
expectResult(
  "Starting at a node reuses its answered parent",
  await Effect.runPromise(planRunNative({ ...run, triggerNodeId: null, fromNodeId: "yes" }, latest(gate))),
  {
    actions: [
      {
        nodeId: "yes",
        requestId: "run:yes:1",
        status: "running",
        inputs: ["accepted"],
        sources: [{ from: "gate", type: "text", stepId: "step-gate", attachmentId: null }],
      },
    ],
  },
);
expectResult(
  "Stopping suppresses pending actions",
  await Effect.runPromise(planRunNative({ ...run, status: "stopping" }, branches)),
  {
    status: "stopped",
    stepKinds: ["trigger", "condition", "agent"],
  },
);

const fileId = "a".repeat(INPUT_LIMITS.workflowNodeText);
const fileGraph: WorkflowGraph = {
  nodes: [{ ...node("asset", "asset"), fields: { fileId } }, node("reader")],
  edges: [{ id: "file", from: "asset", to: "reader", type: "file" }],
  strokes: [],
};
assert.ok(isWorkflowGraph(fileGraph));
expectResult(
  "An asset keeps a file ID at the node field limit",
  await Effect.runPromise(
    planRunNative({ ...run, graph: fileGraph, triggerNodeId: null }, latest(step("asset", "done", { kind: "asset" }))),
  ),
  {
    actions: [
      {
        nodeId: "reader",
        requestId: "run:reader:1",
        status: "running",
        inputs: [],
        sources: [{ from: "asset", type: "file", stepId: "step-asset", attachmentId: fileId }],
      },
    ],
  },
);

const join = node("join");
const joined: WorkflowGraph = {
  nodes: [node("text"), node("image", "image"), node("failed"), node("skipped"), join],
  edges: [
    { id: "text", from: "text", to: "join", type: "text" },
    { id: "image", from: "image", to: "join", type: "image" },
    { id: "fail", from: "failed", to: "skipped", type: "text" },
    { id: "skip", from: "skipped", to: "join", type: "text" },
  ],
  strokes: [],
};
const joinedSteps = latest(
  step("text", "done", { output: "report" }),
  step("image", "done", { kind: "image", output: "attachment" }),
  step("failed", "failed", { error: "No input" }),
  step("skipped", "skipped", { sequence: 2 }),
);
const sources = [
  { from: "text", type: "text", stepId: "step-text", attachmentId: null },
  { from: "image", type: "image", stepId: "step-image", attachmentId: "attachment" },
];
expectResult(
  "A join retains text, attachments and the upstream error",
  await Effect.runPromise(planRunNative({ ...run, graph: joined, triggerNodeId: null }, joinedSteps)),
  {
    actions: [
      {
        nodeId: "join",
        requestId: "run:join:1",
        status: "running",
        inputs: ["report", "No answer: a step before this one failed. Error: No input"],
        sources,
      },
    ],
  },
);
expectResult(
  "The individual step operation keeps the same sources",
  (await Effect.runPromise(stepRecord(joined, join, joinedSteps))).sources,
  sources,
);

async function expectStatus(
  label: string,
  status: WorkflowRunStatus,
  steps: StoredWorkflowStep[],
  expected: WorkflowRunStatus,
  kinds: WorkflowNode["kind"][],
) {
  const independent: WorkflowGraph = {
    nodes: steps.map((item) => node(item.nodeId, item.kind)),
    edges: [],
    strokes: [],
  };
  const result = await Effect.runPromise(
    planRunNative({ ...run, status, graph: independent, triggerNodeId: null }, latest(...steps)),
  );
  expectResult(label, result, { status: expected, stepKinds: kinds });
}

const waiting = step("waiting", "approval", { kind: "approval" });
const active = step("working", "running");
const failed = step("failed", "failed");
const stopped = step("stopped", "stopped", { kind: "llm" });
const skipped = step("skipped", "skipped");
await expectStatus("Running takes priority over approval", "approval", [waiting, active], "running", [
  "approval",
  "agent",
]);
await expectStatus("Approval waits after a failure", "running", [failed, waiting], "approval", ["agent", "approval"]);
await expectStatus("Stopping waits for approval", "stopping", [waiting], "stopping", ["approval"]);
await expectStatus("Stopping waits for running steps", "stopping", [active], "stopping", ["agent"]);
await expectStatus("Failure takes priority over stopped steps", "running", [stopped, failed], "failed", [
  "llm",
  "agent",
]);
await expectStatus("A stopped step ends its run", "running", [stopped, skipped], "stopped", ["llm"]);
await expectStatus(
  "Completion preserves repeated kinds and excludes skipped steps",
  "running",
  [step("a", "done"), skipped, step("b", "done")],
  "done",
  ["agent", "agent"],
);
await expectStatus("An empty run ends", "running", [], "done", []);

const loop: WorkflowGraph = {
  nodes: [
    node("root"),
    node("before"),
    node("failed"),
    node("middle"),
    node("after"),
    node("done"),
    node("safe"),
    node("stopped", "llm"),
    node("tail"),
  ],
  edges: [
    { id: "entry", from: "root", to: "before", type: "text" },
    { id: "forward", from: "before", to: "failed", type: "text" },
    { id: "back", from: "failed", to: "before", type: "text" },
    { id: "middle", from: "failed", to: "middle", type: "text" },
    { id: "after", from: "middle", to: "after", type: "text" },
    { id: "success", from: "after", to: "done", type: "text" },
    { id: "safe", from: "done", to: "safe", type: "text" },
    { id: "tail", from: "stopped", to: "tail", type: "text" },
  ],
  strokes: [],
};
const loopSteps = latest(
  stopped,
  failed,
  step("before", "skipped"),
  step("middle", "skipped"),
  step("after", "skipped"),
  step("done", "done"),
  step("safe", "skipped"),
  step("tail", "skipped"),
);
const gaps = new Set(await Effect.runPromise(endedWithoutAnswers(loop, loopSteps)));
expectResult(
  "Failure passes through skipped nodes only, in graph order",
  [...gaps],
  ["failed", "middle", "after", "stopped", "tail"],
);
for (const item of loop.nodes) {
  expectResult(
    `The individual answer result agrees for ${item.id}`,
    await Effect.runPromise(endedWithoutAnswer(loop, item.id, loopSteps)),
    gaps.has(item.id),
  );
}
expectResult(
  "Skipping an inactive branch leaves no failure",
  [...(await Effect.runPromise(endedWithoutAnswers(graph, latest(entry, gate, step("no", "skipped")))))],
  [],
);

const directory = resolve(import.meta.dirname, "..", ".openbot-build", "workflow-planning-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(resolve(directory, "report.json"), `${JSON.stringify({ count: passed.length, passed }, null, 2)}\n`);
