import { KEY_ONLY_PROVIDERS } from "@openbot/contracts/agent-providers";
import type { ConversationMessage, UsageTokens } from "@openbot/contracts/ipc";
import { createNativeRequest } from "../native-request";
import type { TurnModelUsage, UsageSample } from "./agent-usage-types";

const { request } = createNativeRequest("openbot_agent_usage", "utf8_growing");
const costText = (cost: unknown) => (typeof cost === "number" ? String(cost) : null);
const costNumber = (cost: string | null) => (cost === null ? null : Number(cost));

export function counterPlan(
  sample: UsageSample,
  tokens: UsageTokens,
  stored: UsageTokens | null,
  previousCost: unknown,
) {
  const { cost, reportedDelta, ...plan } = request<{
    value: Record<"checkpoint" | "delta", UsageTokens> &
      Record<"record" | "includeCost" | "writeCost" | "probeSession", boolean> &
      Record<"cost" | "reportedDelta", string | null>;
  }>("counterPlanFull", {
    sample: { ...sample, reportedCost: costText(sample.reportedCost) },
    tokens,
    stored,
    previousCost: costText(previousCost),
  }).value;
  return { ...plan, reportedCost: costNumber(cost), reportedDelta: costNumber(reportedDelta) };
}

export const turnModels = (rows: readonly TurnModelUsage[]) =>
  request<{ models: TurnModelUsage[] }>("turnModelsFull", { rows }).models;

export function turnTotals(rows: readonly { tokens: UsageTokens; cost: number | null }[]) {
  const { cost, ...totals } = request<{ value: { tokens: number; cachedInput: number; cost: string | null } }>(
    "turnTotalsFull",
    { rows: rows.map(({ tokens, cost }) => ({ tokens, cost: costText(cost) })) },
  ).value;
  return { ...totals, costUsd: costNumber(cost) };
}

export function recordedMessage(agentId: string, message: ConversationMessage, provider: string, model: string) {
  const { id, author, status, itemType, turnId, createdAt } = message;
  const input = { agentId, provider, model, message: { id, author, status, itemType: itemType ?? "", turnId, createdAt } };
  return request<{ value: { record: boolean; params: string[] } }>("recordUsageFull", { input }).value;
}

export const reportedCostBasis = (provider: string) =>
  request<{ text: string }>("costBasis", { provider, keyOnlyProviders: KEY_ONLY_PROVIDERS }).text;
