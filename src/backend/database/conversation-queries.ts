import type {
  ConversationFileSearchPage,
  ConversationMessage,
  ConversationPage,
  ConversationPageAnchor,
  ConversationSearchPage,
  ConversationSnapshot,
  SentMessageStats,
} from "@openbot/contracts/ipc";
import { databaseMethods, type StoreOwner } from "../rust-stores";
import type { ConversationMarkerExclusions, MessageSearchPlan } from "./conversation-queries-types";

export type { ConversationMarkerExclusions, MessageSearchPlan } from "./conversation-queries-types";

export interface ConversationQueries {
  readConversation(agentId: string, threadId: string | null): ConversationSnapshot;
  readTurnConversation(agentId: string, threadId: string, turnId: string): ConversationSnapshot;
  readLatestTurnId(threadIds: string[]): string | null;
  readTurnAssistantMessages(agentId: string, turnId: string): ConversationMessage[];
  readActiveTurnId(agentId: string, threadId: string | null): string | null;
  readRunningTurnIds(): [threadId: string, turnIds: string[]][];
  readSentMessageStats(): SentMessageStats;
  readConversationRevision(agentId: string, threadId: string | null): number;
  threadMessageChangeSequence(threadId: string): number | null;
  readConversationRuntime(
    agentId: string,
    threadId: string | null,
  ): { activeTurnId: string | null; latestMessage: ConversationMessage | null };
  readConversationMessages(
    agentId: string,
    threadId: string | null,
    messageIds: readonly string[],
  ): ConversationMessage[];
  readConversationMessagesOfItemType(agentId: string, threadId: string, itemType: string): ConversationMessage[];
  readTurnMessagesOfItemType(
    agentId: string,
    threadId: string,
    turnId: string,
    itemType: string,
    limit: number,
  ): ConversationMessage[];
  readConversationRecoveryMessages(
    agentId: string,
    threadId: string | null,
    turnId: string | null,
  ): ConversationMessage[];
  readConversationPage(
    agentId: string,
    threadId: string | null,
    anchor?: ConversationPageAnchor,
    limit?: number,
    exclusions?: ConversationMarkerExclusions,
  ): ConversationPage;
  conversationCursorAt(threadId: string, messageId: string): string | null;
  conversationCountBefore(threadId: string, messageId: string, exclusions?: ConversationMarkerExclusions): number;
  conversationHasAfter(threadId: string, messageId: string, exclusions?: ConversationMarkerExclusions): boolean;
  supportedConversationCursor(
    threadId: string,
    messageId: string | null,
    exclusions?: ConversationMarkerExclusions,
  ): string | null;
  markerFilter(exclusions: ConversationMarkerExclusions): string;
}

export interface ConversationSearches {
  isReady(): boolean;
  backfill(limit?: number): number;
  plan(
    query: string,
    agentId?: string,
    cursor?: string,
    limit?: number,
    includeSideThreads?: boolean,
    excludedAgentIds?: readonly string[],
  ): MessageSearchPlan | null;
  messages(plan: MessageSearchPlan | null, canStop?: boolean): ConversationSearchPage;
  files(
    query: string,
    cursor?: string,
    limit?: number,
    excludedAgentIds?: readonly string[],
  ): ConversationFileSearchPage;
}

export const conversationQueries = (owner: StoreOwner): ConversationQueries =>
  databaseMethods("reading.conversation", owner);

export const conversationSearches = (owner: StoreOwner): ConversationSearches =>
  databaseMethods("reading.search", owner);
