import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { WorkflowGitHubEvent, WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import { nativeInlineAdapter, nativeLibrary, requireNative } from "../native-request";
import { EXTERNAL_EVENT_END, EXTERNAL_EVENT_START } from "../webhook-trigger";
import type { GitHubEventFacts } from "./github-matching-types";

const frame = nativeInlineAdapter("workflows/github-frame", "openbot_native_github_frame_v1");
const { select } = nativeLibrary("workflows/github-matching");

export const githubEventFactsNative = (name: string, body: unknown, bot: string | null): GitHubEventFacts | null =>
  JSON.parse(requireNative(select("text", { op: "facts", name, body, bot })) || "null");

export const githubFilterRefusesNative = (node: WorkflowNode, facts: GitHubEventFacts) =>
  requireNative(select("boolean", { op: "githubFilterRefuses", node, facts }));

export const githubTriggerMatchesNative = (node: WorkflowNode, facts: GitHubEventFacts) =>
  requireNative(select("boolean", { op: "githubTriggerMatches", node, facts }));

export const githubTriggerRepositoriesNative = (node: WorkflowNode) =>
  requireNative(select("strings", { op: "triggerRepositories", node }));

export const workflowGitHubPayloadNative = (
  nodeId: string,
  deliveryId: string,
  event: WorkflowGitHubEvent,
  { repository, actor, data }: GitHubEventFacts,
  receivedAt: string,
) =>
  frame.required.githubFramedAllNative({
    nodeId,
    deliveryId,
    event,
    repository,
    actor,
    data,
    receivedAt,
    start: EXTERNAL_EVENT_START,
    end: EXTERNAL_EVENT_END,
    limit: INPUT_LIMITS.workflowWebhookPayload,
  });

export function withoutStaleGitHubRepositoriesNative(graph: WorkflowGraph): WorkflowGraph {
  const text = requireNative(select("text", { op: "withoutStaleGitHubRepositories", graph }));
  return text ? JSON.parse(text) : graph;
}
