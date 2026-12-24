import type { ConversationMessage } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";

export type AgentHistorySelection = NativeRecord<"AgentHistorySelection">;
export type AgentHistoryReadResult = NativeRecord<"AgentHistoryReadResult", [ConversationMessage]>;
