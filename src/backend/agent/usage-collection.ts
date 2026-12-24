import { randomUUID } from "node:crypto";
import { accountUsageCoversModel, isKeyOnlyProvider } from "@openbot/contracts/agent-providers";
import { type AgentSummary, WORKFLOWS_USAGE_ID } from "@openbot/contracts/ipc";
import { createOpenBotLogger } from "@openbot/logging";
import type { AgentUsage } from "../database/agent-usage";
import type { ProviderSession } from "../database/provider-sessions-types";
import { nativeInlineAdapter } from "../native-request";
import { getString } from "../protocol";

type Notification = { method: string; params?: unknown };
type UsageAction =
  | { kind: "none" }
  | { kind: "startTurn"; turnId: string }
  | { kind: "reroute"; turnId: string; model: string }
  | { kind: "records"; records: Parameters<AgentUsage["record"]>[0][] };
type UsageOwner = Pick<AgentSummary, "id" | "model">;

const logger = createOpenBotLogger("usage-collection");
const operations = nativeInlineAdapter("agent/usage-collection", "openbot_native_usage_collection_v1").required;

export function collectProviderUsage(
  usage: AgentUsage,
  agent: UsageOwner,
  session: Pick<ProviderSession, "id" | "provider" | "createdAt">,
  method: string,
  params: unknown,
): void {
  const turnModel = usage.turnModel(agent.id, session.id, getString(params, "turnId") ?? "baseline");
  const action = operations.collectProviderUsageNative.document<UsageAction>("object", {
    method,
    params,
    agentId: agent.id,
    agentModel: agent.model,
    sessionId: session.id,
    provider: session.provider,
    sessionCreatedAt: session.createdAt,
    turnModel,
    collectionStartedAt: usage.collectionStartedAt(),
    coversModel: accountUsageCoversModel("opencode", turnModel ?? agent.model),
    keyOnlyProvider: isKeyOnlyProvider(session.provider),
  });
  if (action.kind === "startTurn") usage.startTurn(agent.id, session.id, action.turnId, session.provider, agent.model);
  if (action.kind === "reroute") usage.reroute(agent.id, session.id, action.turnId, action.model);
  if (action.kind === "records") for (const record of action.records) usage.record(record);
}

function sessionObserver(
  kind: string,
  usage: AgentUsage,
  agent: UsageOwner,
  provider: ProviderSession["provider"],
  onError: (error: unknown) => void,
) {
  const session = { id: `${kind}:${randomUUID()}`, provider, createdAt: new Date().toISOString() };
  return ({ method, params }: Notification) => {
    try {
      collectProviderUsage(usage, agent, session, method, params);
    } catch (error) {
      onError(error);
    }
  };
}

export const workflowUsageObserver = (
  usage: AgentUsage,
  provider: ProviderSession["provider"],
  model: AgentSummary["model"],
) =>
  sessionObserver("workflow", usage, { id: WORKFLOWS_USAGE_ID, model }, provider, (error) =>
    logger.warn("Could not save the usage of a workflow step.", { provider, error }),
  );

export const sideSessionUsageObserver = (
  kind: "memory-review" | "finish-check" | "web-search" | "voice-summary",
  usage: AgentUsage,
  id: string,
  provider: ProviderSession["provider"],
  model: AgentSummary["model"],
) =>
  sessionObserver(kind, usage, { id, model }, provider, (error) =>
    logger.warn("Could not save the usage of a side session.", { kind, provider, error }),
  );
