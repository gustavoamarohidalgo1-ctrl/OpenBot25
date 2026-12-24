import { WORKFLOW_RUNTIME_FIELDS, WORKFLOW_VIDEO_VOICES, workflowAnswerSources } from "@openbot/contracts/ipc";
import type * as ipc from "@openbot/contracts/ipc";
import { redactText } from "@openbot/logging";
import { nativeTranslation } from "../native-translation";
import type { StoredWorkflowRun, StoredWorkflowStep, WorkflowRunStore } from "./workflow-run-store";
import type { MediaPictureRole, RunStart } from "./workflow-walk";

type Steps = ReadonlyMap<string, StoredWorkflowStep>;
type PlannedStep = { nodeId: string; requestId: string } & (
  | { status: "skipped" }
  | { status: "running"; inputs: string[]; sources: ipc.WorkflowStepSource[] }
);
type RunPlan = { actions: PlannedStep[] } | { status: ipc.WorkflowRunStatus; stepKinds: ipc.WorkflowNodeKind[] };

const { callNativeOnly } = nativeTranslation(
  "workflows",
  "workflow walk",
  "runs the walk",
  "workflow walk",
  "workflow-walk",
);

export const walk = <T>(method: string, params: object) =>
  callNativeOnly(method, params, (value): T => JSON.parse(JSON.stringify(value)));

export const walkSteps = (steps: Steps) =>
  Array.from(steps.values(), (step) => ({
    ...step,
    input: undefined,
    errorClean: redactText(step.error?.trim() ?? ""),
  }));

export const planRunNative = (
  { id, graph, status, ...start }: Pick<StoredWorkflowRun, "id" | "graph" | "status" | keyof RunStart>,
  latest: Steps,
) => walk<RunPlan>("planRun", { runId: id, graph, status, start, latest: walkSteps(latest) });

export function prepareRunNative(
  graph: ipc.WorkflowGraph,
  start: RunStart,
  earlier: Steps,
  runs: Pick<WorkflowRunStore, "run" | "steps" | "step">,
) {
  const answered = start.fromNodeId === null ? [] : walkSteps(earlier);
  const history = [...new Set(answered.map((step) => step.runId))].flatMap((id) => {
    const run = id && runs.run(id);
    if (!run) return [];
    const attempts = runs.steps(id).map(({ nodeId, attempt, status }) => ({ nodeId, attempt, status }));
    return [{ id, graph: run.graph, attempts }];
  });
  const olderIds = answered.flatMap((step) => step.sources?.flatMap(({ stepId }) => stepId ?? []) ?? []);
  const olderSteps = Object.fromEntries(olderIds.map((id) => [id, runs.step(id) ?? null]));
  return walk<{ unsupported: boolean; reused: string[] }>("prepareRun", {
    graph,
    start,
    answered,
    olderSteps,
    history,
    fieldNames: WORKFLOW_RUNTIME_FIELDS,
  });
}

export const prepareStepNative = (
  graph: ipc.WorkflowGraph,
  node: ipc.WorkflowNode,
  latest: Steps,
  settled: Steps | null,
) =>
  walk<{ inputs: string[] | null; sources: ipc.WorkflowStepSource[] } | null>("prepareStep", {
    graph,
    node,
    latest: walkSteps(latest),
    settled: settled && Object.fromEntries(Array.from(settled, ([id, step]) => [id, step.status])),
    answerSources: workflowAnswerSources(graph, node.id).map((source) => source.node.id),
  });

export const mediaVoiceNative = (fields: ipc.WorkflowFields, kind: ipc.WorkflowMediaKind, model: object) =>
  walk<string | null>("mediaVoice", { fields, kind, model, voiceIds: WORKFLOW_VIDEO_VOICES.map((voice) => voice.id) });

export const mediaInputTextNative = (
  provider: ipc.WorkflowMediaProvider,
  kind: ipc.WorkflowMediaKind,
  images: readonly { role: MediaPictureRole; path: string }[],
  voice: string | null,
) => walk<string>("mediaInputText", { provider, kind, images, voice });
