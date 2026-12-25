import { randomUUID } from "node:crypto";
import { mkdir, readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import type { ImageSize } from "@openbot/contracts/image-size";
import type {
  AgentRuntimeWorkItem,
  AttachmentDataInput,
  AttachmentSummary,
  ConversationMessage,
  ConversationMessageSender,
  ConversationReaction,
  ConversationReactionActor,
  ConversationSnapshot,
  DraftAttachment,
  MessageReaction,
  QueueDelivery,
  QueueDeliveryStatus,
  QueuedMessageReceipt,
  QueueSnapshot,
  QueueSteerFallback,
} from "@openbot/contracts/ipc";
import {
  AGENT_RUNTIME_ATTENTION_LIMIT,
  AGENT_RUNTIME_TEXT_LIMIT,
  AGENT_RUNTIME_WORKING_ITEMS_LIMIT,
} from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { QueueEditRejectedError } from "@openbot/contracts/team-protocol/queue-edit-v1";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { Effect, Result } from "effect";
import { isEmptyStoredFile, parseStoredJson } from "./atomic-json-file";
import {
  AttachmentFiles,
  type ExportedAttachmentFile,
  type GeneratedAttachmentSource,
  type StoredAttachment,
  type StoredDraft,
  type StoredGeneratedAttachment,
  toAttachmentSummary,
} from "./attachment-files";
import type { WriterCommands } from "./database/conversation-writer-native-types";
import { withTransaction } from "./database/sqlite-transaction";
import type {
  AwaitedThreadRequest,
  ChannelAttachmentsInput,
  CommittedChannelAttachments,
  DeliveryContext,
  EnqueueInput,
  FactsRound,
  FinishedStatus,
  GeneratedBytesInput,
  GeneratedFileInput,
  HistoryRemoval,
  MailboxExactWrites,
  MailboxFacts,
  MailboxInstances,
  MailboxQuestions,
  MailboxStoredFile,
  MailboxWrites,
  ManagedPath,
  MessagingOrigin,
  MessagingReturnRequest,
  MissingRow,
  OutgoingRequest,
  OwnerRemoval,
  QueueEditOutcome,
  StoredDelivery,
  StoredMessage,
  TaskMessage,
  TaskWork,
  UnfinishedTaskDelivery,
  UsageLimitContinuation,
} from "./mailbox-store-types";
import type { NativeRecord } from "./native-protocol-types";
import { attemptNative } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { recordRestartActivity } from "./restart-activity";
import { databaseMethods, exactDatabaseMethods, fileMethods, StoreError, setRefusalError } from "./rust-stores";
import { StoredStateFailure, storedIO, storedSync, toStoredStateFailure } from "./stored-state-effects";

export type { GeneratedAttachmentSource } from "./attachment-files";
export type {
  DeliveryContext,
  MailboxStoredFile,
  MessagingOrigin,
  TeammateRequestSender,
  UsageLimitContinuation,
} from "./mailbox-store-types";

type NewTimes = WriterCommands["persistConversationChanges"][1]["times"];

const logger = createOpenBotLogger("mailbox-store");

export const AUTO_RESULT_KEY_PREFIX = "auto-result:";
export const KEPT_DRAFT_SWEEP_INTERVAL_MS = 60 * 60_000;
export const MAILBOX_CONVERSATION_MESSAGE_LIMIT = 100;
export const QUEUE_EDIT_HOLD_MS = 10 * 60_000;
export const MESSAGING_LANE = "\u0001messaging";
export const channelLane = (channelId: string): string => `\u0001channel:${channelId}`;

export const messageFiles = (message: StoredMessage): StoredAttachment[] =>
  message.voiceRecording ? [...message.attachments, message.voiceRecording] : [...message.attachments];

setRefusalError("queueEditRejected", (text) => new QueueEditRejectedError(text));
setRefusalError("attachmentDraftGone", (draftId) => {
  logger.warn("A message used an attachment draft that no longer exists.", { draftId });
  return new Error(sourceText("error.backend.attachmentDraftGone"));
});

const mailboxes = fileMethods<MailboxInstances>("mailbox");

const unusedMailboxes = new FinalizationRegistry<number>((instance) => {
  attemptNative(() => mailboxes.remove(instance));
});

const wellFormedKey = (key: string): string => (/\p{Surrogate}/u.test(key) ? JSON.stringify(key).slice(1, -1) : key);

const heldAfter = () => Date.now() - QUEUE_EDIT_HOLD_MS;

const isMissingFile = (error: unknown) => isDynamicRecord(error) && error.code === "ENOENT";

const answered = <Value>(operation: () => Value) => storedSync(operation).pipe(Effect.uninterruptible);

const changed = (operation: () => void) => answered(operation).pipe(Effect.asVoid);

function setNewTimes(messages: readonly ConversationMessage[], times: NewTimes): void {
  for (const { index, createdAt } of times) {
    const message = messages[index];
    if (message) message.createdAt = createdAt;
  }
}

const movedTimes = (error: unknown): NewTimes =>
  error instanceof StoreError && isDynamicRecord(error.data) && Array.isArray(error.data.times) ? error.data.times : [];

function logMissingRows(missing: readonly MissingRow[]): void {
  for (const row of missing) {
    logger.warn("A mailbox delivery whose message is missing was left out of a list.", { ...row });
  }
}

export class MailboxStore {
  readonly #legacyPath: string;
  readonly #files: AttachmentFiles;
  readonly #database: OpenBotDatabase;
  readonly #instance = mailboxes.create();
  readonly #ask = fileMethods<MailboxQuestions>("mailbox", this.#instance);
  readonly #write: MailboxWrites;
  readonly #writeExact: MailboxExactWrites;
  #usesMessagingLane: (agentId: string, linkId: string) => boolean = () => true;
  #runsInProvider: (agentId: string, taskId: string) => boolean = () => false;

  constructor(userDataPath: string, sharedRoot: string, database: OpenBotDatabase) {
    this.#legacyPath = join(userDataPath, "mailbox.json");
    this.#files = new AttachmentFiles({ userDataPath, sharedRoot });
    this.#database = database;
    this.#write = databaseMethods<MailboxWrites>("mailbox", database, this.#instance);
    this.#writeExact = exactDatabaseMethods<MailboxExactWrites>("mailbox", database);
    unusedMailboxes.register(this, this.#instance);
  }

  #withFacts<Value>(ask: (facts: MailboxFacts | null) => FactsRound<Value>): Value {
    const facts: MailboxFacts = { lanes: [], tasks: [] };
    let round = ask(null);
    while ("needs" in round) {
      const { lanes, tasks } = round.needs;
      for (const [agentId, linkId] of lanes) {
        facts.lanes.push([agentId, linkId, this.inMessagingLane(agentId, linkId)]);
      }
      for (const [agentId, taskId] of tasks) {
        facts.tasks.push([agentId, taskId, this.taskRunsInProvider(agentId, taskId)]);
      }
      round = ask(facts);
    }
    return round.answer;
  }

  #holdingDrafts<Value, Failure>(draftIds: readonly string[], effect: Effect.Effect<Value, Failure>) {
    const held = [...draftIds];
    if (held.length === 0) return effect.pipe(Effect.uninterruptible);
    return Effect.suspend(() => {
      this.#ask.holdDrafts(held);
      return effect.pipe(Effect.ensuring(Effect.sync(() => this.#ask.releaseDrafts(held))));
    }).pipe(Effect.uninterruptible);
  }

  #removeTransfers(...transferIds: string[]) {
    return Effect.forEach(transferIds, (id) => this.#files.remove(this.#files.transferRoot(id)), {
      discard: true,
    }).pipe(toStoredStateFailure);
  }

  #removeFileFolders(files: readonly StoredAttachment[]) {
    return this.#files.removeAttachmentDirectories(files.map(({ path }) => path)).pipe(toStoredStateFailure);
  }

  #dropDraftFolders(drafts: readonly StoredDraft[]) {
    return this.#files.removeAttachmentDirectories(drafts.map(({ path }) => path)).pipe(Effect.ignore);
  }

  readonly #drainFileDeletions = Effect.fn("MailboxStore.drainFileDeletionOutbox")(function* (this: MailboxStore) {
    const pending = yield* storedSync(() => this.#database.pendingFileDeletions());
    for (const { id, path } of pending) {
      const removed = yield* this.#files
        .remove(path)
        .pipe(
          toStoredStateFailure,
          Effect.andThen(storedSync(() => this.#database.completeFileDeletion(id))),
          Effect.result,
        );
      if (Result.isSuccess(removed)) continue;
      const { cause } = removed.failure;
      yield* storedSync(() =>
        this.#database.failFileDeletion(id, cause instanceof Error ? cause.message : String(cause)),
      );
    }
  }, Effect.uninterruptible);

  readonly #managedPaths = Effect.fn("MailboxStore.managedPaths")(function* (
    this: MailboxStore,
    paths: readonly string[],
  ) {
    const managed: ManagedPath[] = [];
    for (const path of paths) {
      managed.push([path, yield* this.#files.managedTransferFile(path).pipe(toStoredStateFailure)]);
    }
    return managed;
  });

  readonly #importLegacyFile = Effect.fn("MailboxStore.importLegacyFile")(function* (this: MailboxStore) {
    const loaded = yield* storedIO(() => readFile(this.#legacyPath, "utf8")).pipe(Effect.result);
    if (Result.isFailure(loaded) && !isMissingFile(loaded.failure.cause)) return yield* loaded.failure;
    const text = Result.isSuccess(loaded) && !isEmptyStoredFile(loaded.success) ? loaded.success : null;
    yield* storedSync(() =>
      this.#write.readLegacy(
        text === null ? null : parseStoredJson(this.#legacyPath, text, (state) => state ?? "no mailbox"),
      ),
    );
    yield* this.#database.backupLegacyFile(this.#legacyPath);
    yield* storedSync(() => this.#write.importLegacy());
  });

  initialize = Effect.fn("MailboxStore.initialize")(function* (this: MailboxStore) {
    if (this.#ask.isInitialized()) return;
    const folder = storedIO(() => mkdir(dirname(this.#legacyPath), { recursive: true, mode: 0o700 }));
    yield* Effect.all([folder, this.#files.initialize().pipe(toStoredStateFailure)], { concurrency: "unbounded" });
    yield* this.#database.initialize();
    const { stored, skippedRows } = yield* storedSync(() => this.#write.load());
    if (skippedRows.length > 0) {
      logger.warn("Stored mailbox rows that OpenBot cannot read were left out.", { skippedRows });
    }
    if (!stored) yield* this.#importLegacyFile();
    const { keptDraftIds } = yield* storedSync(() => this.#write.clearDrafts(Date.now()));
    const skippedDraftIds = skippedRows.flatMap(({ kind, id }) => (kind === "draft" && id ? [id] : []));
    yield* this.#files.resetDrafts([...keptDraftIds, ...skippedDraftIds]).pipe(toStoredStateFailure);
    yield* this.#drainFileDeletions();
    this.#ask.markInitialized();
  }, Effect.uninterruptible).bind(this);

  restorePersistedState(): void {
    this.#write.restore();
  }

  savedStateGeneration(): number | null {
    return this.#ask.savedStateGeneration();
  }

  prepareAttachments = (paths: string[]) => this.prepareImportedAttachments(paths, []);

  prepareImportedAttachments = Effect.fn("MailboxStore.prepareImportedAttachments")(function* (
    this: MailboxStore,
    paths: string[],
    data: AttachmentDataInput[],
    options: { voiceRecording?: boolean; preserveOnRestart?: boolean } = {},
  ) {
    const count = paths.length + data.length;
    const none: DraftAttachment[] = [];
    if (count === 0) return none;
    yield* storedSync(() => this.#ask.checkNewDrafts(count));
    const prepared = yield* this.#files.prepareDrafts(paths, data, options).pipe(toStoredStateFailure);
    const drafts = options.preserveOnRestart
      ? prepared.map((draft) => ({ ...draft, preserveOnRestart: true }))
      : prepared;
    yield* storedSync(() => this.#write.addDrafts(drafts)).pipe(Effect.tapError(() => this.#removeFileFolders(drafts)));
    return drafts.map(toAttachmentSummary);
  }, Effect.uninterruptible).bind(this);

  keepDraft = Effect.fn("MailboxStore.keepDraft")(function* (
    this: MailboxStore,
    id: string,
    types: ReadonlySet<string>,
  ) {
    const draft = this.#ask.draft(id);
    if (!draft) return "missing";
    if (!types.has(draft.mimeType)) return "type";
    const source = yield* this.#files.resolveDraft(draft);
    if (!source) return "missing";
    const { path: sourcePath, name, mimeType } = source;
    const kept = yield* this.storeGeneratedAttachment({ sourcePath, name, mimeType });
    yield* this.discardDraft(id);
    return kept;
  }, Effect.uninterruptible).bind(this);

  draftFile = Effect.fn("MailboxStore.draftFile")(function* (this: MailboxStore, id: string) {
    const draft = this.#ask.draft(id);
    if (!draft) return null;
    const source = yield* this.#files.resolveDraft(draft);
    return source ? { path: source.path, name: source.name, mimeType: source.mimeType, size: draft.size } : null;
  }).bind(this);

  discardDraft = Effect.fn("MailboxStore.discardDraft")(function* (this: MailboxStore, id: string) {
    const path = yield* storedSync(() => this.#write.discardDraft(id));
    if (path !== null) yield* this.#files.removeAttachmentDirectories([path]).pipe(toStoredStateFailure);
  }, Effect.uninterruptible).bind(this);

  sweepExpiredDrafts = Effect.fn("MailboxStore.sweepExpiredDrafts")(function* (this: MailboxStore) {
    for (const id of this.#ask.expiredDraftIds(Date.now())) {
      if (this.#ask.isDraftFree(id)) yield* this.discardDraft(id);
    }
  }).bind(this);

  draftName(draftId: string): string | null {
    return this.#ask.draftName(draftId);
  }

  blockAgentDeliveries(agentId: string): () => void {
    this.#ask.blockAgent(agentId);
    return () => this.#ask.unblockAgent(agentId);
  }

  prepareDelivery(agentIds: string[]): () => void {
    const versions = this.#ask.gateVersions(agentIds);
    const check = () => this.#ask.checkGate(agentIds, versions);
    check();
    return check;
  }

  receiptForKey(key: string): QueuedMessageReceipt | null {
    return this.#ask.receiptForKey(wellFormedKey(key));
  }

  taskIdForKey(key: string): string | null {
    return this.#ask.taskIdForKey(wellFormedKey(key));
  }

  deliveryForKey(key: string): DeliveryContext | null {
    return this.#ask.deliveryForKey(wellFormedKey(key));
  }

  forgetIdempotencyKeys(prefix: string, createdBefore: Date): void {
    this.#ask.forgetIdempotencyKeys(prefix, createdBefore.getTime());
  }

  forgetIdempotencyKey(key: string): void {
    this.#ask.forgetIdempotencyKey(wellFormedKey(key));
  }

  enqueue = (input: EnqueueInput) => {
    const { draftIds = [], voiceRecordingDraftId, idempotencyKey } = input;
    const held = voiceRecordingDraftId === undefined ? draftIds : [...draftIds, voiceRecordingDraftId];
    const send = idempotencyKey ? { ...input, idempotencyKey: wellFormedKey(idempotencyKey) } : input;
    return this.#holdingDrafts(held, this.#send(send));
  };

  readonly #send = Effect.fn("MailboxStore.enqueue")(function* (this: MailboxStore, input: EnqueueInput) {
    const planned = yield* storedSync(() => this.#ask.planEnqueue(input));
    if (planned.receipt) return planned.receipt;
    const { plan } = planned;
    const { messageId, voiceTransferId, recipients, createdAt, voicePath, voiceDraft } = plan;
    const copy = (transferId: string, paths: string[]) =>
      this.#files
        .commitMessageTransfer(transferId, input.sender, recipients, messageId, createdAt, paths)
        .pipe(toStoredStateFailure);
    const attachments = yield* copy(messageId, plan.sourcePaths);
    const removeTransfers = () => this.#removeTransfers(messageId, voiceTransferId);
    const [voice] = voicePath ? yield* copy(voiceTransferId, [voicePath]).pipe(Effect.tapError(removeTransfers)) : [];
    const receipt = yield* storedSync(() => {
      this.#ask.checkGate(recipients, plan.gateVersions);
      recordRestartActivity();
      return this.#write.commitEnqueue(input, plan, attachments, voice ?? null);
    }).pipe(Effect.tapError(removeTransfers));
    yield* this.#dropDraftFolders(voiceDraft ? [...plan.drafts, voiceDraft] : plan.drafts);
    return receipt;
  });

  commitChannelAttachments = ({ assertOpen, ...input }: ChannelAttachmentsInput & { assertOpen?: () => void }) =>
    this.#holdingDrafts(input.draftIds, this.#sendToChannel(input, assertOpen));

  readonly #sendToChannel = Effect.fn("MailboxStore.commitChannelAttachments")(function* (
    this: MailboxStore,
    input: ChannelAttachmentsInput,
    assertOpen?: () => void,
  ) {
    const { messageId } = input;
    const plan = yield* storedSync(() => this.#ask.planChannelAttachments(input));
    const attachments = yield* this.#files
      .commitMessageTransfer(messageId, plan.sender, [], messageId, plan.createdAt, plan.sourcePaths)
      .pipe(toStoredStateFailure);
    const { text } = yield* storedSync(() => {
      assertOpen?.();
      return this.#write.commitChannelAttachments(input, plan, attachments);
    }).pipe(Effect.tapError(() => this.#removeTransfers(messageId)));
    const committed: CommittedChannelAttachments = {
      text,
      attachments: attachments.map(toAttachmentSummary),
      accept: this.#dropDraftFolders(plan.drafts),
      revert: storedSync(() => this.#write.revertChannelAttachments(messageId, plan.drafts)).pipe(
        Effect.andThen(this.#removeTransfers(messageId).pipe(Effect.ignore)),
        Effect.uninterruptible,
      ),
    };
    return committed;
  });

  answerFailedRequest = Effect.fn("MailboxStore.answerFailedRequest")(function* (
    this: MailboxStore,
    deliveryId: string,
    taskOpen: (taskId: string) => boolean,
    agentExists: (agentId: string) => boolean,
    recovered = false,
    temporary = false,
  ) {
    const plan = this.#ask.planFailedRequest(deliveryId, recovered, temporary);
    if (!plan || !agentExists(plan.requesterId)) return null;
    const { requesterId, answerTaskId, input } = plan;
    yield* this.enqueue(answerTaskId && taskOpen(answerTaskId) ? { ...input, taskId: answerTaskId } : input);
    return requesterId;
  }, Effect.uninterruptible).bind(this);

  listQueue(agentId: string): QueueSnapshot {
    const { snapshot, missing } = this.#ask.listQueue(agentId);
    logMissingRows(missing);
    return snapshot;
  }

  listActiveQueues(agentIds: readonly string[], failedTurns: ReadonlyMap<string, string>): QueueSnapshot[] {
    const { snapshots, missing } = this.#ask.listActiveQueues(agentIds, [...failedTurns]);
    logMissingRows(missing);
    return snapshots;
  }

  listRuntimeWork(agentIds: readonly string[], failedTurns: ReadonlyMap<string, string>): AgentRuntimeWorkItem[] {
    const { error, items, missing } = this.#ask.listRuntimeWork(
      agentIds,
      [...failedTurns],
      AGENT_RUNTIME_ATTENTION_LIMIT,
      AGENT_RUNTIME_WORKING_ITEMS_LIMIT,
      AGENT_RUNTIME_TEXT_LIMIT,
    );
    logMissingRows(missing);
    if (error !== null) throw new Error(error);
    return items;
  }

  senderAgentIdsForRecipient(agentId: string): string[] {
    const { agents, missing } = this.#ask.senderAgentIdsForRecipient(agentId);
    logMissingRows(missing);
    return agents;
  }

  queuedExecutionDeliveryIds(agentId: string): string[] {
    return this.#ask.queuedExecutionDeliveryIds(agentId);
  }

  taskRoutineDeliveries(agentId: string): QueueDelivery[] {
    return this.#ask.taskRoutineDeliveries(agentId);
  }

  openWelcomeDelivery(agentId: string): Pick<StoredDelivery, "id" | "status" | "turnId"> | undefined {
    return this.#ask.openWelcomeDelivery(agentId) ?? undefined;
  }

  isWelcomeDelivery(deliveryId: string): boolean {
    return this.#ask.isWelcomeDelivery(deliveryId);
  }

  isAgentSetupDelivery(deliveryId: string): boolean {
    return this.#ask.isAgentSetupDelivery(deliveryId);
  }

  nextQueued(agentId: string, taskId: string | null = null): DeliveryContext | null {
    const after = heldAfter();
    return this.#withFacts((facts) => this.#ask.nextQueued(facts, agentId, taskId, after));
  }

  repliesToStartWith(deliveryId: string): DeliveryContext[] {
    const after = heldAfter();
    return this.#withFacts((facts) => this.#ask.repliesToStartWith(facts, deliveryId, after));
  }

  userMessagesToStartWith(deliveryId: string): DeliveryContext[] {
    const after = heldAfter();
    return this.#withFacts((facts) => this.#ask.userMessagesToStartWith(facts, deliveryId, after));
  }

  ownTaskReportsToStartWith(deliveryId: string): DeliveryContext[] {
    const after = heldAfter();
    return this.#withFacts((facts) => this.#ask.ownTaskReportsToStartWith(facts, deliveryId, after));
  }

  planContinuationsToStartWith(deliveryId: string): DeliveryContext[] {
    return this.#withFacts((facts) => this.#ask.planContinuationsToStartWith(facts, deliveryId));
  }

  agentsWithEditHolds(): string[] {
    return this.#ask.agentsWithEditHolds(heldAfter());
  }

  queuedDeliveryIds(agentId: string): string[] {
    return this.#ask.queuedDeliveryIds(agentId);
  }

  queuedPositions(): Map<string, number> {
    return new Map(this.#ask.queuedPositions());
  }

  hasUnfinishedDelivery(agentId: string): boolean {
    return this.#ask.hasUnfinishedDelivery(agentId);
  }

  hasQueuedDelivery(agentId: string): boolean {
    return this.#ask.hasQueuedDelivery(agentId);
  }

  hasStartedDelivery(agentId: string): boolean {
    return this.#ask.hasStartedDelivery(agentId);
  }

  unresolvedAgentIds(): Set<string> {
    return new Set(this.#ask.unresolvedAgentIds());
  }

  unresolvedDeliveries(): DeliveryContext[] {
    return this.#ask.unresolvedDeliveries();
  }

  useMessagingLane(uses: (agentId: string, linkId: string) => boolean): void {
    this.#usesMessagingLane = uses;
  }

  inMessagingLane(agentId: string, linkId: string): boolean {
    return this.#usesMessagingLane(agentId, linkId);
  }

  useTaskRunsInProvider(probe: (agentId: string, taskId: string) => boolean): void {
    this.#runsInProvider = probe;
  }

  taskRunsInProvider(agentId: string, taskId: string): boolean {
    return this.#runsInProvider(agentId, taskId);
  }

  laneIdForDelivery(deliveryId: string): string | null {
    return this.#withFacts((facts) => this.#ask.laneIdForDelivery(facts, deliveryId));
  }

  channelLanes(agentId: string, queuedOnly = false): string[] {
    return this.#withFacts((facts) => this.#ask.channelLanes(facts, agentId, queuedOnly));
  }

  sideLanes(agentId: string, queuedOnly = false): string[] {
    return this.#withFacts((facts) => this.#ask.sideLanes(facts, agentId, queuedOnly));
  }

  laneActive(agentId: string, taskId: string | null): boolean {
    return this.#withFacts((facts) => this.#ask.laneActive(facts, agentId, taskId));
  }

  laneRunningTurnIds(agentId: string, taskId: string | null): string[] {
    return this.#withFacts((facts) => this.#ask.laneRunningTurnIds(facts, agentId, taskId));
  }

  laneQueuedIds(agentId: string, taskId: string | null): string[] {
    return this.#withFacts((facts) => this.#ask.laneQueuedIds(facts, agentId, taskId));
  }

  hasUnfinishedDeliveryOutsideTasks(
    agentId: string,
    includeChannels: boolean,
    exceptQueued: readonly string[] = [],
    includeMessaging = true,
  ): boolean {
    return this.#withFacts((facts) =>
      this.#ask.hasUnfinishedDeliveryOutsideTasks(facts, agentId, includeChannels, exceptQueued, includeMessaging),
    );
  }

  queuedTaskIds(agentId: string): string[] {
    return this.#ask.queuedTaskIds(agentId);
  }

  queuedTaskMessages(agentId: string, taskId: string, options: { teammateAnswers?: boolean } = {}): TaskMessage[] {
    return this.#ask.queuedTaskMessages(agentId, taskId, options.teammateAnswers !== false);
  }

  taskWork(agentId: string): Map<string, TaskWork> {
    const works = this.#ask.taskWork(agentId);
    return new Map(
      works.map(({ taskId, queuedMessages, queue, active }) => [taskId, { queuedMessages, queue, active }]),
    );
  }

  taskBusy(agentId: string, taskId: string): boolean {
    return this.#ask.taskBusy(agentId, taskId);
  }

  taskAwaitsAgent(agentId: string, taskId: string): boolean {
    return this.#ask.taskAwaitsAgent(agentId, taskId);
  }

  unfinishedTaskDeliveries(): UnfinishedTaskDelivery[] {
    return this.#ask.unfinishedTaskDeliveries();
  }

  messagingOrigin(deliveryId: string): MessagingOrigin | null {
    return this.#ask.messagingOrigin(deliveryId);
  }

  answerReturn(requestIds: readonly string[], recipients: readonly string[]): MessagingOrigin | undefined {
    return this.#ask.answerReturn(requestIds, recipients) ?? undefined;
  }

  answerTaskId(senderAgentId: string, replyToMessageId: string, recipientAgentIds: readonly string[]): string | null {
    return this.#ask.answerTaskId(senderAgentId, replyToMessageId, recipientAgentIds);
  }

  sideThreadWaitsFor(agentId: string, messageId: string): boolean {
    return this.#ask.sideThreadWaitsFor(agentId, messageId);
  }

  pendingMessagingReturns(linkId: string, platformMessageId: string | null): MessagingReturnRequest[] {
    return this.#withFacts((facts) => this.#ask.pendingMessagingReturns(facts, linkId, platformMessageId));
  }

  unresolvedMessagingDeliveries(linkId: string): DeliveryContext[] {
    return this.#ask.unresolvedMessagingDeliveries(linkId);
  }

  awaitedThreadRequests(): AwaitedThreadRequest[] {
    return this.#withFacts((facts) => this.#ask.awaitedThreadRequests(facts));
  }

  taskIdForDelivery(deliveryId: string): string | null {
    return this.#ask.taskIdForDelivery(deliveryId);
  }

  awaitsTeammate(agentId: string, taskId: string | null, turnIds: ReadonlySet<string> | null): boolean {
    const turns = turnIds && [...turnIds];
    return this.#withFacts((facts) => this.#ask.awaitsTeammate(facts, agentId, taskId, turns));
  }

  teammateStillWorks(agentId: string, taskId: string | null): boolean {
    return this.#withFacts((facts) => this.#ask.teammateStillWorks(facts, agentId, taskId));
  }

  taskRequesterIds(taskId: string): string[] {
    return this.#ask.taskRequesterIds(taskId);
  }

  openTeammateRequestIds(agentId: string, turnId: string): string[] {
    return this.#ask.openTeammateRequestIds(agentId, turnId);
  }

  requestsHeldByTask(agentId: string, taskId: string): string[] {
    return this.#ask.requestsHeldByTask(agentId, taskId);
  }

  openRequestsHeldByTask(agentId: string, taskId: string): string[] {
    return this.#ask.openRequestsHeldByTask(agentId, taskId);
  }

  requestsLeftByTask(agentId: string, taskId: string): string[] {
    return this.#withFacts((facts) => this.#ask.requestsLeftByTask(facts, agentId, taskId));
  }

  heldRequestIdsOf(messageId: string): string[] {
    return this.#ask.heldRequestIdsOf(messageId);
  }

  requestSenderAgentId(requestId: string): string | null {
    return this.#ask.requestSenderAgentId(requestId);
  }

  heldByTask(agentId: string, requestId: string, exceptTaskIds: ReadonlySet<string> = new Set()): boolean {
    return this.#withFacts((facts) => this.#ask.heldByTask(facts, agentId, requestId, [...exceptTaskIds]));
  }

  taskStillWorks(agentId: string, taskId: string): boolean {
    return this.#withFacts((facts) => this.#ask.taskStillWorks(facts, agentId, taskId));
  }

  taskAwaitsTeammate(agentId: string, taskId: string): boolean {
    return this.#withFacts((facts) => this.#ask.taskAwaitsTeammate(facts, agentId, taskId));
  }

  unansweredRecipients(requestId: string): string[] {
    return this.#ask.unansweredRecipients(requestId);
  }

  stillWorkingRecipients(agentId: string, requestId: string): string[] {
    return this.#withFacts((facts) => this.#ask.stillWorkingRecipients(facts, agentId, requestId));
  }

  outgoingRequestStatus(delivery: OutgoingRequest, expectsReply: boolean): QueueDeliveryStatus {
    return this.#withFacts((facts) => this.#ask.outgoingRequestStatus(facts, delivery, expectsReply));
  }

  joinsRunningTurn(deliveryId: string): boolean {
    return this.#ask.joinsRunningTurn(deliveryId);
  }

  getDelivery(deliveryId: string): DeliveryContext | null {
    return this.#ask.getDelivery(deliveryId);
  }

  deliveryForProviderMessage(agentId: string, messageId: string): DeliveryContext | null {
    return this.#ask.deliveryForProviderMessage(agentId, messageId);
  }

  deliveryForMessage(messageId: string, recipientAgentId: string): DeliveryContext | null {
    return this.#ask.deliveryForMessage(messageId, recipientAgentId);
  }

  steeredIntoOtherWork(deliveryId: string): boolean {
    return this.#ask.steeredIntoOtherWork(deliveryId);
  }

  findDeliveryByTurn(turnId: string): DeliveryContext | null {
    return this.#ask.findDeliveryByTurn(turnId);
  }

  answersMessagingRequest(agentId: string, turnId: string): boolean {
    return this.#ask.answersMessagingRequest(agentId, turnId);
  }

  messagingRequestOrigin(agentId: string, turnId: string): MessagingOrigin | null {
    return this.#ask.messagingRequestOrigin(agentId, turnId);
  }

  turnServesExternalChat(agentId: string, turnId: string): boolean {
    return this.#ask.turnServesExternalChat(agentId, turnId);
  }

  findDeliveriesByTurn(agentId: string, turnId: string): DeliveryContext[] {
    return this.#ask.findDeliveriesByTurn(agentId, turnId);
  }

  failedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[] {
    return this.#ask.failedDeliveriesOfTurn(agentId, turnId);
  }

  completedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[] {
    return this.#ask.completedDeliveriesOfTurn(agentId, turnId);
  }

  startingDeliveryForAgent(agentId: string, taskId?: string | null): DeliveryContext | null {
    return this.#withFacts((facts) => this.#ask.startingDeliveryForAgent(facts, agentId, { taskId }));
  }

  startingDeliveriesForAgent(agentId: string, taskId?: string | null): DeliveryContext[] {
    return this.#withFacts((facts) => this.#ask.startingDeliveriesForAgent(facts, agentId, { taskId }));
  }

  chainOriginAgentId(messageId: string): string | null {
    return this.#ask.chainOriginAgentId(messageId);
  }

  replyReferenceMessageId(id: string): string | null {
    return this.#ask.replyReferenceMessageId(id);
  }

  answersRequestOf(agentId: string, messageId: string): boolean {
    return this.#ask.answersRequestOf(agentId, messageId);
  }

  userRequestOfReply(agentId: string, messageId: string): DeliveryContext | null {
    return this.#ask.userRequestOfReply(agentId, messageId);
  }

  followsUpOwnAnswer(delivery: QueueDelivery): boolean {
    return this.#ask.followsUpOwnAnswer(delivery);
  }

  ownRequestOfResult(delivery: QueueDelivery): { createdAt: string; turnId: string } | null {
    return this.#ask.ownRequestOfResult(delivery);
  }

  expectsReply(messageId: string): boolean {
    return this.#ask.expectsReply(messageId);
  }

  senderMember(messageId: string): ConversationMessageSender | undefined {
    return this.#ask.senderMember(messageId) ?? undefined;
  }

  requesterIds(messageId: string): readonly string[] {
    return this.#ask.requesterIds(messageId);
  }

  hasReplyFrom(agentId: string, messageId: string): boolean {
    return this.#ask.hasReplyFrom(agentId, messageId);
  }

  isFirstRequestSinceAsked(agentId: string, teammateId: string, messageId: string): boolean {
    return this.#ask.isFirstRequestSinceAsked(agentId, teammateId, messageId);
  }

  hasOwnReplyFrom(deliveryId: string): boolean {
    return this.#ask.hasOwnReplyFrom(deliveryId);
  }

  answersHandledRequest(deliveryId: string): boolean {
    return this.#ask.answersHandledRequest(deliveryId);
  }

  hasSentResultFor(deliveryId: string): boolean {
    return this.#ask.hasSentResultFor(deliveryId);
  }

  hasAgentMessageFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: ReadonlySet<string>,
  ): boolean {
    return this.#ask.hasAgentMessageFromTurnTo(agentId, turnId, recipientAgentId, [...turnRequestIds]);
  }

  hasAgentReplyOrRequestFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: ReadonlySet<string>,
  ): boolean {
    return this.#ask.hasAgentReplyOrRequestFromTurnTo(agentId, turnId, recipientAgentId, [...turnRequestIds]);
  }

  hasReplyFromTurn(agentId: string, turnId: string, requestId: string, recipientAgentId: string): boolean {
    return this.#ask.hasReplyFromTurn(agentId, turnId, requestId, recipientAgentId);
  }

  sentFromTurn(agentId: string, turnId: string): { recipientAgentIds: string[]; text: string }[] {
    return this.#ask.sentFromTurn(agentId, turnId);
  }

  hasRequestFromTurn(agentId: string, turnId: string): boolean {
    return this.#ask.hasRequestFromTurn(agentId, turnId);
  }

  routineDeliveryOfRequest(agentId: string, requestMessageId: string): DeliveryContext | null {
    return this.#ask.routineDeliveryOfRequest(agentId, requestMessageId);
  }

  routineRunTurns(deliveryId: string): { turnIds: string[]; waiting: boolean } | null {
    return this.#ask.routineRunTurns(deliveryId);
  }

  conversationMessages(
    agentId: string,
    options: { fromCreatedAt?: string; limit?: number } = {},
  ): ConversationMessage[] {
    const most = MAILBOX_CONVERSATION_MESSAGE_LIMIT;
    const limit = Math.max(1, Math.min(options.limit ?? most, most));
    const fromCreatedAt = options.fromCreatedAt ?? null;
    return this.#withFacts((facts) => this.#ask.conversationMessages(facts, agentId, { limit, fromCreatedAt }));
  }

  reactionFor(
    agentId: string,
    messageId: string,
    actor: ConversationReactionActor = { kind: "user" },
  ): MessageReaction | null {
    return this.#ask.reactionFor(agentId, messageId, actor);
  }

  reactionsFor(agentId: string): Map<string, ConversationReaction[]> {
    return new Map(this.#ask.reactionsFor(agentId));
  }

  setReaction = (agentId: string, messageId: string, actor: ConversationReactionActor, emoji: MessageReaction | null) =>
    changed(() => this.#write.setReaction(agentId, messageId, actor, emoji));

  markStarting = (deliveryId: string) => changed(() => this.#write.markStarting(deliveryId, heldAfter()));

  markRunning = (deliveryId: string, turnId: string) => changed(() => this.#write.markRunning(deliveryId, turnId));

  markTerminal = (deliveryId: string, status: FinishedStatus, error: string | null = null) =>
    changed(() => this.#write.markTerminal(deliveryId, status, error === null ? null : redactText(error)));

  markSteering = (deliveryId: string, turnId: string) => changed(() => this.#write.markSteering(deliveryId, turnId));

  restoreUnsteered = (deliveryId: string, turnId: string) =>
    changed(() => this.#write.restoreUnsteered(deliveryId, turnId));

  moveSteerToTurn = (agentId: string, turnId: string) => answered(() => this.#write.moveSteerToTurn(agentId, turnId));

  markSteerFallback = (deliveryId: string, steerFallback: QueueSteerFallback) =>
    changed(() => this.#write.markSteerFallback(deliveryId, steerFallback));

  restoreQueued = (deliveryId: string) => changed(() => this.#write.restoreQueued(deliveryId));

  requeueFailed = (deliveryId: string) => changed(() => this.#write.requeueFailed(deliveryId));

  requeueRefused = (deliveryId: string, resumeAfterUsageLimit?: UsageLimitContinuation, finished = false) =>
    changed(() => this.#write.requeueRefused(deliveryId, resumeAfterUsageLimit ?? null, finished));

  requeueAfterRestart = (deliveryId: string, routineRetry: boolean) =>
    answered(() => this.#write.requeueAfterRestart(deliveryId, routineRetry));

  requeueForPlan = (deliveryId: string, turnId: string) =>
    changed(() => this.#write.requeueForPlan(deliveryId, turnId));

  markContinuationRecapsSent = (agentId: string, sentWorkSteps: ReadonlyMap<string, string>, lane: string | null) =>
    changed(() => {
      this.#withFacts((facts) => this.#write.markContinuationRecapsSent(facts, agentId, [...sentWorkSteps], lane));
    });

  settlePlanContinuations = (agentId: string, taskId?: string | null) =>
    answered(() => this.#withFacts((facts) => this.#write.settlePlanContinuations(facts, agentId, { taskId })));

  moveToTask = (agentId: string, deliveryId: string, taskId: string) =>
    changed(() => this.#write.moveToTask(agentId, deliveryId, taskId));

  returnTaskAnswers = (agentId: string, taskId: string) =>
    answered(() => this.#write.returnTaskAnswers(agentId, taskId));

  reorderQueue = (agentId: string, deliveryIds: string[]) =>
    changed(() => this.#write.reorderQueue(agentId, deliveryIds));

  cancel = (agentId: string, deliveryId: string) => changed(() => this.cancelNow(agentId, deliveryId));

  cancelNow(agentId: string, deliveryId: string): void {
    this.#write.cancelQueued(agentId, deliveryId);
  }

  beginQueueEdit(agentId: string, deliveryId: string, editId: string): void {
    this.#write.beginQueueEdit(agentId, deliveryId, editId, Date.now());
  }

  retainQueueEditAttachments(agentId: string, deliveryId: string, editId: string, draftIds: string[]): void {
    this.#write.retainQueueEditAttachments(agentId, deliveryId, editId, draftIds);
  }

  finishQueueEdit(agentId: string, deliveryId: string, editId: string): void {
    this.#write.finishQueueEdit(agentId, deliveryId, editId);
  }

  finishedQueueEditAction(agentId: string, deliveryId: string, editId: string): QueueEditOutcome | undefined {
    return this.#ask.finishedQueueEditAction(agentId, deliveryId, editId) ?? undefined;
  }

  matchesFinishedQueueSave(
    agentId: string,
    deliveryId: string,
    editId: string,
    text: string,
    keepAttachmentIds: string[],
    attachmentDraftIds: string[],
  ): boolean {
    return this.#ask.matchesFinishedQueueSave(agentId, deliveryId, editId, text, keepAttachmentIds, attachmentDraftIds);
  }

  updateQueuedMessage = (
    agentId: string,
    deliveryId: string,
    text: string,
    keepAttachmentIds: string[],
    attachmentDraftIds: string[],
    editId?: string,
    sender?: ConversationMessageSender,
  ) => {
    const edit = [agentId, deliveryId, text, keepAttachmentIds, attachmentDraftIds, editId ?? null] as const;
    const save = this.#holdingDrafts(attachmentDraftIds, this.#saveQueuedMessage(edit, sender ?? null));
    const end = Effect.sync(() => this.#ask.endQueuedUpdate(deliveryId));
    return storedSync(() => this.#ask.startQueuedUpdate(deliveryId)).pipe(
      Effect.andThen(save.pipe(Effect.ensuring(end))),
      Effect.uninterruptible,
    );
  };

  readonly #saveQueuedMessage = Effect.fn("MailboxStore.updateQueuedMessage")(function* (
    this: MailboxStore,
    edit: Readonly<Parameters<MailboxQuestions["planQueuedUpdate"]>>,
    editor: ConversationMessageSender | null,
  ) {
    const plan = yield* storedSync(() => this.#ask.planQueuedUpdate(...edit));
    const { transferId, sender, recipients, messageId, createdAt, draftPaths, drafts } = plan;
    const attachments = yield* this.#files
      .commitMessageTransfer(transferId, sender, recipients, messageId, createdAt, draftPaths)
      .pipe(toStoredStateFailure);
    yield* storedSync(() => this.#write.commitQueuedUpdate(...edit, editor, plan, attachments)).pipe(
      Effect.tapError(() => this.#removeTransfers(transferId)),
    );
    yield* this.#removeFileFolders(drafts);
    yield* this.#drainFileDeletions();
  });

  deleteTaskMessages = (agentId: string, taskId: string) =>
    this.#deleteHistory({ kind: "task", agentId, taskId }, `mailbox:thread-deleted:${taskId}`).pipe(Effect.asVoid);

  deleteShownMessage = (agentId: string, shownMessageId: string) =>
    this.deleteShownMessages(agentId, [shownMessageId], `mailbox:message-deleted:${agentId}:${shownMessageId}`);

  deleteShownMessages = (
    agentId: string,
    shownMessageIds: readonly string[],
    commandPrefix = `mailbox:history-deleted:${agentId}`,
  ) => this.#deleteHistory({ kind: "shown", agentId, ids: [...shownMessageIds] }, commandPrefix);

  deleteChannelMessageCopy = (channelId: string, messageId: string) =>
    this.deleteChannelMessageCopies(
      channelId,
      [messageId],
      `mailbox:channel-message-deleted:${channelId}:${messageId}`,
    );

  deleteChannelMessageCopies = (
    channelId: string,
    messageIds: readonly string[] | "all",
    commandPrefix = `mailbox:channel-history-deleted:${channelId}`,
  ) => {
    const ids = messageIds === "all" ? null : [...messageIds];
    return this.#deleteHistory({ kind: "copies", channelId, ids }, commandPrefix).pipe(Effect.asVoid);
  };

  readonly #deleteHistory = Effect.fn("MailboxStore.deleteHistory")(function* (
    this: MailboxStore,
    target: HistoryRemoval,
    commandPrefix: string,
  ) {
    const { state, paths } = yield* storedSync(() => this.#ask.planRemoval(target));
    if (state === "busy") return "busy";
    if (state === "nothing") return "deleted";
    const managed = yield* this.#managedPaths(paths);
    const { result, written } = yield* storedSync(() => this.#write.commitRemoval(target, commandPrefix, managed));
    if (written) yield* this.#drainFileDeletions();
    return result;
  }, Effect.uninterruptible);

  deleteAgentData = (agentId: string, channelThreadIds: readonly string[] = []) =>
    this.#deleteOwner({ kind: "agent", agentId, threadIds: channelThreadIds });

  deleteChannelData = (channelId: string, threadIds: readonly string[] = []) =>
    this.#deleteOwner({ kind: "channel", channelId, threadIds });

  readonly #deleteOwner = Effect.fn("MailboxStore.deleteOwner")(function* (this: MailboxStore, target: OwnerRemoval) {
    yield* storedSync(() => this.#write.commitOwnerRemoval(target, this.#ownerFolders(target)));
    yield* this.#drainFileDeletions();
  }, Effect.uninterruptible);

  #ownerFolders(target: OwnerRemoval): string[] {
    const { messages, generated } = this.#ask.planOwnerRemoval(target);
    const present = (folder: string | null) => (folder ? [folder] : []);
    const fileFolders = (paths: readonly string[]) =>
      paths.flatMap((path) => present(this.#files.transferRootForPath(path)));
    const generatedFolders = generated.flatMap((path) => present(this.#files.generatedRootForPath(path)));
    if (target.kind === "channel") {
      const folders = messages.flatMap(({ id, paths }) => [this.#files.transferRoot(id), ...fileFolders(paths)]);
      return [...new Set([...folders, ...generatedFolders])];
    }
    const folders = messages.flatMap(({ paths }) => fileFolders(paths));
    const messageFolders = messages.map(({ id }) => this.#files.transferRoot(id));
    return [...new Set([...folders, ...messageFolders]), ...generatedFolders];
  }

  resolveAttachment = Effect.fn("MailboxStore.resolveAttachment")(function* (this: MailboxStore, id: string) {
    const located = yield* storedSync(() => this.#ask.locateAttachment(id));
    if (!located) return null;
    return yield* located.kind === "draft"
      ? this.#files.resolveDraft(located.draft)
      : this.#files.resolveTransfer(located.attachment);
  }, Effect.uninterruptible).bind(this);

  listStoredFiles(): MailboxStoredFile[] {
    return this.#ask.listStoredFiles();
  }

  deleteStoredFile = Effect.fn("MailboxStore.deleteStoredFile")(function* (this: MailboxStore, fileId: string) {
    const managed = yield* this.#managedPaths(yield* storedSync(() => this.#ask.planFileDeletion(fileId)));
    yield* storedSync(() => this.#write.commitFileDeletion(fileId, managed));
    yield* this.#drainFileDeletions();
  }, Effect.uninterruptible).bind(this);

  verifyDeliveryAttachments = Effect.fn("MailboxStore.verifyDeliveryAttachments")(function* (
    this: MailboxStore,
    deliveryId: string,
  ) {
    for (const file of yield* storedSync(() => this.#ask.filesOfDelivery(deliveryId))) {
      if (yield* this.#files.resolveTransfer(file)) continue;
      const cause = new Error(sourceText("error.backend.managedAttachmentChanged", { name: file.name }));
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);

  stageGeneratedAttachments = Effect.fn("MailboxStore.stageGeneratedAttachments")(function* (
    this: MailboxStore,
    input: { sources: GeneratedAttachmentSource[]; ownerAgentId?: string; ownerThreadId?: string | null },
  ) {
    const files = yield* this.#files.stageGenerated(input).pipe(toStoredStateFailure);
    return yield* storedSync(() => this.#stage(files));
  }, Effect.uninterruptible).bind(this);

  stageGeneratedBytes = (input: GeneratedBytesInput) => this.#stageOne(input);

  stageGeneratedCopy = (input: NativeRecord<"MailboxStoreStageGeneratedCopyInput">) => this.#stageOne(input);

  readonly #stageOne = Effect.fn("MailboxStore.stageGenerated")(function* (
    this: MailboxStore,
    input: GeneratedFileInput,
  ) {
    const file = yield* this.#files.storeGenerated(input).pipe(toStoredStateFailure);
    this.#stage([file]);
    return toAttachmentSummary(file);
  }, Effect.uninterruptible);

  #stage(files: StoredGeneratedAttachment[]): AttachmentSummary[] {
    this.#ask.stageFiles(files);
    return files.map(toAttachmentSummary);
  }

  discardStagedGeneratedAttachments = Effect.fn("MailboxStore.discardStagedGeneratedAttachments")(function* (
    this: MailboxStore,
    attachmentIds: string[],
  ) {
    const removed = yield* storedSync(() => this.#ask.takeStaged(attachmentIds));
    if (removed.length > 0) yield* this.#files.discardGenerated(removed).pipe(toStoredStateFailure);
  }, Effect.uninterruptible).bind(this);

  persistGeneratedAttachmentsWithConversation(
    snapshot: ConversationSnapshot,
    eventType: string,
    detail: unknown,
    attachmentIds: string[],
  ): ConversationSnapshot {
    const { agentId, threadId, activeTurnId, messages } = snapshot;
    const changedMessages = messages.filter(({ attachments }) =>
      attachments?.some(({ id }) => attachmentIds.includes(id)),
    );
    const commandId = `conversation:${eventType}:${randomUUID()}`;
    const changes = threadId
      ? { agentId, threadId, activeTurnId, changedMessages, eventType, detail, commandId }
      : null;
    try {
      const written = this.#writeExact.persistWithConversation(this.#instance, attachmentIds, changes);
      if (!written) return structuredClone(snapshot);
      setNewTimes(changedMessages, written.times);
      return { ...structuredClone(snapshot), revision: written.revision };
    } catch (error) {
      setNewTimes(changedMessages, movedTimes(error));
      throw error;
    }
  }

  persistGeneratedAttachmentsWith<Value>(
    attachmentIds: readonly string[],
    eventType: string,
    write: () => Value,
  ): Value {
    if (attachmentIds.length === 0) return write();
    this.#ask.checkStaged(attachmentIds);
    try {
      const result = withTransaction(this.#database.connection, () => {
        this.#write.beginBatch(attachmentIds, eventType);
        return write();
      });
      this.#ask.acceptBatch(attachmentIds);
      return result;
    } catch (error) {
      this.#ask.revertBatch(attachmentIds);
      throw error;
    }
  }

  storeGeneratedAttachment = Effect.fn("MailboxStore.storeGeneratedAttachment")(function* (
    this: MailboxStore,
    input: GeneratedFileInput,
  ) {
    const file = yield* this.#files.storeGenerated(input).pipe(toStoredStateFailure);
    yield* storedSync(() => this.#write.addGenerated(file)).pipe(
      Effect.tapError(() => this.#removeFileFolders([file])),
    );
    return toAttachmentSummary(file);
  }, Effect.uninterruptible).bind(this);

  attachmentSha256(attachmentId: string): string | null {
    return this.#ask.attachmentSha256(attachmentId);
  }

  attachmentPath(attachmentId: string): string | null {
    return this.#ask.attachmentPath(attachmentId);
  }

  attachmentPaths(attachmentIds: ReadonlySet<string>): Map<string, string> {
    return new Map(this.#ask.attachmentPaths([...attachmentIds]));
  }

  knownAttachmentSizes(attachmentIds: ReadonlySet<string>): Map<string, ImageSize> {
    const sizes = new Map<string, ImageSize>();
    for (const id of attachmentIds) {
      const size = this.#files.imageSizes.get(id);
      if (size) sizes.set(id, size);
    }
    return sizes;
  }

  listExportAttachments = Effect.fn("MailboxStore.listExportAttachments")(function* (this: MailboxStore) {
    const files: ExportedAttachmentFile[] = [];
    for (const { file, message } of yield* storedSync(() => this.#ask.exportRows())) {
      const exported = yield* this.#files.exportAttachment(file, message ?? undefined).pipe(toStoredStateFailure);
      if (exported) files.push(exported);
    }
    return files;
  }, Effect.uninterruptible).bind(this);
}
