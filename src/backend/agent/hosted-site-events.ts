import { nativeAdapter } from "../native-request";
import type { HostedSiteMutationTool } from "./hosted-site-events-types";

export type { HostedSiteMutationTool } from "./hosted-site-events-types";

const native = nativeAdapter("agent/hosted-site-events").required;

export const isHostedSiteMutationTool = (tool: string): tool is HostedSiteMutationTool =>
  native.isHostedSiteMutationToolNative(tool);
