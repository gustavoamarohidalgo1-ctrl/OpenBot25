import type {
  AgentRuntimeWorkItem,
  AgentTaskAwaitedReply,
  AttachmentSummary,
  ConversationMessage,
  ConversationMessageSender,
  ConversationReaction,
  ConversationReactionActor,
  MessageReaction,
  QueueDelivery,
  QueueDeliveryStatus,
  QueuedMessageReceipt,
  QueueSnapshot,
  QueueSteerFallback,
} from "@openbot/contracts/ipc";
import type { Effect } from "effect";
import type { StoredAttachment, StoredDraft, StoredGeneratedAttachment } from "./attachment-files";
import type { WriterCommands } from "./database/conversation-writer-native-types";
import type { NativeRecord } from "./native-protocol-types";
import type { StoredStateFailure } from "./stored-state-effects";

export type MessagingOrigin = NativeRecord<"MessagingOrigin">;
export type TeammateRequestSender = NativeRecord<"TeammateRequestSender", [MessagingOrigin]>;
export type StoredMessage = NativeRecord<
  "StoredMessage",
  [MessagingOrigin, ConversationMessageSender, StoredAttachment]
>;
export type QueueEditOutcome = "save" | "cancel";
export type StoredFinishedEdit = NativeRecord<"StoredFinishedEdit", [QueueEditOutcome]>;
export type UsageLimitContinuation = NativeRecord<"UsageLimitContinuation">;
export type PlanContinuationMarker = NativeRecord<"PlanContinuationMarker">;
export type StoredDelivery = NativeRecord<
  "StoredDelivery",
  [StoredFinishedEdit, QueueDeliveryStatus, QueueSteerFallback, UsageLimitContinuation, PlanContinuationMarker]
>;
export type MessagingReturnRequest = NativeRecord<"MessagingReturnRequest">;
export type TaskWork = NativeRecord<"TaskWork", [QueueDelivery]>;
export type AwaitedThreadRequest = AgentTaskAwaitedReply & {
  deliveryId: string;
  senderAgentId: string;
  taskId: string;
};
export type EnqueueInput = NativeRecord<
  "EnqueueInput",
  [MessagingOrigin, StoredMessage["sender"], ConversationMessageSender]
>;
export type MailboxStoredFile = NativeRecord<"MailboxStoredFile", [AttachmentSummary]>;
export type SkippedMailboxRow = NativeRecord<"SkippedMailboxRow">;

export interface DeliveryContext {
  delivery: QueueDelivery;
  managedAttachments: Array<AttachmentSummary & { path: string }>;
  resumeAfterUsageLimit?: UsageLimitContinuation;
  planContinuation?: PlanContinuationMarker;
  channelId?: string;
  senderTaskId?: string;
  restartedResult?: true;
  restartedTurnId?: string;
}

export interface CommittedChannelAttachments {
  text: string;
  attachments: AttachmentSummary[];
  accept: Effect.Effect<void>;
  revert: Effect.Effect<void, StoredStateFailure>;
}

export interface ChannelAttachmentsInput {
  channelId: string;
  messageId: string;
  text: string;
  draftIds: string[];
  sourcePaths?: string[];
  sender?: StoredMessage["sender"];
}

export interface GeneratedFileInput {
  sourcePath?: string;
  bytes?: Uint8Array;
  kind?: "image" | "video";
  name?: string;
  mimeType?: string;
  ownerAgentId?: string;
  ownerThreadId?: string | null;
}

export interface GeneratedBytesInput {
  bytes: Uint8Array;
  name: string;
  mimeType: string;
  ownerAgentId?: string;
  ownerThreadId?: string | null;
}

export interface TaskMessage {
  deliveryId: string;
  text: string;
  createdAt: string;
}

export interface UnfinishedTaskDelivery {
  agentId: string;
  deliveryId: string;
  taskId: string;
  queued: boolean;
}

export type FinishedStatus = Extract<QueueDeliveryStatus, "completed" | "failed" | "interrupted">;
export type OutgoingRequest = Pick<QueueDelivery, "id" | "messageId" | "recipientAgentId" | "status">;

export interface MissingRow {
  deliveryId: string;
  messageId: string;
}

export type HistoryRemoval =
  | { kind: "task"; agentId: string; taskId: string }
  | { kind: "shown"; agentId: string; ids: readonly string[] }
  | { kind: "copies"; channelId: string; ids: readonly string[] | null };

export type OwnerRemoval =
  | { kind: "agent"; agentId: string; threadIds: readonly string[] }
  | { kind: "channel"; channelId: string; threadIds: readonly string[] };

export type ManagedPath = [path: string, managedPath: string | null];

export interface EnqueuePlan {
  messageId: string;
  createdAt: string;
  recipients: string[];
  text: string;
  sourcePaths: string[];
  voicePath: string | null;
  voiceTransferId: string;
  gateVersions: number[];
  drafts: StoredDraft[];
  voiceDraft: StoredDraft | null;
}

export interface ChannelAttachmentsPlan {
  createdAt: string;
  sender: StoredMessage["sender"];
  sourcePaths: string[];
  drafts: StoredDraft[];
}

export interface QueuedUpdatePlan {
  messageId: string;
  sender: StoredMessage["sender"];
  recipients: string[];
  createdAt: string;
  transferId: string;
  draftPaths: string[];
  drafts: StoredDraft[];
}

export type LocatedAttachment =
  | { kind: "draft"; draft: StoredDraft }
  | { kind: "transfer"; attachment: StoredAttachment };

export interface MailboxFacts {
  lanes: [agentId: string, linkId: string, isUsed: boolean][];
  tasks: [agentId: string, taskId: string, isRunning: boolean][];
}

export interface NeededFacts {
  lanes: [agentId: string, linkId: string][];
  tasks: [agentId: string, taskId: string][];
}

export type FactsRound<Value> = { answer: Value } | { needs: NeededFacts };

export interface MailboxInstances {
  create(): number;
  remove(instance: number): void;
}

export interface MailboxQuestions {
  isInitialized(): boolean;
  markInitialized(): void;
  savedStateGeneration(): number | null;
  blockAgent(agentId: string): void;
  unblockAgent(agentId: string): void;
  gateVersions(agentIds: readonly string[]): number[];
  checkGate(agentIds: readonly string[], versions: readonly number[]): void;
  holdDrafts(draftIds: readonly string[]): void;
  releaseDrafts(draftIds: readonly string[]): void;
  startQueuedUpdate(deliveryId: string): void;
  endQueuedUpdate(deliveryId: string): void;
  stageFiles(files: readonly StoredGeneratedAttachment[]): void;
  checkStaged(ids: readonly string[]): null;
  takeStaged(ids: readonly string[]): StoredGeneratedAttachment[];
  acceptBatch(ids: readonly string[]): void;
  revertBatch(ids: readonly string[]): void;

  receiptForKey(key: string): QueuedMessageReceipt | null;
  taskIdForKey(key: string): string | null;
  deliveryForKey(key: string): DeliveryContext | null;
  forgetIdempotencyKeys(prefix: string, createdBefore: number): void;
  forgetIdempotencyKey(key: string): void;

  listQueue(agentId: string): { snapshot: QueueSnapshot; missing: MissingRow[] };
  listActiveQueues(
    agentIds: readonly string[],
    failedTurns: readonly [string, string][],
  ): { snapshots: QueueSnapshot[]; missing: MissingRow[] };
  queuedExecutionDeliveryIds(agentId: string): string[];
  taskRoutineDeliveries(agentId: string): QueueDelivery[];
  openWelcomeDelivery(agentId: string): StoredDelivery | null;
  isWelcomeDelivery(deliveryId: string): boolean;
  isAgentSetupDelivery(deliveryId: string): boolean;
  listRuntimeWork(
    agentIds: readonly string[],
    failedTurns: readonly [string, string][],
    attentionLimit: number,
    workingLimit: number,
    textLimit: number,
  ): { error: string | null; items: AgentRuntimeWorkItem[]; missing: MissingRow[] };
  senderAgentIdsForRecipient(agentId: string): { agents: string[]; missing: MissingRow[] };
  nextQueued(
    facts: MailboxFacts | null,
    agentId: string,
    taskId: string | null,
    heldAfter: number,
  ): FactsRound<DeliveryContext | null>;
  repliesToStartWith(facts: MailboxFacts | null, deliveryId: string, heldAfter: number): FactsRound<DeliveryContext[]>;
  userMessagesToStartWith(
    facts: MailboxFacts | null,
    deliveryId: string,
    heldAfter: number,
  ): FactsRound<DeliveryContext[]>;
  ownTaskReportsToStartWith(
    facts: MailboxFacts | null,
    deliveryId: string,
    heldAfter: number,
  ): FactsRound<DeliveryContext[]>;
  planContinuationsToStartWith(facts: MailboxFacts | null, deliveryId: string): FactsRound<DeliveryContext[]>;
  agentsWithEditHolds(heldAfter: number): string[];
  queuedDeliveryIds(agentId: string): string[];
  queuedPositions(): [string, number][];
  hasUnfinishedDelivery(agentId: string): boolean;
  hasQueuedDelivery(agentId: string): boolean;
  hasStartedDelivery(agentId: string): boolean;
  unresolvedAgentIds(): string[];
  unresolvedDeliveries(): DeliveryContext[];

  laneIdForDelivery(facts: MailboxFacts | null, deliveryId: string): FactsRound<string | null>;
  channelLanes(facts: MailboxFacts | null, agentId: string, queuedOnly: boolean): FactsRound<string[]>;
  sideLanes(facts: MailboxFacts | null, agentId: string, queuedOnly: boolean): FactsRound<string[]>;
  queuedTaskIds(agentId: string): string[];
  queuedTaskMessages(agentId: string, taskId: string, teammateAnswers: boolean): TaskMessage[];
  taskWork(agentId: string): (TaskWork & { taskId: string })[];
  laneActive(facts: MailboxFacts | null, agentId: string, taskId: string | null): FactsRound<boolean>;
  laneRunningTurnIds(facts: MailboxFacts | null, agentId: string, taskId: string | null): FactsRound<string[]>;
  laneQueuedIds(facts: MailboxFacts | null, agentId: string, taskId: string | null): FactsRound<string[]>;
  taskBusy(agentId: string, taskId: string): boolean;
  taskAwaitsAgent(agentId: string, taskId: string): boolean;
  unfinishedTaskDeliveries(): UnfinishedTaskDelivery[];
  hasUnfinishedDeliveryOutsideTasks(
    facts: MailboxFacts | null,
    agentId: string,
    includeChannels: boolean,
    exceptQueued: readonly string[],
    includeMessaging: boolean,
  ): FactsRound<boolean>;

  joinsRunningTurn(deliveryId: string): boolean;
  getDelivery(deliveryId: string): DeliveryContext | null;
  deliveryForProviderMessage(agentId: string, messageId: string): DeliveryContext | null;
  deliveryForMessage(messageId: string, recipientAgentId: string): DeliveryContext | null;
  steeredIntoOtherWork(deliveryId: string): boolean;
  findDeliveryByTurn(turnId: string): DeliveryContext | null;
  turnServesExternalChat(agentId: string, turnId: string): boolean;
  findDeliveriesByTurn(agentId: string, turnId: string): DeliveryContext[];
  failedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[];
  completedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[];
  startingDeliveryForAgent(
    facts: MailboxFacts | null,
    agentId: string,
    lane: { taskId: string | null | undefined },
  ): FactsRound<DeliveryContext | null>;
  startingDeliveriesForAgent(
    facts: MailboxFacts | null,
    agentId: string,
    lane: { taskId: string | null | undefined },
  ): FactsRound<DeliveryContext[]>;
  hasAgentMessageFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: readonly string[],
  ): boolean;
  hasAgentReplyOrRequestFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: readonly string[],
  ): boolean;
  hasReplyFromTurn(agentId: string, turnId: string, requestId: string, recipientAgentId: string): boolean;
  sentFromTurn(agentId: string, turnId: string): { recipientAgentIds: string[]; text: string }[];
  hasRequestFromTurn(agentId: string, turnId: string): boolean;
  routineRunTurns(deliveryId: string): { turnIds: string[]; waiting: boolean } | null;

  messagingOrigin(deliveryId: string): MessagingOrigin | null;
  answerReturn(requestIds: readonly string[], recipients: readonly string[]): MessagingOrigin | null;
  answerTaskId(senderAgentId: string, replyToMessageId: string, recipientAgentIds: readonly string[]): string | null;
  sideThreadWaitsFor(agentId: string, messageId: string): boolean;
  pendingMessagingReturns(
    facts: MailboxFacts | null,
    linkId: string,
    platformMessageId: string | null,
  ): FactsRound<MessagingReturnRequest[]>;
  unresolvedMessagingDeliveries(linkId: string): DeliveryContext[];
  awaitedThreadRequests(facts: MailboxFacts | null): FactsRound<AwaitedThreadRequest[]>;
  taskIdForDelivery(deliveryId: string): string | null;
  awaitsTeammate(
    facts: MailboxFacts | null,
    agentId: string,
    taskId: string | null,
    turnIds: readonly string[] | null,
  ): FactsRound<boolean>;
  teammateStillWorks(facts: MailboxFacts | null, agentId: string, taskId: string | null): FactsRound<boolean>;
  taskRequesterIds(taskId: string): string[];
  openTeammateRequestIds(agentId: string, turnId: string): string[];
  requestsHeldByTask(agentId: string, taskId: string): string[];
  openRequestsHeldByTask(agentId: string, taskId: string): string[];
  requestsLeftByTask(facts: MailboxFacts | null, agentId: string, taskId: string): FactsRound<string[]>;
  heldRequestIdsOf(messageId: string): string[];
  requestSenderAgentId(requestId: string): string | null;
  heldByTask(
    facts: MailboxFacts | null,
    agentId: string,
    requestId: string,
    exceptTaskIds: readonly string[],
  ): FactsRound<boolean>;
  taskStillWorks(facts: MailboxFacts | null, agentId: string, taskId: string): FactsRound<boolean>;
  taskAwaitsTeammate(facts: MailboxFacts | null, agentId: string, taskId: string): FactsRound<boolean>;
  unansweredRecipients(requestId: string): string[];
  stillWorkingRecipients(facts: MailboxFacts | null, agentId: string, requestId: string): FactsRound<string[]>;
  answersMessagingRequest(agentId: string, turnId: string): boolean;
  messagingRequestOrigin(agentId: string, turnId: string): MessagingOrigin | null;
  chainOriginAgentId(messageId: string): string | null;
  replyReferenceMessageId(id: string): string | null;
  answersRequestOf(agentId: string, messageId: string): boolean;
  userRequestOfReply(agentId: string, messageId: string): DeliveryContext | null;
  followsUpOwnAnswer(delivery: QueueDelivery): boolean;
  ownRequestOfResult(delivery: QueueDelivery): { createdAt: string; turnId: string } | null;
  expectsReply(messageId: string): boolean;
  senderMember(messageId: string): ConversationMessageSender | null;
  requesterIds(messageId: string): string[];
  hasReplyFrom(agentId: string, messageId: string): boolean;
  isFirstRequestSinceAsked(agentId: string, teammateId: string, messageId: string): boolean;
  hasOwnReplyFrom(deliveryId: string): boolean;
  answersHandledRequest(deliveryId: string): boolean;
  hasSentResultFor(deliveryId: string): boolean;
  planFailedRequest(
    deliveryId: string,
    recovered: boolean,
    temporary: boolean,
  ): { requesterId: string; answerTaskId: string | null; input: EnqueueInput } | null;
  routineDeliveryOfRequest(agentId: string, requestMessageId: string): DeliveryContext | null;
  outgoingRequestStatus(
    facts: MailboxFacts | null,
    delivery: OutgoingRequest,
    expectsReply: boolean,
  ): FactsRound<QueueDeliveryStatus>;

  reactionFor(agentId: string, messageId: string, actor: ConversationReactionActor): MessageReaction | null;
  reactionsFor(agentId: string): [string, ConversationReaction[]][];
  conversationMessages(
    facts: MailboxFacts | null,
    agentId: string,
    options: { limit: number; fromCreatedAt: string | null },
  ): FactsRound<ConversationMessage[]>;

  finishedQueueEditAction(agentId: string, deliveryId: string, editId: string): QueueEditOutcome | null;
  matchesFinishedQueueSave(
    agentId: string,
    deliveryId: string,
    editId: string,
    text: string,
    keepAttachmentIds: readonly string[],
    attachmentDraftIds: readonly string[],
  ): boolean;
  planQueuedUpdate(
    agentId: string,
    deliveryId: string,
    text: string,
    keepAttachmentIds: readonly string[],
    attachmentDraftIds: readonly string[],
    editId: string | null,
  ): QueuedUpdatePlan;
  planEnqueue(input: EnqueueInput): { receipt: QueuedMessageReceipt } | { receipt: null; plan: EnqueuePlan };
  planChannelAttachments(input: ChannelAttachmentsInput): ChannelAttachmentsPlan;

  planRemoval(target: HistoryRemoval): { state: "busy" | "nothing" | "found"; paths: string[] };
  planOwnerRemoval(target: OwnerRemoval): { messages: { id: string; paths: string[] }[]; generated: string[] };

  checkNewDrafts(count: number): void;
  draft(id: string): StoredDraft | null;
  draftName(id: string): string | null;
  expiredDraftIds(now: number): string[];
  isDraftFree(id: string): boolean;
  locateAttachment(id: string): LocatedAttachment | null;
  listStoredFiles(): MailboxStoredFile[];
  planFileDeletion(fileId: string): string[];
  filesOfDelivery(deliveryId: string): StoredAttachment[];
  attachmentSha256(id: string): string | null;
  attachmentPath(id: string): string | null;
  attachmentPaths(ids: readonly string[]): [string, string][];
  exportRows(): { file: StoredAttachment; message: { id: string; index: number } | null }[];
}

export interface MailboxWrites {
  load(): { stored: boolean; skippedRows: SkippedMailboxRow[] };
  readLegacy(state: unknown): void;
  importLegacy(): void;
  clearDrafts(now: number): { keptDraftIds: string[] };
  restore(): void;

  beginBatch(ids: readonly string[], eventType: string): void;
  addDrafts(drafts: readonly StoredDraft[]): void;
  discardDraft(id: string): string | null;
  commitFileDeletion(fileId: string, managed: readonly ManagedPath[]): void;
  addGenerated(file: StoredGeneratedAttachment): void;

  commitEnqueue(
    input: EnqueueInput,
    plan: EnqueuePlan,
    attachments: readonly StoredAttachment[],
    voice: StoredAttachment | null,
  ): QueuedMessageReceipt;
  commitChannelAttachments(
    input: ChannelAttachmentsInput,
    plan: ChannelAttachmentsPlan,
    attachments: readonly StoredAttachment[],
  ): { text: string };
  revertChannelAttachments(messageId: string, drafts: readonly StoredDraft[]): void;

  commitRemoval(
    target: HistoryRemoval,
    commandPrefix: string,
    managed: readonly ManagedPath[],
  ): { result: "busy" | "deleted"; written: boolean };
  commitOwnerRemoval(target: OwnerRemoval, deletions: readonly string[]): void;

  moveToTask(agentId: string, deliveryId: string, taskId: string): void;
  returnTaskAnswers(agentId: string, taskId: string): number;
  cancelQueued(agentId: string, deliveryId: string): void;
  beginQueueEdit(agentId: string, deliveryId: string, editId: string, now: number): void;
  retainQueueEditAttachments(agentId: string, deliveryId: string, editId: string, draftIds: readonly string[]): void;
  finishQueueEdit(agentId: string, deliveryId: string, editId: string): void;
  commitQueuedUpdate(
    agentId: string,
    deliveryId: string,
    text: string,
    keepAttachmentIds: readonly string[],
    attachmentDraftIds: readonly string[],
    editId: string | null,
    sender: ConversationMessageSender | null,
    plan: QueuedUpdatePlan,
    attachments: readonly StoredAttachment[],
  ): void;
  reorderQueue(agentId: string, deliveryIds: readonly string[]): void;
  setReaction(
    agentId: string,
    messageId: string,
    actor: ConversationReactionActor,
    emoji: MessageReaction | null,
  ): void;

  markStarting(deliveryId: string, heldAfter: number): void;
  markRunning(deliveryId: string, turnId: string): void;
  markTerminal(deliveryId: string, status: FinishedStatus, error: string | null): void;
  markSteering(deliveryId: string, turnId: string): void;
  restoreUnsteered(deliveryId: string, turnId: string): void;
  moveSteerToTurn(agentId: string, turnId: string): boolean;
  markSteerFallback(deliveryId: string, fallback: QueueSteerFallback): void;
  restoreQueued(deliveryId: string): void;
  requeueFailed(deliveryId: string): void;
  requeueRefused(deliveryId: string, continuation: UsageLimitContinuation | null, finished: boolean): void;
  requeueAfterRestart(deliveryId: string, routineRetry: boolean): boolean;
  requeueForPlan(deliveryId: string, turnId: string): void;
  markContinuationRecapsSent(
    facts: MailboxFacts | null,
    agentId: string,
    sentWorkSteps: readonly [string, string][],
    lane: string | null,
  ): FactsRound<null>;
  settlePlanContinuations(
    facts: MailboxFacts | null,
    agentId: string,
    lane: { taskId: string | null | undefined },
  ): FactsRound<string[]>;
}

export interface MailboxExactWrites {
  persistWithConversation(
    instance: number,
    ids: readonly string[],
    changes: WriterCommands["persistConversationChanges"][0] | null,
  ): WriterCommands["persistConversationChanges"][1] | null;
}
