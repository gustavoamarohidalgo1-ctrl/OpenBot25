import type { AgentProviderId } from "@openbot/contracts/ipc";

type Rule<Input, Output> = { input: Input; output: Output };
type ProviderFlag = "off" | "connecting" | "signInPending" | "available" | "accounts";
type UsageProviderRow = Record<ProviderFlag, boolean> & { id: AgentProviderId; order: number };
type StartDriver = { id: AgentProviderId; cliProvider: AgentProviderId | null; starts: boolean };
type StartOrder = { first: AgentProviderId | null; rest: AgentProviderId[]; othersFollow: boolean };
type AdoptInput = { threads: { agentId: string; threadId: string }[]; agents: { id: string; hasThread: boolean }[] };

export interface StoresRustContract {
  usageTargets: Rule<
    { providers: UsageProviderRow[]; only: AgentProviderId | null },
    Pick<UsageProviderRow, "id" | "connecting" | "available">[]
  >;
  accountUsageTargets: Rule<{ providers: UsageProviderRow[] }, AgentProviderId[]>;
  startOrder: Rule<{ drivers: StartDriver[]; preferred: AgentProviderId }, StartOrder>;
  adoptThreads: Rule<AdoptInput, { adopted: { agentIndex: number; threadId: string }[]; unclaimed: number }>;
  routineFieldIssue: Rule<
    { name: string; instruction: string; nameLimit: number; instructionLimit: number },
    "nameRequired" | "nameTooLong" | "instructionRequired" | "instructionTooLong" | null
  >;
}
