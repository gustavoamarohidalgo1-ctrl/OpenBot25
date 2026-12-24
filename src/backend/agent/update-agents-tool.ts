import * as n0 from "@openbot/contracts/ipc";
import { isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger } from "@openbot/logging";
import { Effect } from "effect";
import { backendLogicRecord } from "../backend-logic";
import type { DynamicToolCallParams } from "../protocol";
import { agentReasoningEffort, requestedRuntime, requestedToolModel, requireRunnableChange } from "./model-tools";
import type { OpenBotToolRouterHooks } from "./openbot-tool-router";
import * as n1 from "./profile-tools";
import { type OpenBotToolResponse, openBotToolResult } from "./routine-tools";
import { ToolOperationFailed, toolStep } from "./tool-operation";
import { unknownAgentMessage } from "./unknown-agent";

const logger = createOpenBotLogger("update-agents-tool");

const agentSettings = (agent: n0.AgentSummary, models: n0.AgentModelOption[]) => ({
  name: agent.name,
  provider: agent.provider,
  model: agent.model,
  ...agentReasoningEffort(agent, models),
  ...(agent.pendingRuntime ? { pendingRuntime: agent.pendingRuntime } : {}),
  access: n0.workspaceAccessEnforced(agent) ? "workspace" : "full",
  computerUse: n0.agentComputerUseEnabled(agent),
  notifications: agent.notifications,
});

type AgentResult =
  | ({ agentId: string; ok: true } & ReturnType<typeof agentSettings>)
  | { agentId: string; ok: false; error: string };

export const handleUpdateAgentsTool = Effect.fn("UpdateAgentsTool.handle")(
  function* (
    params: DynamicToolCallParams,
    callerId: string,
    hooks: Pick<
      OpenBotToolRouterHooks,
      | "listAgents"
      | "listModels"
      | "agentModels"
      | "poolModel"
      | "providerAccounts"
      | "providerStatuses"
      | "updateAgent"
      | "redactMcp"
    >,
  ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
    const { agentIds, provider, model, reasoningEffort, access, computerUse, notifications } =
      n1.updateAgentsToolSchema.parse(params.arguments, { reportInput: true });
    const requested = { provider, model, reasoningEffort };
    const check = backendLogicRecord("updateAgentsValidate", {
      provider: provider ?? null,
      model: model ?? null,
      reasoningEffort: reasoningEffort ?? null,
      access: access ?? null,
      computerUse: computerUse ?? null,
      notifications: notifications ?? null,
      callerId,
      agents: hooks.listAgents().map((agent) => ({ id: agent.id })),
    });
    if (check.ok !== true) {
      throw new Error(isString(check.error) ? check.error : "At least one setting is required.");
    }
    if (check.needsModelCheck === true) {
      const accountModels = n0.AGENT_PROVIDERS.flatMap((entry) =>
        (hooks.providerAccounts(entry) ?? []).flatMap((account) => account.models ?? []),
      );
      requestedToolModel(requested, [...hooks.listModels(), ...accountModels], hooks.providerStatuses());
    }
    const failResult = (agentId: string, error: string): AgentResult => ({ agentId, ok: false, error });
    const catchError = (agentId: string, cause: unknown) =>
      Effect.sync(() => {
        const error = hooks.redactMcp(n1.profileToolErrorMessage(cause));
        logger.warn("An agent in update_agents was not updated.", { agentId, error });
        return failResult(agentId, error);
      });
    const results = yield* Effect.forEach(agentIds, (agentId) =>
      Effect.gen(function* () {
        const agents = hooks.listAgents();
        const agent = agents.find((entry) => entry.id === agentId);
        if (!agent) return failResult(agentId, unknownAgentMessage(agentId, agents));
        if (n1.widensAgentSettings(agent, access, computerUse)) {
          return failResult(agentId, sourceText("error.agent.onlyUserWidensSettings"));
        }
        const targetProvider = provider ?? agent.provider;
        const models = hooks.agentModels({
          provider: targetProvider,
          providerAccountId: targetProvider === agent.provider ? agent.providerAccountId : undefined,
        });
        const pool = model === undefined ? undefined : hooks.poolModel?.(targetProvider, model);
        const statuses = hooks.providerStatuses();
        const nextRuntime = yield* toolStep(() =>
          requestedRuntime(agent, requested, pool ? [...models, pool] : models, statuses),
        );
        yield* toolStep(() => requireRunnableChange(agent, nextRuntime, statuses));
        const updated = yield* hooks.updateAgent(
          {
            agentId,
            ...(notifications === undefined ? {} : { notifications }),
            ...nextRuntime,
            ...n1.restrictionInput(access, computerUse),
          },
          callerId,
        );
        const updatedModels = hooks.agentModels({
          provider: updated.provider,
          providerAccountId: updated.providerAccountId,
        });
        return { agentId, ok: true, ...agentSettings(updated, updatedModels) } satisfies AgentResult;
      }).pipe(
        Effect.catch((error) => catchError(agentId, error.cause)),
        Effect.catchDefect((defect) => catchError(agentId, defect)),
        Effect.uninterruptible,
      ),
    );
    return openBotToolResult(backendLogicRecord("updateAgentsSummary", { results }));
  },
  Effect.catchDefect((defect) => Effect.fail(new ToolOperationFailed({ cause: defect }))),
);
