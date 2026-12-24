import { type AgentProviderId } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";
export type ProviderSession = NativeRecord<"ProviderSession", [AgentProviderId]>;
