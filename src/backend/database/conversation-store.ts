import { randomUUID } from "node:crypto";
import type { DatabaseSync } from "node:sqlite";
import {
  AGENT_PROVIDERS,
  type AgentProviderId,
  type AgentSummary,
  type ConversationMessage,
  type ConversationSnapshot,
  isAgentProvider,
} from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger } from "@openbot/logging";
import type { NativeRecord } from "../native-protocol-types";
import type { StreamingMessageResult, StreamingMessageWrite } from "../openbot-database-types";
import { exactDatabaseMethods, StoreError } from "../rust-stores";
import type { WriterCommands } from "./conversation-writer-native-types";
import type { ProviderSession } from "./provider-sessions-types";

type Bind = NativeRecord<"OpenBotDatabaseBindProviderSessionInput", [AgentProviderId]>;
type Upsert = NativeRecord<"OpenBotDatabaseUpsertProviderHistoryMessageInput", [ConversationMessage]>;
type NewMessageKind = "persistConversationChanges" | "appendConversationMessage";
type Written = WriterCommands["persistConversationChanges"][1];

interface Operations {
  write<Kind extends keyof WriterCommands>(command: {
    kind: Kind;
    input: WriterCommands[Kind][0];
  }): WriterCommands[Kind][1];
  keepNewMessagesAfterStored(
    threadId: string,
    messages: readonly Pick<ConversationMessage, "id" | "createdAt">[],
  ): Written["times"];
  rebuildThread(threadId: string, providers: readonly string[]): string;
  listAgents(): AgentSummary[];
  unclaimedThreads(): { threadId: string; agentId: string }[];
  latestRosterAgents(): unknown[];
  hardDeleteAgent(commandId: string, agentId: string, threadId: string | null, agents: AgentSummary[]): void;
  readMailboxState(): unknown | null;
  pendingFileDeletions(): { id: string; path: string }[];
  completeFileDeletion(id: string): void;
  failFileDeletion(id: string, error: string): void;
  activeProviderSession(threadId: string, provider: AgentProviderId): ProviderSession | null;
  listProviderSessions(
    threadId: string,
    providers: readonly string[],
  ): { sessions: ProviderSession[]; unknown: string[] };
  listProviderSessionIds(externalSessionId?: string): string[];
  listExternalSessionIds(): string[];
  activeProviderSessionThreads(agentId: string): string[];
}

const logger = createOpenBotLogger("provider-sessions");

export function conversationStore(owner: { readonly connection: DatabaseSync }) {
  const rust = exactDatabaseMethods<Operations>("conversation", owner);
  const reportedSessions = new Set<string>();
  const reportUnknown = (providerSessionId: string) => {
    if (reportedSessions.has(providerSessionId)) return;
    reportedSessions.add(providerSessionId);
    logger.warn("A provider session names a provider that OpenBot does not know, so OpenBot skips it.", {
      providerSessionId,
    });
  };
  return {
    rust,
    write: <Kind extends keyof WriterCommands>(kind: Kind, input: WriterCommands[Kind][0]) =>
      rust.write({ kind, input }),
    writeNew<Kind extends NewMessageKind>(
      kind: Kind,
      input: WriterCommands[Kind][0],
      messages: readonly ConversationMessage[],
    ): number {
      try {
        const { revision, times } = rust.write({ kind, input });
        setNewTimes(messages, times);
        return revision;
      } catch (error) {
        setNewTimes(messages, movedTimes(error));
        throw error;
      }
    },
    keepNewMessagesAfterStored(threadId: string, messages: readonly ConversationMessage[]): void {
      const sent = messages.map(({ id, createdAt }) => ({ id, createdAt }));
      setNewTimes(messages, rust.keepNewMessagesAfterStored(threadId, sent));
    },
    rebuildThread: (threadId: string) => rust.rebuildThread(threadId, AGENT_PROVIDERS),
    listProviderSessions(threadId: string): ProviderSession[] {
      const { sessions, unknown } = rust.listProviderSessions(threadId, AGENT_PROVIDERS);
      unknown.forEach(reportUnknown);
      return sessions;
    },
  };
}

function setNewTimes(messages: readonly ConversationMessage[], times: Written["times"]): void {
  for (const { index, createdAt } of times) {
    const message = messages[index];
    if (message) message.createdAt = createdAt;
  }
}

const movedTimes = (error: unknown): Written["times"] =>
  error instanceof StoreError && isDynamicRecord(error.data) && Array.isArray(error.data.times) ? error.data.times : [];

export function boundSession(input: Bind): Bind {
  if (!isAgentProvider(input.provider)) throw new Error("Unknown provider for a provider session.");
  return input;
}

export const sessionsOfThread = (threadId: string) => ({ threadId, providers: AGENT_PROVIDERS });

export const sessionConfig = (sessionId: string, threadId: string, model: string, effort: string) => ({
  sessionId,
  threadId,
  model,
  effort,
  commandId: `provider-session:config:${sessionId}:${randomUUID()}`,
});

export function savedSnapshot(
  snapshot: ConversationSnapshot,
  { revision, omitted }: WriterCommands["saveSnapshot"][1],
): ConversationSnapshot {
  const hidden = new Set(omitted);
  const messages = snapshot.messages.filter((_, index) => !hidden.has(index));
  return structuredClone({ ...snapshot, messages, revision });
}

export const importedMessage = (input: Upsert): WriterCommands["upsertProviderHistoryMessage"][0] => ({
  ...input,
  hasActiveTurnId: input.activeTurnId !== undefined,
});

export const streamedMessages = (writes: readonly StreamingMessageWrite[]): WriterCommands["writeStreamUpdates"][0] =>
  writes.map(({ snapshot, messageId, eventType, detail, commandId }) => ({
    agentId: snapshot.agentId,
    threadId: snapshot.threadId,
    snapshotRevision: snapshot.revision,
    activeTurnId: snapshot.activeTurnId,
    message: snapshot.threadId ? (snapshot.messages.find(({ id }) => id === messageId) ?? null) : null,
    commandId,
    eventType,
    detail,
  }));

export const streamedResults = (
  inputs: WriterCommands["writeStreamUpdates"][0],
  replies: WriterCommands["writeStreamUpdates"][1],
): StreamingMessageResult[] =>
  replies.map((reply, index) => {
    const message = inputs[index]?.message;
    if ("error" in reply) {
      const error = new StoreError(reply.error);
      if (message) setNewTimes([message], movedTimes(error));
      return { error };
    }
    if (message && reply.createdAt) message.createdAt = reply.createdAt;
    return { revision: reply.revision };
  });
