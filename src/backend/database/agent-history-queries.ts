import { type ConversationTurnTrace, isConversationMessage } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { databaseMethods, isStoreRefusal, type StoreOwner } from "../rust-stores";
import { readInStoreProcess, type StoreReaderSource } from "../store-reader";
import type { AgentHistoryReadResult, AgentHistorySelection } from "./agent-history-queries-types";

export type { AgentHistoryReadResult, AgentHistorySelection } from "./agent-history-queries-types";

export class HistoryReferenceUnavailable extends Error {
  constructor() {
    super("History reference is unavailable. Read recent history again.");
  }
}

export interface AgentHistoryQueries {
  read(agentId: string, threadId: string, selection: AgentHistorySelection): AgentHistoryReadResult;
  turnTrace(threadId: string, turnId: string): ConversationTurnTrace | null;
}

export const agentHistoryQueries = (owner: StoreOwner): AgentHistoryQueries =>
  databaseMethods("reading.history", owner);

export function readAgentHistory(
  queries: AgentHistoryQueries,
  ...selection: Parameters<AgentHistoryQueries["read"]>
): AgentHistoryReadResult {
  try {
    return queries.read(...selection);
  } catch (error) {
    if (isStoreRefusal(error, "historyReferenceUnavailable")) throw new HistoryReferenceUnavailable();
    throw error;
  }
}

export const readAgentHistoryInStoreProcess = (
  source: StoreReaderSource,
  ...selection: Parameters<AgentHistoryQueries["read"]>
) =>
  readInStoreProcess<AgentHistoryReadResult>(source, "history read", "history.read", selection).pipe(
    Effect.filterOrFail(
      ({ messages }) => messages.every(({ message }) => isConversationMessage(message)),
      () => new Error("Invalid conversation message."),
    ),
  );
