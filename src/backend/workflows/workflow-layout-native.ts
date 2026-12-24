// biome-ignore-all format assist/source/organizeImports: compact token layout
import {
  WORKFLOW_RUNTIME_FIELDS,
  WORKFLOW_STEP_NAME_FIELD,
  type WorkflowGraph,
  type WorkflowRunDetail,
  type WorkflowRunPage,
} from "@openbot/contracts/ipc";
import type {SavedSettings} from "./workflow-tools-types";import type { NativeRecord } from "../native-protocol-types";import { nativeInlineAdapter } from "../native-request";const callNative = nativeInlineAdapter ("workflows/workflow-layout", "openbot_native_workflow_layout_v1") ;export const operations = callNative.api ;export const newAnswerProblemsNative = (fields : NativeRecord <"NewAnswerProblemsInput">) : string |undefined => callNative .api .newAnswerProblems ([...fields .beforeProblems ] , [...fields .appliedProblems ] , fields .ids .map (([name , id ] ) => [name , id ] ) , ) ;
export const toolGraphNative = ({ nodes, edges }: WorkflowGraph, layout: boolean) =>
  callNative.shape(
    { op: "toolGraph", nodes, edges, layout, nameKey: WORKFLOW_STEP_NAME_FIELD, runtimeFields: WORKFLOW_RUNTIME_FIELDS },
    { nodes: "array", edges: "array" },
  );
export const toolHistoryNative = (
  nodes: WorkflowGraph["nodes"],
  data: { detail: WorkflowRunDetail } | { page: Pick<WorkflowRunPage, "runs" | "soloSteps"> },
  saved: SavedSettings,
) => callNative.select("record", {
  op: "toolHistory", nodes, nameKey: WORKFLOW_STEP_NAME_FIELD, ...data, saved: Object.fromEntries(saved),
});
