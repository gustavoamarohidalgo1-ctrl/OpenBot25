import type {
  AgentBackupModelChoice,
  AgentModelChoice,
  AgentModelOption,
  AgentProviderId,
  AgentReasoningEffort,
  AgentSummary,
  UpdateAgentInput,
} from "@openbot/contracts/ipc";
import type { UsageLimitKey } from "./agent/usage-limit-gate";

type PlannedModel = AgentModelChoice & Pick<AgentSummary, "pendingRuntime">;

export type AgentMoveKind = "backup" | "removed" | "return" | "retry";

export interface ServiceRulesContract {
  usageLimit: {
    input: { choice: AgentModelChoice };
    output: UsageLimitKey;
  };
  chosenLimit: {
    input: { previous: PlannedModel; next: PlannedModel };
    output: UsageLimitKey | null;
  };
  otherChoices: {
    input: { current: AgentModelChoice; choices: AgentModelChoice[] };
    output: { index: number; limit: UsageLimitKey }[];
  };
  choicesOnAccount: {
    input: { provider: AgentProviderId; accountId: string; choices: (AgentModelChoice | null)[] };
    output: number[];
  };
  providerAgents: {
    input: {
      provider: AgentProviderId;
      exceptAgentId: string | null;
      agents: (AgentModelChoice & { id: string })[];
    };
    output: { agentIds: string[]; firstModel: string | null; accountCounts: [string, number][] };
  };
  moveInput: {
    input: {
      agentId: string;
      move: AgentMoveKind;
      choice: AgentBackupModelChoice;
      returnEffort: AgentReasoningEffort | null;
      agentEffort: AgentReasoningEffort;
      models: AgentModelOption[];
    };
    output: UpdateAgentInput;
  };
}
