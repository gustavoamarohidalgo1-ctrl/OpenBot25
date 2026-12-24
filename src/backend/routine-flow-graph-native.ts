import { nativeDocument, nativeStringFilter, requireNative } from "./native-request";
import type { FlowEdge } from "./routine-flow-graph-native-types";

const flowGraph = nativeStringFilter("openbot_native_routine_flow_graph_v1");

export const callFlowGraph = <T>(request: object) =>
  requireNative(nativeDocument<T>("object", flowGraph(JSON.stringify(request))));

export const routineFlowDepthsNative = (ownerAgentId: string, links: readonly FlowEdge[]) =>
  new Map(callFlowGraph<{ depths: Array<[string, number]> }>({ op: "depths", ownerAgentId, links }).depths);
