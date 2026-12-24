import { nativeDocument, nativeStringFilter, requireNative } from "./native-request";
import type { FlowEdge } from "./routine-flow-graph-native-types";
import type { RoutineFlowConnectProblem } from "./routine-flows/routine-flow-graph-types";

const flowGraph = nativeStringFilter("openbot_native_routine_flow_graph_v1");

export const callFlowGraph = <T>(request: object) =>
  requireNative(nativeDocument<T>("object", flowGraph(JSON.stringify(request))));

export const routineFlowDepthsNative = (ownerAgentId: string, links: readonly FlowEdge[]) =>
  new Map(callFlowGraph<{ depths: Array<[string, number]> }>({ op: "depths", ownerAgentId, links }).depths);

export const routineFlowConnectProblemNative = (
  ownerAgentId: string,
  links: readonly FlowEdge[],
  fromAgentId: string,
  toAgentId: string,
) =>
  callFlowGraph<{ problem: RoutineFlowConnectProblem | null }>({
    op: "connectProblem",
    ownerAgentId,
    links,
    fromAgentId,
    toAgentId,
  }).problem;
