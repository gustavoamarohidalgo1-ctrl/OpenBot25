import type { AgentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";
import type { AgentModelChange } from "./agent-roster";
import type { MailboxProjectionState } from "./mailbox-projection";
import type { RetentionPruneBatch, RetentionPruneCursor } from "./retention-pruner-types";
export type PersistConversationChangesNativeInput = NativeRecord<
  "PersistConversationChangesNativeInput",
  [ConversationMessage]
>;
export interface MailboxChangesNativeInput {
  readonly messageIds: readonly string[];
  readonly deliveryIds: readonly string[];
  readonly draftIds: readonly string[];
  readonly generatedAttachmentIds: readonly string[];
  readonly reactionKeys: readonly string[];
  readonly idempotencyUpserts: readonly (readonly [string, string])[];
  readonly idempotencyDeletes: readonly string[];
  readonly messageLookup?: Readonly<Record<string, MailboxProjectionState["messages"][number]>> | null;
  readonly deliveryLookup?: Readonly<Record<string, MailboxProjectionState["deliveries"][number]>> | null;
}
export type MailboxNativeInput = NativeRecord<
  "MailboxNativeInput",
  [MailboxProjectionState, MailboxChangesNativeInput]
>;
export type PersistConversationNativeInput = NativeRecord<"PersistConversationNativeInput", [ConversationSnapshot]>;
export type UpsertProviderHistoryMessageNativeInput = NativeRecord<
  "UpsertProviderHistoryMessageNativeInput",
  [ConversationMessage]
>;
export type ReplaceAgentsNativeInput = NativeRecord<"ReplaceAgentsNativeInput", [AgentSummary, AgentModelChange]>;
export type PersistStreamingMessageNativeInput = NativeRecord<
  "PersistStreamingMessageNativeInput",
  [ConversationMessage]
>;
export type AppendConversationMessageNativeInput = NativeRecord<
  "AppendConversationMessageNativeInput",
  [ConversationMessage]
>;
export interface WriterCommands {
  persistConversationChanges: [PersistConversationChangesNativeInput, number];
  appendConversationMessage: [AppendConversationMessageNativeInput, number];
  upsertProviderHistoryMessage: [UpsertProviderHistoryMessageNativeInput, number];
  deleteThreadHistory: [NativeRecord<"DeleteThreadHistoryNativeInput">, number];
  persistConversationChangesAndMailbox: [
    {
      readonly mailboxInput: MailboxNativeInput;
      readonly changesInput: PersistConversationChangesNativeInput | null;
    },
    number,
  ];
  replaceAgents: [ReplaceAgentsNativeInput, void];
  importProviderHistoryMessages: [NativeRecord<"ImportProviderHistoryNativeInput", [ConversationMessage]>, void];
  replaceMailboxState: [MailboxNativeInput, boolean];
  applyMailboxChanges: [MailboxNativeInput, boolean];
  saveSnapshot: [
    Omit<PersistConversationNativeInput, "recovery"> & { readonly mailbox?: MailboxNativeInput },
    { readonly revision: number; readonly omitted: readonly number[] },
  ];
  writeStreamUpdates: [
    readonly (Omit<PersistStreamingMessageNativeInput, "message"> & {
      readonly message: ConversationMessage | null;
      readonly snapshotRevision: number;
    })[],
    (
      | { readonly revision: number; readonly createdAt?: string }
      | { readonly error: { readonly message: string }; readonly retry?: boolean }
    )[],
  ];
  stageHistory: [
    { readonly sessionId: string; readonly fragment: unknown; readonly now: string },
    NativeRecord<"ProviderHistoryImportDatabaseStageProviderHistoryFragment">,
  ];
  compactHistory: [number, NativeRecord<"ProviderHistoryCompactionBatch">];
  indexMessages: [number, { readonly indexed: number; readonly ready: boolean }];
  pruneRetention: [RetentionPruneCursor, RetentionPruneBatch];
}
