import type { AgentSummary } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";
export type AgentRuntime = Pick<AgentSummary, "provider" | "model" | "reasoningEffort">;
export type AgentModelChange = NativeRecord<"AgentModelChange", [AgentRuntime]>;
