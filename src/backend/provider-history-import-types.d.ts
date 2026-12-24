import type { DatabaseSync } from "node:sqlite";
import { type AgentProviderId, type ConversationMessage } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import type { DeliveryContext } from "./mailbox-store";
import type { NativeRecord } from "./native-protocol-types";
import type { ThreadItem } from "./protocol";
import type * as n1 from "./provider-history";
export interface ProviderHistoryImportDatabase {
  readonly connection: DatabaseSync;
  ensureProviderHistoryImport(
    input: NativeRecord<"ProviderHistoryImportDatabaseEnsureProviderHistoryImportInput", [AgentProviderId]>,
  ): { state: string; createdAt: string };
  stageProviderHistoryFragmentAsync(
    sessionId: string,
    fragment: n1.ProviderHistoryFragment,
  ): Effect.Effect<NativeRecord<"ProviderHistoryImportDatabaseStageProviderHistoryFragment">, Error>;
  dropCompactedProviderHistoryItems(sessionId: string, turnId: string): void;
  stagedProviderHistoryItemsAsync(input: {
    sessionId: string;
    turnId: string;
    afterIndex?: number;
    limit?: number;
    pendingOnly?: boolean;
  }): Effect.Effect<Array<{ itemIndex: number; item: ThreadItem }>, Error>;
  markProviderHistoryImportState(sessionId: string, state: "pending" | "active" | "complete" | "failed"): void;
  importProviderHistoryMessages(
    input: NativeRecord<"ProviderHistoryImportDatabaseImportProviderHistoryMessagesInput", [ConversationMessage]>,
  ): void;
  importProviderHistoryMessagesAsync(input: {
    sessionId: string;
    turnId: string;
    agentId: string;
    threadId: string;
    messages: readonly ConversationMessage[];
    throughItemIndex?: number;
    complete: boolean;
    compact?: boolean;
    detail?: unknown;
  }): Effect.Effect<void, Error>;
}
export interface ProviderHistoryImportInput {
  database: ProviderHistoryImportDatabase;
  readHistory: n1.ReadProviderHistory;
  sessionId: string;
  provider: AgentProviderId;
  externalSessionId: string;
  agentId: string;
  publicThreadId: string;
  cwd?: string;
  retired?: boolean;
  findDelivery(deliveryId: string): DeliveryContext | null;
  findMessageDelivery(messageId: string): DeliveryContext | null;
  redactModelText(text: string): string;
  quietRoutineDelivery(deliveryId: string): boolean;
  quietTeammateThread?: boolean;
  continuesQuietRun?(delivery: DeliveryContext["delivery"]): boolean;
  requestAnswered?(deliveryId: string): boolean;
  requestReplied?(deliveryId: string): boolean;
  followsUpOwnAnswer?(delivery: DeliveryContext["delivery"]): boolean;
}
export type ProviderHistoryImportResult = NativeRecord<"ProviderHistoryImportResult">;
export type ProviderHistoryRoutineState = NativeRecord<"ProviderHistoryRoutineState">;
export type ProviderHistoryCompactionResult = NativeRecord<"ProviderHistoryCompactionResult">;
export type RoutineTurnAnswers = "none" | "answered" | "image" | "quiet" | "replied";
