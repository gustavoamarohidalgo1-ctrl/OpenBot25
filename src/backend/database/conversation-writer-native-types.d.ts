import type { AgentProviderId, AgentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../native-protocol-types";
import type { StoreFailure } from "../rust-stores";
import type { AgentModelChange } from "./agent-roster-types";
import type { MailboxProjectionState } from "./mailbox-projection-types";
import type { ProviderSession } from "./provider-sessions-types";
import type { RetentionPruneBatch, RetentionPruneCursor } from "./retention-pruner";

interface MailboxChangesNativeInput {
  readonly messageIds: readonly string[];
  readonly deliveryIds: readonly string[];
  readonly draftIds: readonly string[];
  readonly generatedAttachmentIds: readonly string[];
  readonly reactionKeys: readonly string[];
  readonly idempotencyUpserts: readonly (readonly [string, string])[];
  readonly idempotencyDeletes: readonly string[];
}

export interface MailboxNativeInput {
  readonly commandId: string;
  readonly eventType: string;
  readonly state: { readonly [Key in keyof MailboxProjectionState]: Readonly<MailboxProjectionState[Key]> };
  readonly changes?: MailboxChangesNativeInput;
  readonly counts?: { readonly messages: number; readonly deliveries: number };
  readonly fileDeletions?: readonly string[];
}

interface Written {
  readonly revision: number;
  readonly times: readonly { readonly index: number; readonly createdAt: string }[];
}

type Changes = NativeRecord<"OpenBotDatabasePersistConversationChangesInput", [ConversationMessage]> & {
  readonly commandIdGenerated?: boolean;
};

export interface WriterCommands {
  persistConversationChanges: [Changes, Written];
  appendConversationMessage: [
    NativeRecord<"OpenBotDatabaseAppendConversationMessageInput", [ConversationMessage]>,
    Written,
  ];
  upsertProviderHistoryMessage: [
    NativeRecord<"OpenBotDatabaseUpsertProviderHistoryMessageInput", [ConversationMessage]> & {
      readonly hasActiveTurnId: boolean;
    },
    number,
  ];
  deleteThreadHistory: [{ readonly agentId: string; readonly threadId: string }, number];
  persistConversationChangesAndMailbox: [
    { readonly mailboxInput: MailboxNativeInput; readonly changesInput: Changes | null },
    Written | null,
  ];
  replaceAgents: [
    {
      readonly commandId: string;
      readonly agents: readonly AgentSummary[];
      readonly eventType: string;
      readonly modelChange?: AgentModelChange;
    },
    null,
  ];
  bindProviderSession: [NativeRecord<"OpenBotDatabaseBindProviderSessionInput", [AgentProviderId]>, ProviderSession];
  deactivateProviderSessions: [{ readonly threadId: string; readonly providers: readonly string[] }, null];
  updateProviderSessionConfig: [
    {
      readonly sessionId: string;
      readonly threadId: string;
      readonly model: string;
      readonly effort: string;
      readonly commandId: string;
    },
    null,
  ];
  importProviderHistoryMessages: [
    NativeRecord<"OpenBotDatabaseImportProviderHistoryMessagesInput", [ConversationMessage]>,
    null,
  ];
  replaceMailboxState: [MailboxNativeInput, boolean];
  applyMailboxChanges: [MailboxNativeInput, boolean];
  saveSnapshot: [
    {
      readonly snapshot: ConversationSnapshot;
      readonly eventType: string;
      readonly detail?: unknown;
      readonly commandId?: string;
      readonly mailbox?: MailboxNativeInput;
    },
    { readonly revision: number; readonly omitted: readonly number[] },
  ];
  changedMessages: [
    {
      readonly threadId: string;
      readonly messages: readonly ConversationMessage[];
      readonly known: readonly (ConversationMessage | null)[];
    },
    number[],
  ];
  writeStreamUpdates: [
    readonly {
      readonly agentId: string;
      readonly threadId: string | null;
      readonly snapshotRevision: number;
      readonly activeTurnId: string | null;
      readonly message: ConversationMessage | null;
      readonly eventType: string;
      readonly detail?: unknown;
      readonly commandId?: string | undefined;
    }[],
    (
      | { readonly revision: number; readonly createdAt?: string }
      | { readonly error: StoreFailure; readonly retry?: boolean }
    )[],
  ];
  stageHistory: [
    { readonly staged: string; readonly now: string },
    NativeRecord<"ProviderHistoryImportDatabaseStageProviderHistoryFragment">,
  ];
  compactHistory: [number, NativeRecord<"ProviderHistoryCompactionBatch">];
  indexMessages: [number, { readonly indexed: number; readonly ready: boolean }];
  pruneRetention: [RetentionPruneCursor, RetentionPruneBatch];
}
