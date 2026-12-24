import type { AgentWait } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods } from "../rust-stores";

export class AgentWaitError extends Error {}

export interface AgentWaitStore {
  list(agentId: string): AgentWait[];
  get(agentId: string, waitId: string): AgentWait | null;
  open(input: NativeRecord<"OpenAgentWaitInput">): AgentWait;
  count(agentId: string): number;
  countByAgent(): [agentId: string, waits: number][];
  delete(agentId: string, waitId: string): boolean;
  forRoutineRun(agentId: string, routineId: string): AgentWait[];
  markWoken(agentId: string, waitIds: readonly string[], deliveryId: string): void;
  wokenBy(deliveryId: string): AgentWait[];
}

export const agentWaitStore = (database: OpenBotDatabase): AgentWaitStore => databaseMethods("waits", database);
