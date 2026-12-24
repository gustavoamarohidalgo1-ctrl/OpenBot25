import * as contract from "@openbot/contracts/ipc";
import { createNativeRequest, nativeDocument, requireNative } from "../native-request";
import type { WorkflowMemberAccess } from "./workflow-access-types";

export type { WorkflowMemberAccess } from "./workflow-access-types";

const access = createNativeRequest("openbot_workflow_access", "utf8_growing");
const builders = createNativeRequest("openbot_workflow_access_builders", "utf8_growing");
const DISPLAY_KEYS = [...Object.values(contract.WORKFLOW_GROUP_FIELDS), contract.WORKFLOW_STEP_NAME_FIELD];

const buildEntries = (request: object) =>
  requireNative(nativeDocument<Array<[string, string]>>("array", builders.select("text", request)));

const placeOutputs = ({ nodes }: contract.WorkflowGraph) => buildEntries({ op: "placeOutputs", nodes });

const adminNodes = ({ nodes }: contract.WorkflowGraph) =>
  buildEntries({
    op: "adminNodes",
    entries: nodes.map((node) => ({ ...node, needsAdmin: contract.workflowNeedsAdmin(node) })),
    displayKeys: DISPLAY_KEYS,
  });

export const workflowChangeNeedsAdmin = (before: contract.WorkflowGraph, after: contract.WorkflowGraph): boolean =>
  [placeOutputs, adminNodes].some((entriesOf) =>
    requireNative(
      access.select("boolean", { op: "changed", before: entriesOf(before), after: entriesOf(after) }, "changed"),
    ),
  );

export function memberSeesWorkflow(
  member: WorkflowMemberAccess,
  graph: contract.WorkflowGraph,
  knownAgentIds: ReadonlySet<string>,
): boolean {
  const entries = contract
    .graphAgentIds(graph)
    .map((agentId) => ({ levelNone: member.agentLevel(agentId) === "none", known: knownAgentIds.has(agentId) }));
  return requireNative(access.select("boolean", { op: "sees", admin: member.admin, entries }, "sees"));
}

export function memberCanUseWorkflow(
  member: WorkflowMemberAccess,
  graph: contract.WorkflowGraph,
  level: Exclude<contract.AgentAccessLevel, "none">,
): boolean {
  const entries = contract
    .graphAgentIds(graph)
    .map((agentId) => ({ rank: contract.agentAccessRank(member.agentLevel(agentId)) }));
  const requiredRank = contract.agentAccessRank(level);
  return requireNative(access.select("boolean", { op: "canUse", requiredRank, entries }, "canUse"));
}
