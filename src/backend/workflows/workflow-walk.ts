import type { WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import { operations } from "./workflow-walk-text-native";

export type {
  MediaImageRole,
  MediaInput,
  MediaPictureRole,
  RunStart,
} from "./workflow-walk-types";

export const feedsWorkingStep = ({ nodes, edges }: WorkflowGraph, nodeId: string) =>
  operations.feedsWorkingStepNative({
    nodes: nodes.map(({ id, kind }) => ({ id, kind })),
    textEdges: edges.filter(({ type }) => type === "text"),
    nodeId,
  });

export function fieldText({ fields }: WorkflowNode, name: string): string {
  const value = fields[name];
  return operations.fieldTextNative(typeof value === "string" ? value : null);
}
