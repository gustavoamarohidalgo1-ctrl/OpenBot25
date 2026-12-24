import type { DatabaseSync } from "node:sqlite";
import { type ConversationMessage, decodeUsageTokens } from "@openbot/contracts/ipc";
import { databaseMethods, type StoreOwner } from "../rust-stores";
import type { SkillLoadSample, TurnModelUsage, UsageSample } from "./agent-usage-types";

export type { TurnModelUsage } from "./agent-usage-types";

export interface AgentUsage {
  collectionStartedAt(): string;
  record(sample: UsageSample): void;
  recordSkillLoad(sample: SkillLoadSample): void;
  recordMessage(agentId: string, message: ConversationMessage, provider: string, model: string): void;
  startTurn(agentId: string, sessionId: string, turnId: string, provider: string, model: string): void;
  reroute(agentId: string, sessionId: string, turnId: string, model: string): void;
  turnModel(agentId: string, sessionId: string, turnId: string): string | null;
  readTurn(agentId: string, turnId: string, since: string): TurnModelUsage[];
  readTurnTotals(
    agentId: string,
    turnId: string,
    since: string,
  ): { tokens: number; cachedInput: number; costUsd: number | null } | null;
}

export function agentUsage(owner: StoreOwner): AgentUsage {
  const methods = databaseMethods<AgentUsage>("reading.usage", owner);
  const record: AgentUsage["record"] = (sample) =>
    methods.record({ ...sample, tokens: decodeUsageTokens(sample.tokens) });
  return Object.create(methods, { record: { value: record } });
}

export const recordUsageMessage = (
  connection: DatabaseSync,
  ...message: Parameters<AgentUsage["recordMessage"]>
): void => agentUsage({ connection }).recordMessage(...message);
