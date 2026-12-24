import type {
  AwaitedThreadCandidate,
  AwaitedThreadRequest,
  CommittedChannelAttachments,
  DeliveryContext,
  EnqueueInput,
  MailboxChangesSnapshot,
  MailboxStoredFile,
  MessagingOrigin,
  MessagingReturnRequest,
  QueueEditOutcome,
  SkippedMailboxRow,
  StoredDelivery,
  StoredFinishedEdit,
  StoredMessage,
  StoredReaction,
  StoredState,
  TaskWork,
  UsageLimitContinuation,
} from "./mailbox-store-types";

export type { DeliveryContext, MailboxStoredFile, MessagingOrigin, TeammateRequestSender, UsageLimitContinuation } from "./mailbox-store-types";

import { randomUUID } from "node:crypto";
import { mkdir, readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import type { ImageSize } from "@openbot/contracts/image-size";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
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
  AGENT_TASK_AWAITED_STATES,
  isConversationMessageSender,
  isMessageReaction,
  QUEUE_STEER_FALLBACKS,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { QueueEditRejectedError } from "@openbot/contracts/team-protocol/queue-edit-v1";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { Effect, Result } from "effect";
import {
  AttachmentFiles,
  type ExportedAttachmentFile,
  type GeneratedAttachmentSource,
  type StoredAttachment,
  type StoredDraft,
  type StoredGeneratedAttachment,
  toAttachmentSummary,
} from "./attachment-files";
import * as mn from "./mailbox-store-native";
import type { NativeRecord } from "./native-protocol-types";
import { nativeDocument, requireNative, requireTruthyNative } from "./native-request";
import { StoredStateFailure, storedIO, storedSync, toStoredStateFailure } from "./stored-state-effects";

export type { GeneratedAttachmentSource } from "./attachment-files";

import { isEmptyStoredFile, parseStoredJson } from "./atomic-json-file";
import { type MailboxRowLookup, mailboxReactionRowKey } from "./database/mailbox-projection";
import { MailboxDeliveryGate } from "./mailbox-delivery-gate";
import type { OpenBotDatabase } from "./openbot-database";
import { isRecord } from "./protocol";
import { recordRestartActivity } from "./restart-activity";
import { bridgeValue } from "./rust-backend";

const logger = createOpenBotLogger("mailbox-store");
const MAX_ATTACHMENTS = INPUT_LIMITS.attachments;
const FAILED_REQUEST_KEY_PREFIX = "failed-request:";
export const AUTO_RESULT_KEY_PREFIX = "auto-result:";
const RESTARTED_RESULT_KEY_PREFIX = "restarted-result:";
const RESTARTED_TURN_KEY_PREFIX = "restarted-turn:";
const KEPT_DRAFT_MAX_AGE_MS = 24 * 60 * 60_000;
export const KEPT_DRAFT_SWEEP_INTERVAL_MS = 60 * 60_000;
const waitsForPlanContinuation = (delivery: StoredDelivery): boolean =>
  requireNative(mn.operations.waitsPlanContinuationNative(delivery.status, delivery.planContinuation?.queued === true));
const isActiveDelivery = (delivery: StoredDelivery): boolean =>
  requireNative(mn.operations.isActiveDeliveryNative(delivery.status));
function mailboxError(result: { error: string | null; draftGoneId?: string | null }): Error | null {
  if (result.draftGoneId) return draftGone(result.draftGoneId);
  return result.error === null ? null : new Error(result.error);
}
function draftAt(drafts: readonly StoredDraft[], index: number): StoredDraft {
  const draft = drafts[index];
  if (!draft) throw new Error("Native operation is unavailable.");
  return draft;
}
const EMPTY_STATE: StoredState = {
  version: 3,
  messages: [],
  deliveries: [],
  drafts: [],
  generatedAttachments: [],
  pausedAgentIds: [],
  idempotency: {},
  reactions: [],
};
export const MAILBOX_CONVERSATION_MESSAGE_LIMIT = 100;
export const QUEUE_EDIT_HOLD_MS = 10 * 60_000;
export const channelLane = (channelId: string): string => requireNative(mn.operations.channelLaneNative(channelId));
export const MESSAGING_LANE = "\u0001messaging";
function ml<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `mailboxLogic.${op}`, ...payload }))));
}
function mo<T>(op: string, payload: DynamicRecord = {}): T {
  const result = ml<{ error: string | null; outcome: T }>(op, payload);
  if (result.error !== null) throw new Error(result.error);
  return result.outcome;
}
const releaseMailboxState = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "mailboxStoreState.drop", instance });
  } catch {
    return;
  }
});

function mailboxStoreState(op: string, payload: DynamicRecord = {}) {
  return bridgeValue({ op: `mailboxStoreState.${op}`, ...payload });
}

function createMailboxStoreState(owner: MailboxStore): number {
  const created = mailboxStoreState("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseMailboxState.register(owner, created.instance);
  return created.instance;
}

type MailboxChangesExport = {
  messageIds: string[];
  deliveryIds: string[];
  draftIds: string[];
  generatedAttachmentIds: string[];
  reactionKeys: string[];
  idempotencyUpserts: [string, string][];
  idempotencyDeletes: string[];
  idempotencyRevision: number;
};

type MailboxChangeBucket =
  | "messageIds"
  | "deliveryIds"
  | "draftIds"
  | "generatedAttachmentIds"
  | "reactionKeys"
  | "idempotencyDeletes";

export class MailboxStore {
  readonly #bridge = createMailboxStoreState(this);
  readonly #p: string;
  readonly #f: AttachmentFiles;
  readonly #d: OpenBotDatabase;
  readonly #holdEnqueueDrafts = <A, E>(effect: Effect.Effect<A, E>, input: EnqueueInput) =>
    this.#holdingDrafts(
      input.voiceRecordingDraftId === undefined
        ? (input.draftIds ?? [])
        : [...(input.draftIds ?? []), input.voiceRecordingDraftId],
      effect,
    );
  readonly #holdChannelDrafts = <A, E>(effect: Effect.Effect<A, E>, input: { draftIds: string[] }) =>
    this.#holdingDrafts(input.draftIds, effect);
  readonly #holdQueueEditDrafts = <A, E>(
    effect: Effect.Effect<A, E>,
    _agentId: string,
    _deliveryId: string,
    _text: string,
    _keepAttachmentIds: string[],
    attachmentDraftIds: string[],
  ) => this.#holdingDrafts(attachmentDraftIds, effect);
  #usesMessagingLane: (agentId: string, linkId: string) => boolean = () => true;
  readonly #deliveryGate = new MailboxDeliveryGate();
  #s: StoredState = structuredClone(EMPTY_STATE);
  #trp: (agentId: string, taskId: string) => boolean = () => false;
  #generationSource: Pick<StoredState, "messages" | "deliveries" | "idempotency"> | undefined;
  #m(op: string, payload: DynamicRecord = {}) {
    return mailboxStoreState(op, { instance: this.#bridge, ...payload });
  }
  #laneFlags(): Record<string, boolean> {
    const flags: Record<string, boolean> = {};
    for (const [agentId, linkId] of ml<Array<[string, string]>>("lanePairs", { state: this.#s }))
      flags[`${agentId}:${linkId}`] = this.#usesMessagingLane(agentId, linkId);
    return flags;
  }
  #providerFlags(): Array<[string, string, boolean]> {
    const flags: Array<[string, string, boolean]> = [];
    for (const [agentId, taskId] of ml<Array<[string, string]>>("providerPairs", { state: this.#s }))
      flags.push([agentId, taskId, this.#trp(agentId, taskId)]);
    return flags;
  }
  #lanes() {
    return { state: this.#s, lanes: this.#laneFlags() };
  }
  #work() {
    return { ...this.#lanes(), providerFlags: this.#providerFlags() };
  }
  #queue() {
    return { ...this.#work(), editHeldIds: this.#eh(), queueUpdatingIds: this.#qu() };
  }
  #qu(): string[] {
    return this.#s.deliveries.flatMap((delivery) =>
      delivery.status === "queued" && this.#m("queueUpdateHas", { deliveryId: delivery.id }) === true
        ? [delivery.id]
        : [],
    );
  }
  #eh(): string[] {
    return this.#s.deliveries.flatMap((delivery) =>
      delivery.status === "queued" &&
      delivery.editId &&
      this.#m("editHoldActive", {
        deliveryId: delivery.id,
        editId: delivery.editId,
        now: Date.now(),
        maxAgeMs: QUEUE_EDIT_HOLD_MS,
      }) === true
        ? [delivery.id]
        : [],
    );
  }
  #ca(bucket: MailboxChangeBucket, id: string): void {
    this.#m("changeAdd", { bucket, id });
  }
  #cam(bucket: MailboxChangeBucket, ids: readonly string[]): void {
    if (ids.length > 0) this.#m("changeAddMany", { bucket, ids: [...ids] });
  }
  #cd(bucket: MailboxChangeBucket, id: string): void {
    this.#m("changeDelete", { bucket, id });
  }
  #cdm(bucket: MailboxChangeBucket, ids: readonly string[]): void {
    if (ids.length > 0) this.#m("changeDeleteMany", { bucket, ids: [...ids] });
  }
  #gen(): number {
    const value = this.#m("stateGeneration");
    return typeof value === "number" ? value : 0;
  }
  #sg(id: string): StoredGeneratedAttachment | undefined {
    const raw = this.#m("stagedGet", { id });
    return raw === null ? undefined : JSON.parse(JSON.stringify(raw));
  }
  #exportChanges(): MailboxChangesSnapshot {
    const raw: MailboxChangesExport = JSON.parse(JSON.stringify(this.#m("changesExport")));
    return {
      messageIds: new Set(raw.messageIds),
      deliveryIds: new Set(raw.deliveryIds),
      draftIds: new Set(raw.draftIds),
      generatedAttachmentIds: new Set(raw.generatedAttachmentIds),
      reactionKeys: new Set(raw.reactionKeys),
      idempotencyUpserts: new Map(raw.idempotencyUpserts),
      idempotencyDeletes: new Set(raw.idempotencyDeletes),
      idempotencyRevision: raw.idempotencyRevision,
    };
  }
  #stringsOf(op: string): string[] {
    const value = this.#m(op);
    if (!Array.isArray(value) || !value.every(isString)) throw new Error("Native operation is unavailable.");
    return value;
  }
  constructor(userDataPath: string, sharedRoot: string, database: OpenBotDatabase) {
    this.#p = join(userDataPath, "mailbox.json");
    this.#f = new AttachmentFiles({ userDataPath, sharedRoot });
    this.#d = database;
  }
  initialize = Effect.fn("MailboxStore.initialize")(function* (
    this: MailboxStore,
  ): Effect.fn.Return<void, StoredStateFailure> {
    if (this.#m("isInitialized") === true) return;
    try {
      yield* Effect.all(
        [
          storedIO(() => mkdir(dirname(this.#p), { recursive: true, mode: 0o700 })),
          this.#f.initialize().pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause }))),
        ],
        { concurrency: "unbounded" },
      );
      yield* this.#d.initialize();
      const stored = this.#d.readMailboxState();
      const skippedDraftIds: string[] = [];
      if (stored !== null && stored !== undefined) {
        const persisted = readStoredMailboxState(stored);
        this.#s = normalizeStoredState(persisted.state);
        for (const row of persisted.skippedRows) if (row.kind === "draft" && row.id) skippedDraftIds.push(row.id);
        if (persisted.skippedRows.length > 0)
          logger.warn("Stored mailbox rows that OpenBot cannot read were left out.", {
            skippedRows: persisted.skippedRows,
          });
        else if (JSON.stringify(this.#s) !== JSON.stringify(stored))
          this.#ps("mailbox.normalized", undefined, [], true);
      } else {
        this.#s = normalizeStoredState(yield* this.#readStateEffect());
        yield* this.#d.backupLegacyFile(this.#p);
        this.#ps("mailbox.legacy-imported", "legacy-import:mailbox:v1", [], true);
      }
      const startedAt = Date.now();
      for (const delivery of this.#s.deliveries)
        if (delivery.status === "queued" && delivery.editId)
          this.#m("editHoldSet", { deliveryId: delivery.id, editId: delivery.editId, startedAt });
      const activeEdits = new Set(this.#stringsOf("editHoldIds"));
      const retainedDrafts = this.#s.drafts.filter(
        (draft) =>
          (draft.preserveOnRestart && !keptDraftExpired(draft, startedAt)) ||
          (draft.ownerEditId && activeEdits.has(draft.ownerEditId)),
      );
      if (retainedDrafts.length !== this.#s.drafts.length) {
        this.#cam(
          "draftIds",
          this.#s.drafts.map((draft) => draft.id),
        );
        this.#s.drafts = retainedDrafts;
        this.#ps("mailbox.drafts-cleared");
      }
      yield* this.#f
        .resetDrafts([...retainedDrafts.map((draft) => draft.id), ...skippedDraftIds])
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      yield* this.#dfo();
      this.#m("markInitialized");
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  prepareAttachments = Effect.fn("MailboxStore.prepareAttachments")(function* (
    this: MailboxStore,
    paths: string[],
  ): Effect.fn.Return<DraftAttachment[], StoredStateFailure> {
    try {
      return yield* this.prepareImportedAttachments(paths, []);
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  prepareImportedAttachments = Effect.fn("MailboxStore.prepareImportedAttachments")(function* (
    this: MailboxStore,
    paths: string[],
    data: AttachmentDataInput[],
    options: { voiceRecording?: boolean; preserveOnRestart?: boolean } = {},
  ): Effect.fn.Return<DraftAttachment[], StoredStateFailure> {
    try {
      if (paths.length + data.length === 0) return [];
      if (paths.length + data.length > MAX_ATTACHMENTS)
        throw new Error(sourceText("error.attachment.tooMany", { limit: MAX_ATTACHMENTS }));
      if (this.#s.drafts.length + paths.length + data.length > INPUT_LIMITS.draftAttachments)
        throw new Error(sourceText("error.backend.draftAttachmentLimit", { limit: INPUT_LIMITS.draftAttachments }));
      const prepared = yield* this.#f
        .prepareDrafts(paths, data, options)
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      if (options.preserveOnRestart) for (const draft of prepared) draft.preserveOnRestart = true;
      this.#s.drafts.push(...prepared);
      this.#cam(
        "draftIds",
        prepared.map((draft) => draft.id),
      );
      try {
        this.#ps("attachments.prepared");
        return prepared.map(toAttachmentSummary);
      } catch (error) {
        const preparedIds = new Set(prepared.map((draft) => draft.id));
        this.#s.drafts = this.#s.drafts.filter((draft) => !preparedIds.has(draft.id));
        yield* this.#f
          .removeAttachmentDirectories(prepared.map((draft) => draft.path))
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        throw error;
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  keepDraft = Effect.fn("MailboxStore.keepDraft")(function* (
    this: MailboxStore,
    id: string,
    types: ReadonlySet<string>,
  ): Effect.fn.Return<AttachmentSummary | "missing" | "type", StoredStateFailure> {
    const draft = this.#s.drafts.find((candidate) => candidate.id === id);
    if (!draft) return "missing";
    if (!types.has(draft.mimeType)) return "type";
    const source = yield* this.#f
      .resolveDraft(draft)
      .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    if (!source) return "missing";
    const kept = yield* this.storeGeneratedAttachment({
      sourcePath: source.path,
      name: source.name,
      mimeType: source.mimeType,
    });
    yield* this.discardDraft(id);
    return kept;
  }, Effect.uninterruptible).bind(this);
  draftFile = Effect.fn("MailboxStore.draftFile")(function* (
    this: MailboxStore,
    id: string,
  ): Effect.fn.Return<{ path: string; name: string; mimeType: string; size: number } | null, StoredStateFailure> {
    const draft = this.#s.drafts.find((candidate) => candidate.id === id);
    if (!draft) return null;
    const source = yield* this.#f
      .resolveDraft(draft)
      .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    return source ? { path: source.path, name: source.name, mimeType: source.mimeType, size: draft.size } : null;
  }).bind(this);
  discardDraft = Effect.fn("MailboxStore.discardDraft")(function* (
    this: MailboxStore,
    id: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const index = this.#s.drafts.findIndex((draft) => draft.id === id);
      if (index < 0) return;
      const [draft] = this.#s.drafts.splice(index, 1);
      if (!draft) return;
      this.#ca("draftIds", draft.id);
      try {
        this.#ps("attachment-draft.discarded");
      } catch (error) {
        this.#s.drafts.splice(index, 0, draft);
        throw error;
      }
      yield* this.#f
        .removeAttachmentDirectories([draft.path])
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  sweepExpiredDrafts = Effect.fn("MailboxStore.sweepExpiredDrafts")(function* (
    this: MailboxStore,
  ): Effect.fn.Return<void, StoredStateFailure> {
    const now = Date.now();
    const expired = this.#s.drafts.filter((draft) => draft.preserveOnRestart && keptDraftExpired(draft, now));
    for (const draft of expired) {
      if (draft.ownerEditId || this.#m("draftInUseHas", { draftId: draft.id }) === true) continue;
      yield* this.discardDraft(draft.id);
    }
  }).bind(this);
  #holdingDrafts<A, E>(draftIds: readonly string[], effect: Effect.Effect<A, E>): Effect.Effect<A, E> {
    return Effect.uninterruptible(
      Effect.suspend(() => {
        if (draftIds.length > 0) this.#m("draftHoldAcquire", { draftIds: [...draftIds] });
        return effect.pipe(
          Effect.ensuring(
            Effect.sync(() => {
              if (draftIds.length > 0) this.#m("draftHoldRelease", { draftIds: [...draftIds] });
            }),
          ),
        );
      }),
    );
  }
  blockAgentDeliveries(agentId: string): () => void {
    return this.#deliveryGate.block(agentId);
  }
  prepareDelivery(agentIds: string[]): () => void {
    return this.#deliveryGate.prepare(agentIds);
  }
  forgetIdempotencyKeys(prefix: string, createdBefore: Date): void {
    const createdAt = new Map(this.#s.messages.map((message) => [message.id, Date.parse(message.createdAt)]));
    const cutoff = createdBefore.getTime();
    let changed = false;
    for (const [key, messageId] of Object.entries(this.#s.idempotency)) {
      if (!key.startsWith(prefix) || (createdAt.get(messageId) ?? Number.NEGATIVE_INFINITY) >= cutoff) continue;
      delete this.#s.idempotency[key];
      this.#m("changeIdempotencyDelete", { key });
      changed = true;
    }
    if (changed) this.#ic();
  }
  receiptForKey(key: string): QueuedMessageReceipt | null {
    return mo<QueuedMessageReceipt | null>("receiptForKey", { state: this.#s, key });
  }
  forgetIdempotencyKey(key: string): void {
    delete this.#s.idempotency[key];
    this.#m("changeIdempotencyDelete", { key });
    this.#ic();
  }
  taskIdForKey(key: string): string | null {
    return ml<string | null>("taskIdForKey", { state: this.#s, key });
  }
  deliveryForKey(key: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("deliveryForKey", { state: this.#s, key });
  }
  messagingOrigin(deliveryId: string): MessagingOrigin | null {
    return ml<MessagingOrigin | null>("messagingOrigin", { state: this.#s, deliveryId });
  }
  #answerReturn(input: EnqueueInput, recipients: readonly string[]): MessagingOrigin | undefined {
    if (input.sender.kind !== "agent" || !input.replyToMessageId) return undefined;
    return this.answerReturn([input.replyToMessageId], recipients);
  }
  answerReturn(requestIds: readonly string[], recipients: readonly string[]): MessagingOrigin | undefined {
    const result = ml<{ found: boolean; origin: MessagingOrigin | null }>("answerReturn", {
      state: this.#s,
      requestIds: [...requestIds],
      recipients: [...recipients],
    });
    return result.found && result.origin !== null ? result.origin : undefined;
  }
  answerTaskId(senderAgentId: string, replyToMessageId: string, recipientAgentIds: readonly string[]): string | null {
    return ml<string | null>("answerTaskId", {
      state: this.#s,
      senderAgentId,
      replyToMessageId,
      recipientAgentIds: [...recipientAgentIds],
    });
  }
  sideThreadWaitsFor(agentId: string, messageId: string): boolean {
    return ml<{ waits: boolean }>("sideThreadWaits", { state: this.#s, agentId, messageId }).waits === true;
  }
  pendingMessagingReturns(linkId: string, platformMessageId: string | null): MessagingReturnRequest[] {
    return mo<MessagingReturnRequest[]>("pendingMessagingReturns", {
      ...this.#work(),
      linkId,
      platformMessageId,
    });
  }
  unresolvedMessagingDeliveries(linkId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("unresolvedMessagingDeliveries", {
      state: this.#s,
      linkId,
    });
  }
  enqueue = Effect.fn("MailboxStore.enqueue")(function* (
    this: MailboxStore,
    input: EnqueueInput,
  ): Effect.fn.Return<QueuedMessageReceipt, StoredStateFailure> {
    try {
      if (input.idempotencyKey) {
        const existingMessageId = this.#s.idempotency[input.idempotencyKey];
        if (existingMessageId)
          return mo<QueuedMessageReceipt>("receipt", {
            state: this.#s,
            messageId: existingMessageId,
          });
      }
      const validation = ml<{
        error: string | null;
        draftGoneId: string | null;
        data: {
          recipients: string[];
          text: string;
          draftIndices: number[];
          voiceDraftIndex: number | null;
          sourcePaths: string[];
        } | null;
      }>("enqueueValidate", { state: this.#s, input });
      const validationError = mailboxError(validation);
      if (validationError) throw validationError;
      if (!validation.data) throw new Error("Native operation is unavailable.");
      const { recipients, text, voiceDraftIndex, sourcePaths } = validation.data;
      const validateRecipients = this.prepareDelivery(recipients);
      const drafts = validation.data.draftIndices.map((index) => draftAt(this.#s.drafts, index));
      const voiceDraft = voiceDraftIndex === null ? undefined : this.#s.drafts[voiceDraftIndex];
      const createdAt = new Date().toISOString();
      const messageId = randomUUID();
      const attachments = yield* this.#f
        .commitMessageTransfer(messageId, input.sender, recipients, messageId, createdAt, sourcePaths)
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      const voiceTransferId = voiceRecordingTransferId(messageId);
      const removeTransfers = Effect.all(
        [this.#f.remove(this.#f.transferRoot(messageId)), this.#f.remove(this.#f.transferRoot(voiceTransferId))],
        { discard: true },
      ).pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      const voiceCommitted = voiceDraft
        ? yield* this.#f
            .commitMessageTransfer(voiceTransferId, input.sender, recipients, messageId, createdAt, [voiceDraft.path])
            .pipe(
              Effect.map(([committed]) => committed),
              Effect.mapError(({ cause }) => new StoredStateFailure({ cause })),
              Effect.tapError(() => removeTransfers),
            )
        : undefined;
      try {
        validateRecipients();
      } catch (error) {
        yield* removeTransfers;
        throw error;
      }
      const messaging = input.messaging ?? this.#answerReturn(input, recipients);
      const deliveryIds = recipients.map(() => randomUUID());
      const queueOrders = recipients.map((recipientAgentId) =>
        ml<number>("nextQueueOrder", { state: this.#s, agentId: recipientAgentId }),
      );
      const { message, deliveries } = ml<{ message: StoredMessage; deliveries: StoredDelivery[] }>("enqueueBuild", {
        input,
        text,
        messaging: messaging ?? null,
        messageId,
        createdAt,
        attachments,
        drafts,
        recipients,
        deliveryIds,
        queueOrders,
        voice: voiceDraft ? { draft: voiceDraft, committed: voiceCommitted ?? null } : null,
      });
      this.#s.messages.push(message);
      recordRestartActivity();
      this.#s.deliveries.push(...deliveries);
      if (input.idempotencyKey) this.#rik(input.idempotencyKey, messageId);
      const usedDrafts = voiceDraft ? [...drafts, voiceDraft] : drafts;
      this.#s.drafts = this.#s.drafts.filter((draft) => !usedDrafts.includes(draft));
      this.#ca("messageIds", messageId);
      this.#cam(
        "deliveryIds",
        deliveries.map((delivery) => delivery.id),
      );
      this.#cam(
        "draftIds",
        usedDrafts.map((draft) => draft.id),
      );
      try {
        this.#ps();
      } catch (error) {
        const deliveryIds = new Set(deliveries.map((delivery) => delivery.id));
        this.#s.messages = this.#s.messages.filter((candidate) => candidate.id !== messageId);
        this.#s.deliveries = this.#s.deliveries.filter((candidate) => !deliveryIds.has(candidate.id));
        if (input.idempotencyKey && this.#s.idempotency[input.idempotencyKey] === messageId)
          this.forgetIdempotencyKey(input.idempotencyKey);
        for (const draft of usedDrafts) {
          if (!this.#s.drafts.some((candidate) => candidate.id === draft.id)) this.#s.drafts.push(draft);
        }
        yield* removeTransfers;
        throw error;
      }
      yield* this.#f.removeAttachmentDirectories(usedDrafts.map((draft) => draft.path)).pipe(Effect.ignore);
      return mo<QueuedMessageReceipt>("receipt", { state: this.#s, messageId });
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, this.#holdEnqueueDrafts).bind(this);
  commitChannelAttachments = Effect.fn("MailboxStore.commitChannelAttachments")(function* (
    this: MailboxStore,
    input: {
      channelId: string;
      messageId: string;
      text: string;
      draftIds: string[];
      sourcePaths?: string[];
      sender?: StoredMessage["sender"];
      assertOpen?: () => void;
    },
  ): Effect.fn.Return<CommittedChannelAttachments, StoredStateFailure> {
    try {
      const validation = ml<{
        error: string | null;
        draftGoneId: string | null;
        data: { draftIndices: number[]; sourcePaths: string[] } | null;
      }>("channelAttachmentsValidate", { state: this.#s, input });
      const validationError = mailboxError(validation);
      if (validationError) throw validationError;
      if (!validation.data) throw new Error("Native operation is unavailable.");
      const drafts = validation.data.draftIndices.map((index) => draftAt(this.#s.drafts, index));
      const sourcePaths = validation.data.sourcePaths;
      const sender: StoredMessage["sender"] = input.sender ?? { kind: "user" };
      const createdAt = new Date().toISOString();
      const attachments = yield* this.#f
        .commitMessageTransfer(input.messageId, sender, [], input.messageId, createdAt, sourcePaths)
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      let refusal: unknown = null;
      try {
        input.assertOpen?.();
      } catch (error) {
        refusal = error;
      }
      if (refusal !== null) {
        yield* this.#f
          .remove(this.#f.transferRoot(input.messageId))
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        throw refusal;
      }
      const { message } = ml<{ message: StoredMessage }>("channelAttachmentsBuild", {
        input,
        createdAt,
        attachments,
        drafts,
      });
      const ids = new Set(input.draftIds);
      this.#s.messages.push(message);
      this.#s.drafts = this.#s.drafts.filter((draft) => !ids.has(draft.id));
      this.#ca("messageIds", message.id);
      this.#cam("draftIds", [...ids]);
      try {
        this.#ps("channel.attachments-committed", `mailbox:channel-attachments:${input.messageId}`);
      } catch (error) {
        this.#s.messages = this.#s.messages.filter((candidate) => candidate !== message);
        for (const draft of drafts)
          if (!this.#s.drafts.some((candidate) => candidate.id === draft.id)) this.#s.drafts.push(draft);
        yield* this.#f
          .remove(this.#f.transferRoot(input.messageId))
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        throw error;
      }
      const accept = this.#f.removeAttachmentDirectories(drafts.map((draft) => draft.path)).pipe(Effect.ignore);
      const revert = Effect.gen({ self: this }, function* () {
        const before = { messages: this.#s.messages, drafts: this.#s.drafts };
        this.#s.messages = before.messages.filter((candidate) => candidate !== message);
        this.#s.drafts = [
          ...before.drafts,
          ...drafts.filter((draft) => !before.drafts.some((candidate) => candidate.id === draft.id)),
        ];
        this.#ca("messageIds", message.id);
        this.#cam(
          "draftIds",
          drafts.map((draft) => draft.id),
        );
        try {
          this.#ps("channel.attachments-reverted", `mailbox:channel-attachments-reverted:${input.messageId}`);
        } catch (cause) {
          this.#s.messages = before.messages;
          this.#s.drafts = before.drafts;
          return yield* new StoredStateFailure({ cause });
        }
        yield* this.#f.remove(this.#f.transferRoot(input.messageId)).pipe(Effect.ignore);
      }).pipe(Effect.uninterruptible);
      return { text: message.text, attachments: attachments.map(toAttachmentSummary), accept, revert };
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, this.#holdChannelDrafts).bind(this);
  listQueue(agentId: string): QueueSnapshot {
    const result = ml<{
      snapshot: QueueSnapshot;
      missing: Array<{ deliveryId: string; messageId: string }>;
    }>("queueList", { state: this.#s, agentId });
    this.#logMissingRows(result.missing);
    return result.snapshot;
  }
  listActiveQueues(agentIds: readonly string[], failedTurns: ReadonlyMap<string, string>): QueueSnapshot[] {
    const result = ml<{
      snapshots: QueueSnapshot[];
      missing: Array<{ deliveryId: string; messageId: string }>;
    }>("queueActiveList", { state: this.#s, agentIds: [...agentIds], failedTurns: [...failedTurns] });
    this.#logMissingRows(result.missing);
    return result.snapshots;
  }
  #logMissingRows(missing: readonly { deliveryId: string; messageId: string }[]): void {
    for (const item of missing)
      if (this.#m("markMissingReported", { deliveryId: item.deliveryId }) === true)
        logger.warn("A mailbox delivery whose message is missing was left out of a list.", item);
  }
  queuedExecutionDeliveryIds(agentId: string): string[] {
    return ml<string[]>("queuedExecutionDeliveryIds", { state: this.#s, agentId });
  }
  taskRoutineDeliveries(agentId: string): QueueDelivery[] {
    return ml<QueueDelivery[]>("queueRoutineList", { state: this.#s, agentId });
  }
  awaitedThreadRequests(): AwaitedThreadRequest[] {
    let holders: ReadonlyMap<string, ReadonlySet<string>> | undefined;
    return ml<AwaitedThreadCandidate[]>("awaitedCandidates", {
      state: this.#s,
      awaitedStates: [...AGENT_TASK_AWAITED_STATES],
    }).flatMap(({ request, completed }) => {
      if (completed) {
        holders ??= this.#rh();
        if (!this.#hbo(request.recipientAgentId, request.messageId, holders)) return [];
      }
      return [{ ...request }];
    });
  }
  savedStateGeneration(): number | null {
    const source = this.#generationSource;
    const state = this.#s;
    const nativeGen = requireTruthyNative(
      mn.operations.savedGenerationNative({
        hasUnsaved: this.#hasUnsavedChanges(),
        sourcePresent: source !== undefined,
        sameMessages: source?.messages === state.messages,
        sameDeliveries: source?.deliveries === state.deliveries,
        sameIdempotency: source?.idempotency === state.idempotency,
      }),
    );
    if (nativeGen.code === "unsavedNull") return null;
    if (nativeGen.code === "bump") {
      this.#m("bumpGeneration");
      this.#generationSource = {
        messages: state.messages,
        deliveries: state.deliveries,
        idempotency: state.idempotency,
      };
    }
    return this.#gen();
  }
  #hasUnsavedChanges(): boolean {
    return this.#m("changesHasAny") === true;
  }
  #mb(id: string | null | undefined): StoredMessage | undefined {
    return id ? this.#s.messages.find((message) => message.id === id) : undefined;
  }
  #dbi(id: string): StoredDelivery | undefined {
    return this.#s.deliveries.find((delivery) => delivery.id === id);
  }
  #ad(agentId: string, deliveryId: string): StoredDelivery | undefined {
    const delivery = this.#dbi(deliveryId);
    return delivery?.recipientAgentId === agentId ? delivery : undefined;
  }
  #dom(messageId: string): readonly StoredDelivery[] {
    return this.#s.deliveries.filter((delivery) => delivery.messageId === messageId);
  }
  taskIdForDelivery(deliveryId: string): string | null {
    const delivery = this.#dbi(deliveryId);
    return delivery ? this.#taskIdOf(delivery) : null;
  }
  openWelcomeDelivery(agentId: string): Pick<StoredDelivery, "id" | "status" | "turnId"> | undefined {
    const delivery = ml<StoredDelivery | null>("openWelcomeDelivery", {
      state: this.#s,
      agentId,
    });
    return delivery ?? undefined;
  }
  isWelcomeDelivery(deliveryId: string): boolean {
    return ml<boolean>("isWelcomeDelivery", { state: this.#s, deliveryId });
  }
  isAgentSetupDelivery(deliveryId: string): boolean {
    return ml<boolean>("isAgentSetupDelivery", { state: this.#s, deliveryId });
  }
  #taskIdOf(delivery: StoredDelivery): string | null {
    return this.#mb(delivery.messageId)?.taskId ?? null;
  }
  useMessagingLane(uses: (agentId: string, linkId: string) => boolean): void {
    this.#usesMessagingLane = uses;
  }
  inMessagingLane(agentId: string, linkId: string): boolean {
    return this.#usesMessagingLane(agentId, linkId);
  }
  laneIdForDelivery(deliveryId: string): string | null {
    return ml<string | null>("laneIdForDelivery", { ...this.#lanes(), deliveryId });
  }
  channelLanes(agentId: string, queuedOnly = false): string[] {
    return ml<string[]>("channelLanes", { ...this.#lanes(), agentId, queuedOnly });
  }
  sideLanes(agentId: string, queuedOnly = false): string[] {
    return ml<string[]>("sideLanes", { ...this.#lanes(), agentId, queuedOnly });
  }

  queuedTaskIds(agentId: string): string[] {
    return ml<string[]>("queuedTaskIds", { state: this.#s, agentId });
  }
  queuedTaskMessages(
    agentId: string,
    taskId: string,
    options: { teammateAnswers?: boolean } = {},
  ): Array<{ deliveryId: string; text: string; createdAt: string }> {
    return mo<Array<{ deliveryId: string; text: string; createdAt: string }>>("queuedTaskMessages", {
      state: this.#s,
      agentId,
      taskId,
      teammateAnswers: options.teammateAnswers !== false,
    });
  }
  taskWork(agentId: string): Map<string, TaskWork> {
    const groups = ml<
      Array<{ taskId: string; queuedMessages: TaskWork["queuedMessages"]; queue: QueueDelivery[]; active: boolean }>
    >("taskWorkView", { state: this.#s, agentId });
    const works = new Map<string, TaskWork>();
    for (const group of groups)
      works.set(group.taskId, { queuedMessages: group.queuedMessages, queue: group.queue, active: group.active });
    return works;
  }
  laneActive(agentId: string, taskId: string | null): boolean {
    return ml<boolean>("laneActive", { ...this.#lanes(), agentId, taskId });
  }
  laneRunningTurnIds(agentId: string, taskId: string | null): string[] {
    return ml<string[]>("laneRunningTurnIds", { ...this.#lanes(), agentId, taskId });
  }
  laneQueuedIds(agentId: string, taskId: string | null): string[] {
    return ml<string[]>("laneQueuedIds", { ...this.#lanes(), agentId, taskId });
  }
  taskBusy(agentId: string, taskId: string): boolean {
    return ml<boolean>("taskBusy", { state: this.#s, agentId, taskId });
  }
  taskAwaitsAgent(agentId: string, taskId: string): boolean {
    return ml<boolean>("taskAwaitsAgent", { state: this.#s, agentId, taskId });
  }
  awaitsTeammate(agentId: string, taskId: string | null, turnIds: ReadonlySet<string> | null): boolean {
    return ml<boolean>("awaitsTeammate", {
      ...this.#work(),
      agentId,
      taskId,
      turnIds: turnIds === null ? null : [...turnIds],
    });
  }
  teammateStillWorks(agentId: string, taskId: string | null): boolean {
    return ml<boolean>("teammateStillWorks", { ...this.#work(), agentId, taskId });
  }
  taskRequesterIds(taskId: string): string[] {
    return ml<string[]>("taskRequesterIds", { state: this.#s, taskId });
  }
  openTeammateRequestIds(agentId: string, turnId: string): string[] {
    return mo<string[]>("openTeammateRequestIds", { state: this.#s, agentId, turnId });
  }
  requestsHeldByTask(agentId: string, taskId: string): string[] {
    return ml<string[]>("requestsHeldByTask", { state: this.#s, agentId, taskId });
  }
  openRequestsHeldByTask(agentId: string, taskId: string): string[] {
    return ml<string[]>("openRequestsHeldByTask", { state: this.#s, agentId, taskId });
  }
  requestsLeftByTask(agentId: string, taskId: string): string[] {
    if (this.#thw(agentId, taskId)) return [];
    const holders = this.#rh();
    return this.openRequestsHeldByTask(agentId, taskId).filter(
      (requestId) =>
        !this.heldByTask(agentId, requestId, new Set([taskId]), holders) &&
        !ml<boolean>("answeredInReportTurn", { state: this.#s, agentId, taskId, requestId }),
    );
  }
  useTaskRunsInProvider(probe: (agentId: string, taskId: string) => boolean): void {
    this.#trp = probe;
  }
  taskRunsInProvider(agentId: string, taskId: string): boolean {
    return this.#trp(agentId, taskId);
  }
  heldRequestIdsOf(messageId: string): string[] {
    return ml<string[]>("heldRequestIdsOf", { state: this.#s, messageId });
  }
  requestSenderAgentId(requestId: string): string | null {
    return ml<string | null>("requestSenderAgentId", { state: this.#s, requestId });
  }
  heldByTask(
    agentId: string,
    requestId: string,
    exceptTaskIds: ReadonlySet<string> = new Set(),
    holders: ReadonlyMap<string, ReadonlySet<string>> = this.#rh(),
  ): boolean {
    const taskIds = [...(holders.get(`${agentId}:${requestId}`) ?? [])].filter((taskId) => !exceptTaskIds.has(taskId));
    return (
      taskIds.length > 0 &&
      !this.hasReplyFrom(agentId, requestId) &&
      taskIds.some((taskId) => this.taskStillWorks(agentId, taskId))
    );
  }
  #rh(): ReadonlyMap<string, ReadonlySet<string>> {
    const holders = new Map<string, Set<string>>();
    for (const message of this.#s.messages) {
      const taskId = message.taskId ?? message.senderTaskId;
      if (!taskId || message.sender.kind !== "agent" || !message.heldRequestIds) continue;
      for (const requestId of message.heldRequestIds) {
        const key = `${message.sender.agentId}:${requestId}`;
        const taskIds = holders.get(key) ?? new Set<string>();
        taskIds.add(taskId);
        holders.set(key, taskIds);
      }
    }
    return holders;
  }
  taskStillWorks(agentId: string, taskId: string): boolean {
    return this.#twi(agentId, taskId) || this.taskAwaitsTeammate(agentId, taskId);
  }
  taskAwaitsTeammate(agentId: string, taskId: string): boolean {
    return this.awaitedThreadRequests().some(
      (request) => request.taskId === taskId && request.senderAgentId === agentId,
    );
  }
  #thw(agentId: string, taskId: string): boolean {
    return this.#s.deliveries.some((delivery) => {
      if (delivery.recipientAgentId !== agentId || !isActiveDelivery(delivery)) return false;
      const message = this.#mb(delivery.messageId);
      return (
        message?.taskId === taskId ||
        (message?.senderTaskId === taskId && message.sender.kind === "agent" && message.sender.agentId === agentId)
      );
    });
  }
  #twi(agentId: string, taskId: string): boolean {
    return this.#thw(agentId, taskId) || this.#trp(agentId, taskId);
  }
  #hbo(agentId: string, requestId: string, holders: ReadonlyMap<string, ReadonlySet<string>>): boolean {
    return [...(holders.get(`${agentId}:${requestId}`) ?? [])].some((taskId) => this.#twi(agentId, taskId));
  }
  deleteTaskMessages = (agentId: string, taskId: string) =>
    this.#deleteHistory(
      { kind: "task", agentId, taskId },
      "mailbox.thread-deleted",
      `mailbox:thread-deleted:${taskId}`,
    ).pipe(Effect.asVoid);
  deleteShownMessage(agentId: string, shownMessageId: string): Effect.Effect<"busy" | "deleted", StoredStateFailure> {
    return this.deleteShownMessages(agentId, [shownMessageId], `mailbox:message-deleted:${agentId}:${shownMessageId}`);
  }
  deleteShownMessages = (
    agentId: string,
    shownMessageIds: readonly string[],
    commandPrefix = `mailbox:history-deleted:${agentId}`,
  ) =>
    this.#deleteHistory(
      { kind: "shown", agentId, ids: [...shownMessageIds] },
      "mailbox.message-deleted",
      commandPrefix,
    );
  deleteChannelMessageCopy(channelId: string, messageId: string): Effect.Effect<void, StoredStateFailure> {
    return this.deleteChannelMessageCopies(
      channelId,
      [messageId],
      `mailbox:channel-message-deleted:${channelId}:${messageId}`,
    );
  }
  deleteChannelMessageCopies = (
    channelId: string,
    messageIds: readonly string[] | "all",
    commandPrefix = `mailbox:channel-history-deleted:${channelId}`,
  ) =>
    this.#deleteHistory(
      { kind: "copies", channelId, ids: messageIds === "all" ? null : [...messageIds] },
      "mailbox.channel-message-deleted",
      commandPrefix,
    ).pipe(Effect.asVoid);
  readonly #deleteHistory = Effect.fn("MailboxStore.deleteHistory")(function* (
    this: MailboxStore,
    target: mn.HistoryRemoval,
    event: string,
    prefix: string,
  ): Effect.fn.Return<"busy" | "deleted", StoredStateFailure> {
    try {
      const inspect = () => {
        const plan = mn.mailboxCleanupNative(this.#s, target, messageFiles);
        if (plan.busy && target.kind === "task") throw new Error(sourceText("error.backend.threadStillRunning"));
        return plan;
      };
      const before = inspect();
      if (before.busy) return "busy";
      if (!before.messages.size && target.kind !== "shown") return "deleted";
      const managed = new Map<string, string | null>();
      for (const path of before.paths)
        managed.set(path, yield* this.#f.managedTransferFile(path).pipe(toStoredStateFailure));
      const plan = inspect();
      if (plan.busy) return "busy";
      if (target.kind !== "task" && !plan.messages.size && !plan.deliveries.size && !plan.reactions.size)
        return "deleted";
      const deletions: string[] = [];
      for (const path of plan.unused) {
        const safe = managed.get(path);
        if (safe) deletions.push(safe);
      }
      this.#psCleanup(plan, event, prefix, deletions, false);
      yield* this.#dfo();
      return "deleted";
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible);
  #psCleanup(
    plan: ReturnType<typeof mn.mailboxCleanupNative>,
    event: string,
    prefix: string,
    deletions: string[],
    full: boolean,
  ) {
    const previous = structuredClone(this.#s);
    const previousChanges = this.#snapshotChanges();
    try {
      this.#s.messages = this.#s.messages.filter((message) => !plan.messages.has(message));
      this.#s.deliveries = this.#s.deliveries.filter((delivery) => !plan.deliveries.has(delivery));
      this.#s.reactions = this.#s.reactions.filter((reaction) => !plan.reactions.has(reaction));
      if (full) {
        this.#s.generatedAttachments = this.#s.generatedAttachments.filter((file) => !plan.generated.has(file));
        this.#s.pausedAgentIds = this.#s.pausedAgentIds.filter((id) => !plan.paused.has(id));
        this.#s.idempotency = Object.fromEntries(
          Object.entries(this.#s.idempotency).filter(([key]) => !plan.keys.has(key)),
        );
      } else {
        this.#cam(
          "messageIds",
          [...plan.messages].map((message) => message.id),
        );
        this.#cam(
          "deliveryIds",
          [...plan.deliveries].map((delivery) => delivery.id),
        );
        this.#cam(
          "reactionKeys",
          [...plan.reactions].map((reaction) =>
            mailboxReactionRowKey(reaction.agentId, reaction.messageId, reaction.actor),
          ),
        );
        for (const key of plan.keys) {
          delete this.#s.idempotency[key];
          this.#m("changeIdempotencyDelete", { key });
        }
        if (plan.keys.size) this.#ic();
      }
      this.#ps(event, `${prefix}:${randomUUID()}`, deletions, full);
      this.#m("discardSnapshot", { snapshotId: previousChanges });
    } catch (error) {
      this.#s = previous;
      this.#restoreChanges(previousChanges);
      throw error;
    }
  }
  unfinishedTaskDeliveries(): Array<{ agentId: string; deliveryId: string; taskId: string; queued: boolean }> {
    return ml<Array<{ agentId: string; deliveryId: string; taskId: string; queued: boolean }>>(
      "unfinishedTaskDeliveries",
      { state: this.#s },
    );
  }
  moveToTask = Effect.fn("MailboxStore.moveToTask")(function* (
    this: MailboxStore,
    agentId: string,
    deliveryId: string,
    taskId: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const plan = ml<{ error: string | null; message: StoredMessage | null }>("moveToTaskPlan", {
        state: this.#s,
        agentId,
        deliveryId,
        taskId,
        queueUpdating: this.#m("queueUpdateHas", { deliveryId }) === true,
      });
      if (plan.error === "error.backend.queuedMessageUnavailable")
        throw new Error(sourceText("error.backend.queuedMessageUnavailable"));
      if (plan.error === "error.backend.threadMoveRefused")
        throw new Error(sourceText("error.backend.threadMoveRefused"));
      if (plan.error !== null) throw new Error(plan.error);
      const updated = plan.message;
      if (!updated) throw new Error("Native operation is unavailable.");
      const previous = this.#s.messages;
      this.#s.messages = previous.map((candidate) => (candidate.id === updated.id ? updated : candidate));
      this.#ca("messageIds", updated.id);
      try {
        this.#ps("mailbox.task-assigned", `mailbox:task-assigned:${deliveryId}`);
      } catch (error) {
        this.#s.messages = previous;
        throw error;
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  returnTaskAnswers = Effect.fn("MailboxStore.returnTaskAnswers")(function* (
    this: MailboxStore,
    agentId: string,
    taskId: string,
  ): Effect.fn.Return<number, StoredStateFailure> {
    try {
      const plan = mo<{ ids: string[]; messages: StoredMessage[] }>("returnTaskAnswersPlan", {
        state: this.#s,
        agentId,
        taskId,
      });
      const ids = plan.ids;
      if (ids.length === 0) return 0;
      const patched = new Map(plan.messages.map((message) => [message.id, message]));
      const previous = this.#s.messages;
      this.#s.messages = previous.map((message) => patched.get(message.id) ?? message);
      this.#cam("messageIds", ids);
      try {
        this.#ps("mailbox.task-answers-returned", `mailbox:task-answers-returned:${taskId}:${randomUUID()}`);
      } catch (error) {
        this.#s.messages = previous;
        throw error;
      }
      return ids.length;
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  listRuntimeWork(agentIds: readonly string[], failedTurns: ReadonlyMap<string, string>): AgentRuntimeWorkItem[] {
    const result = ml<{
      error: string | null;
      items: AgentRuntimeWorkItem[];
      missing: Array<[string, string]>;
    }>("listRuntimeWork", {
      state: this.#s,
      agentIds: [...agentIds],
      failedTurns: [...failedTurns],
      attentionLimit: AGENT_RUNTIME_ATTENTION_LIMIT,
      workingLimit: AGENT_RUNTIME_WORKING_ITEMS_LIMIT,
      textLimit: AGENT_RUNTIME_TEXT_LIMIT,
    });
    for (const [deliveryId, messageId] of result.missing)
      if (this.#m("markMissingReported", { deliveryId }) === true)
        logger.warn("A mailbox delivery whose message is missing was left out of a list.", { deliveryId, messageId });
    if (result.error !== null) throw new Error(result.error);
    return result.items;
  }
  conversationMessages(
    agentId: string,
    options: { fromCreatedAt?: string; limit?: number } = {},
  ): ConversationMessage[] {
    const limit = Math.max(
      1,
      Math.min(options.limit ?? MAILBOX_CONVERSATION_MESSAGE_LIMIT, MAILBOX_CONVERSATION_MESSAGE_LIMIT),
    );
    const selected = ml<{
      messages: StoredMessage[];
      rows: Array<[string, StoredDelivery[]]>;
    }>("conversationSelect", {
      state: this.#s,
      agentId,
      limit,
      fromCreatedAt: options.fromCreatedAt ?? null,
    });
    const holders = this.#rh();
    const statuses: Array<[string, QueueDeliveryStatus]> = [];
    selected.messages.forEach((message, index) => {
      const rows = selected.rows[index]?.[1] ?? [];
      const onlyToSelf = rows.length > 0 && rows.every((delivery) => delivery.recipientAgentId === agentId);
      if (message.sender.kind === "agent" && message.sender.agentId === agentId && !onlyToSelf)
        for (const delivery of rows) {
          const status = waitsForPlanContinuation(delivery) ? "running" : delivery.status;
          statuses.push([
            delivery.id,
            this.outgoingRequestStatus(
              { id: delivery.id, messageId: delivery.messageId, recipientAgentId: delivery.recipientAgentId, status },
              message.expectsReply !== false,
              holders,
            ),
          ]);
        }
    });
    return ml<ConversationMessage[]>("conversationFormat", {
      state: this.#s,
      agentId,
      messageIds: selected.messages.map((message) => message.id),
      statuses,
    });
  }
  reactionFor(
    agentId: string,
    messageId: string,
    actor: ConversationReactionActor = { kind: "user" },
  ): MessageReaction | null {
    return ml<MessageReaction | null>("reactionFor", { state: this.#s, agentId, messageId, actor });
  }
  reactionsFor(agentId: string): Map<string, ConversationReaction[]> {
    return new Map(ml<Array<[string, ConversationReaction[]]>>("reactionsFor", { state: this.#s, agentId }));
  }
  setReaction = Effect.fn("MailboxStore.setReaction")(function* (
    this: MailboxStore,
    agentId: string,
    messageId: string,
    actor: ConversationReactionActor,
    emoji: MessageReaction | null,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const updatedAt = new Date().toISOString();
      const previousReactions = [...this.#s.reactions];
      const result = ml<{ changed: boolean; reactions: StoredReaction[] }>("reactionApply", {
        agentId,
        messageId,
        actor,
        emoji,
        reactions: previousReactions,
        updatedAt,
      });
      if (result.changed !== true) return;
      this.#s.reactions = result.reactions;
      const reactionKey = mailboxReactionRowKey(agentId, messageId, actor);
      this.#ca("reactionKeys", reactionKey);
      try {
        this.#ps("reaction.updated");
      } catch (error) {
        this.#s.reactions = previousReactions;
        this.#cd("reactionKeys", reactionKey);
        throw error;
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  #ic(): void {
    this.#m("bumpIdempotency");
  }
  #rik(key: string, messageId: string): void {
    this.#s.idempotency[key] = messageId;
    this.#m("changeIdempotencyUpsert", { key, messageId });
    this.#ic();
  }
  senderAgentIdsForRecipient(agentId: string): string[] {
    const result = ml<{
      agents: string[];
      missing: Array<{ deliveryId: string; messageId: string }>;
    }>("senderAgentIdsForRecipient", { state: this.#s, agentId });
    this.#logMissingRows(result.missing);
    return result.agents;
  }
  nextQueued(agentId: string, taskId: string | null = null): DeliveryContext | null {
    return mo<DeliveryContext | null>("nextQueued", { ...this.#queue(), agentId, taskId });
  }
  repliesToStartWith(deliveryId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("repliesToStartWith", { ...this.#queue(), deliveryId });
  }
  userMessagesToStartWith(deliveryId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("userMessagesToStartWith", { ...this.#queue(), deliveryId });
  }
  ownTaskReportsToStartWith(deliveryId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("ownTaskReportsToStartWith", { ...this.#queue(), deliveryId });
  }
  planContinuationsToStartWith(deliveryId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("planContinuationsToStartWith", { ...this.#lanes(), deliveryId });
  }
  unansweredRecipients(requestId: string): string[] {
    return ml<string[]>("unansweredRecipients", { state: this.#s, requestId });
  }
  agentsWithEditHolds(): string[] {
    return ml<string[]>("agentsWithEditHolds", { state: this.#s, editHeldIds: this.#eh() });
  }
  #isHeldByEdit(delivery: StoredDelivery): boolean {
    if (!delivery.editId) return false;
    return (
      this.#m("editHoldActive", {
        deliveryId: delivery.id,
        editId: delivery.editId,
        now: Date.now(),
        maxAgeMs: QUEUE_EDIT_HOLD_MS,
      }) === true
    );
  }
  stillWorkingRecipients(agentId: string, requestId: string): string[] {
    return ml<string[]>("stillWorkingRecipients", { ...this.#work(), agentId, requestId });
  }
  joinsRunningTurn(deliveryId: string): boolean {
    return mo<boolean>("joinsRunningTurn", { state: this.#s, deliveryId });
  }
  queuedDeliveryIds(agentId: string): string[] {
    return ml<string[]>("queuedDeliveryIds", { state: this.#s, agentId });
  }
  draftName(draftId: string): string | null {
    return this.#s.drafts.find((draft) => draft.id === draftId)?.name ?? null;
  }
  getDelivery(deliveryId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("getDelivery", { state: this.#s, deliveryId });
  }
  deliveryForProviderMessage(agentId: string, messageId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("deliveryForProviderMessage", {
      state: this.#s,
      agentId,
      messageId,
    });
  }
  deliveryForMessage(messageId: string, recipientAgentId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("deliveryForMessage", {
      state: this.#s,
      messageId,
      recipientAgentId,
    });
  }
  steeredIntoOtherWork(deliveryId: string): boolean {
    return ml<boolean>("steeredIntoOtherWork", { state: this.#s, deliveryId });
  }
  findDeliveryByTurn(turnId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("findDeliveryByTurn", { state: this.#s, turnId });
  }
  answersMessagingRequest(agentId: string, turnId: string): boolean {
    return ml<boolean>("answersMessagingRequest", { state: this.#s, agentId, turnId });
  }
  messagingRequestOrigin(agentId: string, turnId: string): MessagingOrigin | null {
    return ml<MessagingOrigin | null>("messagingRequestOrigin", { state: this.#s, agentId, turnId });
  }
  turnServesExternalChat(agentId: string, turnId: string): boolean {
    return ml<boolean>("turnServesExternalChat", { state: this.#s, agentId, turnId });
  }
  findDeliveriesByTurn(agentId: string, turnId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("findDeliveriesByTurn", { state: this.#s, agentId, turnId });
  }
  failedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("failedDeliveriesOfTurn", { state: this.#s, agentId, turnId });
  }
  completedDeliveriesOfTurn(agentId: string, turnId: string): DeliveryContext[] {
    return mo<DeliveryContext[]>("completedDeliveriesOfTurn", {
      state: this.#s,
      agentId,
      turnId,
    });
  }
  startingDeliveryForAgent(agentId: string, taskId?: string | null): DeliveryContext | null {
    return mo<DeliveryContext | null>("startingDeliveryForAgent", {
      ...this.#lanes(),
      agentId,
      ...(taskId === undefined ? {} : { taskId }),
    });
  }
  startingDeliveriesForAgent(agentId: string, taskId?: string | null): DeliveryContext[] {
    return mo<DeliveryContext[]>("startingDeliveriesForAgent", {
      ...this.#lanes(),
      agentId,
      ...(taskId === undefined ? {} : { taskId }),
    });
  }
  deleteAgentData = (agentId: string, channelThreadIds: readonly string[] = []) =>
    this.#deleteOwner(
      { kind: "agent", agentId, threadIds: channelThreadIds },
      "mailbox.agent-data-deleted",
      "mailbox:hard-delete",
    );
  deleteChannelData = (channelId: string, threadIds: readonly string[] = []) =>
    this.#deleteOwner(
      { kind: "channel", channelId, threadIds },
      "mailbox.channel-data-deleted",
      "mailbox:channel-delete",
    );
  readonly #deleteOwner = Effect.fn("MailboxStore.deleteOwner")(function* (
    this: MailboxStore,
    target: mn.OwnerRemoval,
    event: string,
    prefix: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const plan = mn.mailboxCleanupNative(this.#s, target, messageFiles);
      const roots = new Set<string>();
      for (const message of plan.messages) {
        if (target.kind === "channel") roots.add(this.#f.transferRoot(message.id));
        for (const file of messageFiles(message)) {
          const root = this.#f.transferRootForPath(file.path);
          if (root) roots.add(root);
        }
      }
      if (target.kind === "agent") for (const message of plan.messages) roots.add(this.#f.transferRoot(message.id));
      const generated: string[] = [];
      for (const attachment of plan.generated) {
        const root = this.#f.generatedRootForPath(attachment.path);
        if (!root) continue;
        if (target.kind === "agent") generated.push(root);
        else roots.add(root);
      }
      this.#psCleanup(plan, event, prefix, [...roots, ...generated], true);
      yield* this.#dfo();
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible);
  chainOriginAgentId(messageId: string): string | null {
    return ml<string | null>("chainOriginAgentId", { state: this.#s, messageId });
  }
  replyReferenceMessageId(id: string): string | null {
    return ml<string | null>("replyReferenceMessageId", { state: this.#s, id });
  }
  answersRequestOf(agentId: string, messageId: string): boolean {
    return ml<boolean>("answersRequestOf", { state: this.#s, agentId, messageId });
  }
  userRequestOfReply(agentId: string, messageId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("userRequestOfReply", {
      state: this.#s,
      agentId,
      messageId,
    });
  }
  followsUpOwnAnswer(delivery: QueueDelivery): boolean {
    return ml<boolean>("followsUpOwnAnswer", { state: this.#s, delivery });
  }
  ownRequestOfResult(delivery: QueueDelivery): { createdAt: string; turnId: string } | null {
    return ml<{ createdAt: string; turnId: string } | null>("ownRequestOfResult", {
      state: this.#s,
      delivery,
    });
  }
  expectsReply(messageId: string): boolean {
    return ml<boolean>("expectsReply", { state: this.#s, messageId });
  }
  senderMember(messageId: string): ConversationMessageSender | undefined {
    return ml<ConversationMessageSender | null>("senderMember", { state: this.#s, messageId }) ?? undefined;
  }
  requesterIds(messageId: string): readonly string[] {
    return ml<string[]>("requesterIds", { state: this.#s, messageId });
  }
  hasReplyFrom(agentId: string, messageId: string): boolean {
    return ml<boolean>("hasReplyFrom", { state: this.#s, agentId, messageId });
  }
  isFirstRequestSinceAsked(agentId: string, teammateId: string, messageId: string): boolean {
    return ml<boolean>("isFirstRequestSinceAsked", { state: this.#s, agentId, teammateId, messageId });
  }
  hasOwnReplyFrom(deliveryId: string): boolean {
    return ml<boolean>("hasOwnReplyFrom", {
      state: this.#s,
      deliveryId,
      autoPrefix: AUTO_RESULT_KEY_PREFIX,
      failedPrefix: FAILED_REQUEST_KEY_PREFIX,
    });
  }
  answersHandledRequest(deliveryId: string): boolean {
    return ml<boolean>("answersHandledRequest", {
      state: this.#s,
      deliveryId,
      failedPrefix: FAILED_REQUEST_KEY_PREFIX,
    });
  }
  hasSentResultFor(deliveryId: string): boolean {
    return ml<boolean>("hasSentResultFor", {
      state: this.#s,
      deliveryId,
      autoPrefix: AUTO_RESULT_KEY_PREFIX,
    });
  }
  answerFailedRequest = Effect.fn("MailboxStore.answerFailedRequest")(function* (
    this: MailboxStore,
    deliveryId: string,
    taskOpen: (taskId: string) => boolean,
    agentExists: (agentId: string) => boolean,
    recovered = false,
    temporary = false,
  ): Effect.fn.Return<string | null, StoredStateFailure> {
    const plan = ml<
      { present: false } | { present: true; requesterId: string; answerTaskId: string | null; input: EnqueueInput }
    >("failedRequestPlan", { state: this.#s, deliveryId, recovered, temporary });
    if (!plan.present) return null;
    const requesterId = plan.requesterId;
    if (!agentExists(requesterId)) return null;
    const answerTaskId = plan.answerTaskId;
    const input = plan.input;
    if (answerTaskId && taskOpen(answerTaskId)) input.taskId = answerTaskId;
    yield* this.enqueue(input);
    return requesterId;
  }, Effect.uninterruptible).bind(this);
  hasAgentMessageFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: ReadonlySet<string>,
  ): boolean {
    return ml<boolean>("turnQuery", {
      state: this.#s,
      kind: "hasAgentMessageFromTurnTo",
      agentId,
      turnId,
      recipientAgentId,
      turnRequestIds: [...turnRequestIds],
    });
  }
  hasAgentReplyOrRequestFromTurnTo(
    agentId: string,
    turnId: string,
    recipientAgentId: string,
    turnRequestIds: ReadonlySet<string>,
  ): boolean {
    return ml<boolean>("turnQuery", {
      state: this.#s,
      kind: "hasAgentReplyOrRequestFromTurnTo",
      agentId,
      turnId,
      recipientAgentId,
      turnRequestIds: [...turnRequestIds],
    });
  }
  hasReplyFromTurn(agentId: string, turnId: string, requestId: string, recipientAgentId: string): boolean {
    return ml<boolean>("turnQuery", {
      state: this.#s,
      kind: "hasReplyFromTurn",
      agentId,
      turnId,
      requestId,
      recipientAgentId,
    });
  }
  sentFromTurn(agentId: string, turnId: string): { recipientAgentIds: string[]; text: string }[] {
    return ml<Array<{ recipientAgentIds: string[]; text: string }>>("turnQuery", {
      state: this.#s,
      kind: "sentFromTurn",
      agentId,
      turnId,
    });
  }
  hasRequestFromTurn(agentId: string, turnId: string): boolean {
    return ml<boolean>("turnQuery", {
      state: this.#s,
      kind: "hasRequestFromTurn",
      agentId,
      turnId,
    });
  }
  routineDeliveryOfRequest(agentId: string, requestMessageId: string): DeliveryContext | null {
    return mo<DeliveryContext | null>("routineDeliveryOfRequest", {
      state: this.#s,
      agentId,
      requestMessageId,
    });
  }
  routineRunTurns(deliveryId: string): { turnIds: string[]; waiting: boolean } | null {
    return ml<{ turnIds: string[]; waiting: boolean } | null>("routineRunTurns", {
      state: this.#s,
      deliveryId,
    });
  }
  markStarting = (deliveryId: string) => this.#tr(deliveryId, { kind: "start" }).pipe(Effect.asVoid);
  markRunning = (deliveryId: string, turnId: string) =>
    this.#tr(deliveryId, { kind: "run", turnId }).pipe(Effect.asVoid);
  markTerminal = (
    deliveryId: string,
    status: Extract<QueueDeliveryStatus, "completed" | "failed" | "interrupted">,
    error: string | null = null,
  ) => this.#tr(deliveryId, { kind: "terminal", status }, error).pipe(Effect.asVoid);
  outgoingRequestStatus(
    delivery: Pick<QueueDelivery, "id" | "messageId" | "recipientAgentId" | "status">,
    expectsReply: boolean,
    holders: ReadonlyMap<string, ReadonlySet<string>> = this.#rh(),
  ): QueueDeliveryStatus {
    if (!expectsReply) return delivery.status;
    if (delivery.status === "completed")
      return this.heldByTask(delivery.recipientAgentId, delivery.messageId, undefined, holders)
        ? "running"
        : "completed";
    const working = delivery.status === "starting" || delivery.status === "running";
    return working && this.#answeredRequest(delivery.id) ? "completed" : delivery.status;
  }
  #answeredRequest(deliveryId: string): boolean {
    return ml<boolean>("answeredRequest", { state: this.#s, deliveryId });
  }
  cancel = Effect.fn("MailboxStore.cancel")(function* (
    this: MailboxStore,
    agentId: string,
    deliveryId: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      this.cancelNow(agentId, deliveryId);
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  cancelNow(agentId: string, deliveryId: string): void {
    this.#aqn(deliveryId);
    const delivery = this.#ad(agentId, deliveryId);
    if (!delivery) throw new Error(sourceText("error.backend.queuedMessageNotFound"));
    if (delivery.status !== "queued") throw new Error(sourceText("error.backend.cancelQueuedOnly"));
    this.#finishCancellation(delivery, true);
  }
  restorePersistedState(): void {
    this.#s = normalizeStoredState(readStoredMailboxState(this.#d.readMailboxState()).state);
    this.#m("bumpGeneration");
    if (!this.#d.connection.isTransaction) this.#cc();
  }
  #aqe(deliveryId: string): void {
    this.#aqn(deliveryId);
    if (this.#dbi(deliveryId)?.editId) throw new Error(sourceText("error.backend.messageBeingEdited"));
  }
  beginQueueEdit(agentId: string, deliveryId: string, editId: string): void {
    const delivery = this.#ad(agentId, deliveryId);
    const native = requireNative(
      mn.callNative({
        op: "beginQueueEditPlan",
        delivery: delivery ?? null,
        editId,
        queueUpdating: this.#m("queueUpdateHas", { deliveryId }) === true,
      }),
    );
    if (native.error === "beingSaved") throw new Error(sourceText("error.backend.messageBeingSaved"));
    if (native.error === "notQueued")
      throw new QueueEditRejectedError(sourceText("error.backend.queuedMessageUnavailable"));
    if (native.error === "editedElsewhere")
      throw new QueueEditRejectedError(sourceText("error.backend.editedOnOtherDevice"));
    if (!delivery) throw new QueueEditRejectedError(sourceText("error.backend.queuedMessageUnavailable"));
    const previous = delivery.editId;
    delivery.editId = editId;
    this.#ca("deliveryIds", delivery.id);
    try {
      this.#ps("delivery.edit-started");
    } catch (error) {
      if (previous === undefined) delete delivery.editId;
      else delivery.editId = previous;
      throw error;
    }
    this.#m("editHoldSet", { deliveryId: delivery.id, editId, startedAt: Date.now() });
  }
  retainQueueEditAttachments(agentId: string, deliveryId: string, editId: string, draftIds: string[]): void {
    const plan = ml<{
      error: string | null;
      draftGoneId: string | null;
      draftIndices: number[];
    }>("retainQueueEditPlan", {
      state: this.#s,
      agentId,
      deliveryId,
      editId,
      draftIds,
      queueUpdating: this.#m("queueUpdateHas", { deliveryId }) === true,
    });
    if (plan.draftGoneId) throw draftGone(plan.draftGoneId);
    if (plan.error === "beingSaved") throw new Error(sourceText("error.backend.messageBeingSaved"));
    if (plan.error === "editUnavailable") throw new QueueEditRejectedError(sourceText("error.backend.editUnavailable"));
    if (plan.error === "countInvalid") throw new Error("Invalid edit attachment count.");
    if (plan.error !== null) throw new Error(plan.error);
    const drafts = plan.draftIndices.map((index) => draftAt(this.#s.drafts, index));
    const previous = drafts.map((draft) => draft.ownerEditId);
    for (const draft of drafts) {
      draft.ownerEditId = editId;
      this.#ca("draftIds", draft.id);
    }
    try {
      this.#ps("delivery.edit-attachments-retained");
    } catch (error) {
      drafts.forEach((draft, index) => {
        const ownerEditId = previous[index];
        if (ownerEditId === undefined) delete draft.ownerEditId;
        else draft.ownerEditId = ownerEditId;
      });
      throw error;
    }
  }
  finishedQueueEditAction(agentId: string, deliveryId: string, editId: string): QueueEditOutcome | undefined {
    const delivery = this.#ad(agentId, deliveryId);
    return delivery?.finishedEditOutcomes?.[editId]?.action;
  }
  matchesFinishedQueueSave(
    agentId: string,
    deliveryId: string,
    editId: string,
    text: string,
    keepAttachmentIds: string[],
    attachmentDraftIds: string[],
  ): boolean {
    const delivery = this.#ad(agentId, deliveryId);
    const native = requireNative(
      mn.callNative({
        op: "matchesFinishedQueueSave",
        delivery: delivery ?? null,
        editId,
        text,
        keepAttachmentIds,
        attachmentDraftIds,
      }),
    );
    return native.value === true;
  }
  finishQueueEdit(agentId: string, deliveryId: string, editId: string): void {
    this.#aqn(deliveryId);
    const delivery = this.#ad(agentId, deliveryId);
    if (!delivery || delivery.editId !== editId)
      throw new QueueEditRejectedError(sourceText("error.backend.editUnavailable"));
    this.#finishCancellation(delivery, false);
  }
  #finishCancellation(delivery: StoredDelivery, cancelDelivery: boolean): void {
    const editId = delivery.editId;
    const previousStatus = delivery.status;
    const previousOutcomes = delivery.finishedEditOutcomes;
    const released = editId ? this.#s.drafts.filter((draft) => draft.ownerEditId === editId) : [];
    const previousRetention = released.map((draft) => draft.preserveOnRestart);
    const nativeFinish = requireTruthyNative(
      mn.operations.finishCancellationDecisionNative.from(
        cancelDelivery,
        Boolean(editId),
        previousOutcomes !== undefined,
      ),
    );
    if (nativeFinish.setCancelled === true) delivery.status = "cancelled";
    if (nativeFinish.recordFinishedCancel === true && editId)
      recordFinishedQueueEdit(delivery, editId, { action: "cancel" });
    delete delivery.editId;
    for (const draft of released) {
      delete draft.ownerEditId;
      draft.preserveOnRestart = true;
      this.#ca("draftIds", draft.id);
    }
    this.#ca("deliveryIds", delivery.id);
    try {
      this.#ps(nativeFinish.persistKind === "delivery.cancelled" ? "delivery.cancelled" : "delivery.edit-finished");
    } catch (error) {
      delivery.status = previousStatus;
      if (editId === undefined) delete delivery.editId;
      else delivery.editId = editId;
      if (previousOutcomes === undefined) delete delivery.finishedEditOutcomes;
      else delivery.finishedEditOutcomes = previousOutcomes;
      released.forEach((draft, index) => {
        if (editId !== undefined) draft.ownerEditId = editId;
        const preserveOnRestart = previousRetention[index];
        if (preserveOnRestart === undefined) delete draft.preserveOnRestart;
        else draft.preserveOnRestart = preserveOnRestart;
      });
      throw error;
    }
    this.#m("editHoldDelete", { deliveryId: delivery.id });
  }
  #aqn(deliveryId: string): void {
    if (this.#m("queueUpdateHas", { deliveryId }) === true)
      throw new Error(sourceText("error.backend.messageBeingSaved"));
  }
  updateQueuedMessage(
    agentId: string,
    deliveryId: string,
    text: string,
    keepAttachmentIds: string[],
    attachmentDraftIds: string[],
    editId?: string,
    sender?: ConversationMessageSender,
  ) {
    return Effect.gen({ self: this }, function* () {
      yield* storedSync(() => this.#aqn(deliveryId));
      this.#m("queueUpdateAdd", { deliveryId });
      yield* this.#updateQueuedMessageEffect(
        agentId,
        deliveryId,
        text,
        keepAttachmentIds,
        attachmentDraftIds,
        editId,
        sender,
      ).pipe(
        Effect.ensuring(
          Effect.sync(() => {
            this.#m("queueUpdateDelete", { deliveryId });
          }),
        ),
      );
    }).pipe(Effect.uninterruptible);
  }
  #updateQueuedMessageEffect = Effect.fn("MailboxStore.updateQueuedMessage")(function* (
    this: MailboxStore,
    agentId: string,
    deliveryId: string,
    text: string,
    keepAttachmentIds: string[],
    attachmentDraftIds: string[],
    editId: string | undefined,
    sender: ConversationMessageSender | undefined,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const delivery = this.#ad(agentId, deliveryId);
      if (!delivery) throw new Error(sourceText("error.backend.queuedMessageNotFound"));
      if (delivery.status !== "queued") throw new Error(sourceText("error.backend.editQueuedOnly"));
      if (delivery.editId !== editId) throw new Error(sourceText("error.backend.editedOnOtherDevice"));
      const message = this.#requireMessage(delivery.messageId);
      const validation = ml<{
        error: string | null;
        draftGoneId: string | null;
        data: {
          normalizedText: string;
          draftIndices: number[];
          oldAttachmentPaths: string[];
          draftAttachmentPaths: string[];
        } | null;
      }>("queuedEditValidate", {
        state: this.#s,
        agentId,
        deliveryId,
        text,
        keepAttachmentIds,
        attachmentDraftIds,
        ...(editId === undefined ? {} : { editId }),
      });
      const validationError = mailboxError(validation);
      if (validationError) throw validationError;
      if (!validation.data) throw new Error("Native operation is unavailable.");
      const normalizedText = validation.data.normalizedText;
      const drafts = validation.data.draftIndices.map((index) => draftAt(this.#s.drafts, index));
      const oldAttachmentPaths = validation.data.oldAttachmentPaths;
      const draftAttachmentPaths = validation.data.draftAttachmentPaths;
      const previous = structuredClone(message);
      const previousOutcomes = delivery.finishedEditOutcomes ? { ...delivery.finishedEditOutcomes } : undefined;
      let newAttachmentPaths: string[] = [];
      let releasedOwned: StoredDraft[] = [];
      {
        const updated = yield* Effect.result(
          Effect.gen({ self: this }, function* () {
            try {
              const committedDrafts = draftAttachmentPaths.length
                ? yield* this.#f
                    .commitMessageTransfer(
                      `${message.id}-edit-${randomUUID()}`,
                      message.sender,
                      this.#dom(message.id).map((candidate) => candidate.recipientAgentId),
                      message.id,
                      new Date().toISOString(),
                      draftAttachmentPaths,
                    )
                    .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })))
                : [];
              const applied = ml<{
                text: string;
                attachments: StoredAttachment[];
                newAttachmentPaths: string[];
                finishedEditOutcomes: StoredDelivery["finishedEditOutcomes"];
                senderMemberAction: "set" | "delete" | "keep";
                senderMember: ConversationMessageSender | null;
              }>("queuedEditApply", {
                message,
                delivery,
                drafts,
                editId: editId ?? null,
                text: normalizedText,
                rawText: text,
                keepAttachmentIds,
                attachmentDraftIds,
                committed: committedDrafts,
                sender: sender ?? null,
              });
              message.text = applied.text;
              message.attachments = applied.attachments;
              if (applied.senderMemberAction === "set") {
                const member = applied.senderMember;
                if (!isConversationMessageSender(member)) throw new Error("Native operation is unavailable.");
                message.senderMember = member;
              } else if (applied.senderMemberAction === "delete") delete message.senderMember;
              newAttachmentPaths = applied.newAttachmentPaths;
              if (editId) {
                delete delivery.editId;
                delivery.finishedEditOutcomes = applied.finishedEditOutcomes;
              }
              const draftIds = new Set(attachmentDraftIds);
              this.#s.drafts = this.#s.drafts.filter((draft) => !draftIds.has(draft.id));
              if (editId) {
                releasedOwned = this.#s.drafts.filter((draft) => draft.ownerEditId === editId);
                for (const draft of releasedOwned) delete draft.ownerEditId;
              }
              this.#ca("messageIds", message.id);
              this.#ca("deliveryIds", delivery.id);
              this.#cam("draftIds", [...draftIds, ...releasedOwned.map((draft) => draft.id)]);
              this.#ps("message.updated", `mailbox:message-updated:${deliveryId}:${randomUUID()}`, oldAttachmentPaths);
            } catch (cause) {
              return yield* new StoredStateFailure({ cause });
            }
          }),
        );
        if (Result.isFailure(updated)) {
          const error = updated.failure.cause;
          message.text = previous.text;
          message.attachments = previous.attachments;
          setSenderMember(message, previous.senderMember);
          if (editId) {
            delivery.editId = editId;
            if (previousOutcomes) delivery.finishedEditOutcomes = previousOutcomes;
            else delete delivery.finishedEditOutcomes;
            for (const draft of releasedOwned) draft.ownerEditId = editId;
          }
          for (const draft of drafts) {
            if (!this.#s.drafts.some((candidate) => candidate.id === draft.id)) this.#s.drafts.push(draft);
          }
          yield* this.#f
            .removeAttachmentDirectories(newAttachmentPaths)
            .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
          throw error;
        }
      }
      yield* this.#f
        .removeAttachmentDirectories(drafts.map((draft) => draft.path))
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      yield* this.#dfo();
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, this.#holdQueueEditDrafts);
  reorderQueue = Effect.fn("MailboxStore.reorderQueue")(function* (
    this: MailboxStore,
    agentId: string,
    deliveryIds: string[],
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const allQueued = this.#s.deliveries.filter(
        (delivery) => delivery.recipientAgentId === agentId && delivery.status === "queued",
      );
      const plan = ml<{ error: string | null; orders: number[] }>("reorderQueuePlan", {
        state: this.#s,
        agentId,
        deliveryIds,
      });
      if (plan.error === "error.backend.queueOrderStale") throw new Error(sourceText("error.backend.queueOrderStale"));
      if (plan.error !== null) throw new Error(plan.error);
      const orders = plan.orders;
      const previousOrders = allQueued.map((delivery) => delivery.queueOrder);
      allQueued.forEach((delivery, index) => {
        delivery.queueOrder = orders[index] ?? delivery.queueOrder;
        this.#ca("deliveryIds", delivery.id);
      });
      try {
        this.#ps("queue.reordered");
      } catch (error) {
        allQueued.forEach((delivery, index) => {
          delivery.queueOrder = previousOrders[index] ?? delivery.queueOrder;
          this.#cd("deliveryIds", delivery.id);
        });
        throw error;
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  markSteering = (deliveryId: string, turnId: string) =>
    this.#tr(deliveryId, { kind: "steer", turnId }).pipe(Effect.asVoid);
  restoreUnsteered = (deliveryId: string, turnId: string) =>
    this.#tr(deliveryId, { kind: "restoreSteer", turnId }).pipe(Effect.asVoid);
  moveSteerToTurn = (agentId: string, turnId: string) => this.#tr(turnId, { kind: "moveSteer", agentId });
  markSteerFallback = (deliveryId: string, steerFallback: QueueSteerFallback) =>
    this.#tr(deliveryId, { kind: "fallback", value: steerFallback }).pipe(Effect.asVoid);
  restoreQueued = (deliveryId: string) => this.#tr(deliveryId, { kind: "restore" }).pipe(Effect.asVoid);
  requeueFailed = (deliveryId: string) => this.#tr(deliveryId, { kind: "retry" }).pipe(Effect.asVoid);
  requeueRefused = (deliveryId: string, resumeAfterUsageLimit?: UsageLimitContinuation, finished = false) =>
    this.#tr(deliveryId, { kind: "refused", finished }, null, resumeAfterUsageLimit).pipe(Effect.asVoid);
  markContinuationRecapsSent = Effect.fn("MailboxStore.markContinuationRecapsSent")(function* (
    this: MailboxStore,
    agentId: string,
    sentWorkSteps: ReadonlyMap<string, string>,
    lane: string | null,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const updates = ml<Array<{ id: string; continuation: UsageLimitContinuation }>>("markContinuationRecapsSent", {
        ...this.#lanes(),
        agentId,
        sentWorkSteps: [...sentWorkSteps],
        lane,
      });
      for (const update of updates) {
        const delivery = this.#s.deliveries.find((candidate) => candidate.id === update.id);
        if (!delivery) continue;
        delivery.resumeAfterUsageLimit = update.continuation;
        this.#ca("deliveryIds", delivery.id);
      }
      if (updates.length > 0) this.#ps("delivery.updated");
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  requeueAfterRestart = (deliveryId: string, routineRetry: boolean) =>
    this.#tr(deliveryId, { kind: "restart", routineRetry });
  requeueForPlan = (deliveryId: string, turnId: string) =>
    this.#tr(deliveryId, { kind: "plan", turnId }).pipe(Effect.asVoid);
  settlePlanContinuations = Effect.fn("MailboxStore.settlePlanContinuations")(function* (
    this: MailboxStore,
    agentId: string,
    taskId?: string | null,
  ): Effect.fn.Return<string[], StoredStateFailure> {
    try {
      const updates = ml<
        Array<{
          id: string;
          patch: Pick<StoredDelivery, "status" | "turnId" | "error" | "planContinuation">;
        }>
      >("settlePlanContinuations", {
        ...this.#lanes(),
        agentId,
        ...(taskId === undefined ? {} : { taskId }),
      });
      const patches = new Map(updates.map((update) => [update.id, update.patch]));
      const settled: string[] = [];
      const snapshots: Array<[StoredDelivery, StoredDelivery]> = [];
      for (const delivery of this.#s.deliveries) {
        const patch = patches.get(delivery.id);
        if (!patch) continue;
        snapshots.push([delivery, structuredClone(delivery)]);
        Object.assign(delivery, patch);
        this.#ca("deliveryIds", delivery.id);
        settled.push(delivery.id);
      }
      if (settled.length > 0) {
        try {
          this.#ps("delivery.updated");
        } catch (error) {
          for (const [delivery, previous] of snapshots) {
            restoreObject(delivery, previous);
            this.#cd("deliveryIds", delivery.id);
          }
          throw error;
        }
      }
      return settled;
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  hasUnfinishedDelivery(agentId: string): boolean {
    return ml<boolean>("hasUnfinishedDelivery", { state: this.#s, agentId });
  }
  hasUnfinishedDeliveryOutsideTasks(
    agentId: string,
    includeChannels: boolean,
    exceptQueued: readonly string[] = [],
    includeMessaging = true,
  ): boolean {
    return ml<boolean>("hasUnfinishedDeliveryOutsideTasks", {
      ...this.#lanes(),
      agentId,
      includeChannels,
      exceptQueued: [...exceptQueued],
      includeMessaging,
    });
  }
  hasQueuedDelivery(agentId: string): boolean {
    return ml<boolean>("hasQueuedDelivery", { state: this.#s, agentId });
  }
  hasStartedDelivery(agentId: string): boolean {
    return ml<boolean>("hasStartedDelivery", { state: this.#s, agentId });
  }
  unresolvedAgentIds(): Set<string> {
    return new Set(ml<string[]>("unresolvedAgentIds", { state: this.#s }));
  }
  unresolvedDeliveries(): DeliveryContext[] {
    return mo<DeliveryContext[]>("unresolvedDeliveries", { state: this.#s });
  }
  recoverAsInterrupted = (deliveryId: string, reason: string) =>
    this.#tr(deliveryId, { kind: "recover" }, reason).pipe(Effect.asVoid);
  resolveAttachment = Effect.fn("MailboxStore.resolveAttachment")(function* (
    this: MailboxStore,
    id: string,
  ): Effect.fn.Return<{ path: string; mimeType: string; name: string } | null, StoredStateFailure> {
    try {
      const draft = this.#s.drafts.find((candidate) => candidate.id === id);
      if (draft)
        return yield* this.#f
          .resolveDraft(draft)
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      for (const message of this.#s.messages) {
        const attachment = messageFiles(message).find((candidate) => candidate.id === id);
        if (attachment)
          return attachment.deletedAt
            ? null
            : yield* this.#f
                .resolveTransfer(attachment)
                .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      }
      const generated = this.#s.generatedAttachments.find((candidate) => candidate.id === id);
      if (generated)
        return generated.deletedAt
          ? null
          : yield* this.#f
              .resolveTransfer(generated)
              .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      return null;
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  listStoredFiles(): MailboxStoredFile[] {
    return ml<MailboxStoredFile[]>("listStoredFiles", {
      state: this.#s,
      messageDates: this.#s.messages.map((message) => Date.parse(message.createdAt)),
    });
  }
  deleteStoredFile = Effect.fn("MailboxStore.deleteStoredFile")(function* (
    this: MailboxStore,
    fileId: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const managedPaths = new Map<string, string | null>();
      for (const path of new Set(this.#ufr(fileId).map((target) => target.path)))
        managedPaths.set(path, yield* this.#f.managedTransferFile(path).pipe(toStoredStateFailure));
      const records = this.#fileRecords();
      const targets = this.#ufr(fileId);
      const previous = structuredClone(this.#s);
      const previousChanges = this.#snapshotChanges();
      const deletedAt = new Date().toISOString();
      for (const target of targets) target.deletedAt = deletedAt;
      for (const message of this.#s.messages) {
        if (messageFiles(message).some((attachment) => targets.includes(attachment)))
          this.#ca("messageIds", message.id);
      }
      for (const attachment of this.#s.generatedAttachments) {
        if (targets.includes(attachment)) this.#ca("generatedAttachmentIds", attachment.id);
      }
      const inUse = new Set(records.filter((record) => !record.deletedAt).map((record) => record.path));
      const deletions: string[] = [];
      for (const path of new Set(targets.map((target) => target.path))) {
        const managed = inUse.has(path) ? null : managedPaths.get(path);
        if (managed) deletions.push(managed);
      }
      try {
        this.#ps("mailbox.file-deleted", `mailbox:file-deleted:${randomUUID()}`, deletions);
        this.#m("discardSnapshot", { snapshotId: previousChanges });
      } catch (error) {
        this.#s = previous;
        this.#restoreChanges(previousChanges);
        throw error;
      }
      yield* this.#dfo();
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  #fileRecords(): StoredAttachment[] {
    return [...this.#s.messages.flatMap(messageFiles), ...this.#s.generatedAttachments];
  }
  #ufr(fileId: string): StoredAttachment[] {
    const targets = this.#fileRecords().filter((record) => record.id === fileId && !record.deletedAt);
    if (targets.length === 0) throw new Error(sourceText("error.backend.fileGone"));
    return targets;
  }
  verifyDeliveryAttachments = Effect.fn("MailboxStore.verifyDeliveryAttachments")(function* (
    this: MailboxStore,
    deliveryId: string,
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const delivery = this.#dbi(deliveryId);
      if (!delivery) throw new Error(`Unknown delivery: ${deliveryId}`);
      const message = this.#requireMessage(delivery.messageId);
      for (const attachment of message.attachments) {
        const resolved = yield* this.#f
          .resolveTransfer(attachment)
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        if (!resolved) throw new Error(sourceText("error.backend.managedAttachmentChanged", { name: attachment.name }));
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  stageGeneratedAttachments = Effect.fn("MailboxStore.stageGeneratedAttachments")(function* (
    this: MailboxStore,
    input: { sources: GeneratedAttachmentSource[]; ownerAgentId?: string; ownerThreadId?: string | null },
  ): Effect.fn.Return<AttachmentSummary[], StoredStateFailure> {
    try {
      const attachments = yield* this.#f
        .stageGenerated(input)
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      this.#m("stagedPutMany", { attachments });
      return attachments.map(toAttachmentSummary);
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  persistGeneratedAttachmentsWithConversation(
    snapshot: ConversationSnapshot,
    eventType: string,
    detail: unknown,
    attachmentIds: string[],
  ): ConversationSnapshot {
    const staged = attachmentIds.map((id) => {
      const attachment = this.#sg(id);
      if (!attachment) throw new Error(`Staged generated attachment is missing: ${id}`);
      return attachment;
    });
    const nextState: StoredState = {
      ...this.#s,
      generatedAttachments: [...this.#s.generatedAttachments, ...staged],
    };
    const changedMessages = snapshot.messages.filter((message) =>
      message.attachments?.some((attachment) => attachmentIds.includes(attachment.id)),
    );
    this.#cam(
      "generatedAttachmentIds",
      staged.map((attachment) => attachment.id),
    );
    const persisted = this.#d.persistConversationChangesAndMailbox(
      snapshot,
      changedMessages,
      eventType,
      detail,
      nextState,
      this.#exportChanges(),
      "attachment.generated-batch",
    );
    this.#s = nextState;
    this.#cc();
    this.#m("stagedDeleteMany", { ids: [...attachmentIds] });
    return persisted;
  }
  persistGeneratedAttachmentsWith<T>(attachmentIds: readonly string[], eventType: string, write: () => T): T {
    if (attachmentIds.length === 0) return write();
    const staged = attachmentIds.map((id) => {
      const attachment = this.#sg(id);
      if (!attachment) throw new Error(`Staged generated attachment is missing: ${id}`);
      return attachment;
    });
    const nextState: StoredState = {
      ...this.#s,
      generatedAttachments: [...this.#s.generatedAttachments, ...staged],
    };
    const stagedIds = staged.map((attachment) => attachment.id);
    this.#cam("generatedAttachmentIds", stagedIds);
    let result: T;
    try {
      result = this.#d.persistMailboxChangesWith(nextState, this.#exportChanges(), eventType, write);
    } catch (error) {
      this.#cdm("generatedAttachmentIds", stagedIds);
      throw error;
    }
    this.#s = nextState;
    this.#cc();
    this.#m("stagedDeleteMany", { ids: [...attachmentIds] });
    return result;
  }
  discardStagedGeneratedAttachments = Effect.fn("MailboxStore.discardStagedGeneratedAttachments")(function* (
    this: MailboxStore,
    attachmentIds: string[],
  ): Effect.fn.Return<void, StoredStateFailure> {
    try {
      const removed: StoredGeneratedAttachment[] = JSON.parse(
        JSON.stringify(this.#m("stagedTakeMany", { ids: [...attachmentIds] })),
      );
      if (removed.length === 0) return;
      yield* this.#f.discardGenerated(removed).pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  attachmentSha256(attachmentId: string): string | null {
    const staged = this.#sg(attachmentId);
    if (staged) return staged.sha256;
    return this.#fileRecords().find((record) => record.id === attachmentId && !record.deletedAt)?.sha256 ?? null;
  }
  attachmentPath(attachmentId: string): string | null {
    const staged = this.#sg(attachmentId);
    if (staged) return staged.path;
    return this.#fileRecords().find((record) => record.id === attachmentId && !record.deletedAt)?.path ?? null;
  }
  knownAttachmentSizes(attachmentIds: ReadonlySet<string>): Map<string, ImageSize> {
    const sizes = new Map<string, ImageSize>();
    for (const id of attachmentIds) {
      const size = this.#f.imageSizes.get(id);
      if (size) sizes.set(id, size);
    }
    return sizes;
  }
  attachmentPaths(attachmentIds: ReadonlySet<string>): Map<string, string> {
    return new Map(
      ml<Array<[string, string]>>("attachmentPaths", {
        state: this.#s,
        attachmentIds: [...attachmentIds],
        stagedEntries: [...attachmentIds].flatMap((id) => {
          const staged = this.#sg(id);
          return staged ? [{ id, path: staged.path }] : [];
        }),
      }),
    );
  }
  storeGeneratedAttachment = Effect.fn("MailboxStore.storeGeneratedAttachment")(function* (
    this: MailboxStore,
    input: {
      sourcePath?: string;
      bytes?: Uint8Array;
      kind?: "image" | "video";
      name?: string;
      mimeType?: string;
      ownerAgentId?: string;
      ownerThreadId?: string | null;
    },
  ): Effect.fn.Return<AttachmentSummary, StoredStateFailure> {
    try {
      const attachment = yield* this.#f
        .storeGenerated(input)
        .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
      this.#s.generatedAttachments.push(attachment);
      this.#ca("generatedAttachmentIds", attachment.id);
      try {
        this.#ps("attachment.generated");
        return toAttachmentSummary(attachment);
      } catch (error) {
        this.#s.generatedAttachments = this.#s.generatedAttachments.filter(
          (candidate) => candidate.id !== attachment.id,
        );
        yield* this.#f
          .removeAttachmentDirectories([attachment.path])
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        throw error;
      }
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  stageGeneratedBytes = Effect.fn("MailboxStore.stageGeneratedBytes")(function* (
    this: MailboxStore,
    input: { bytes: Uint8Array; name: string; mimeType: string; ownerAgentId?: string; ownerThreadId?: string | null },
  ): Effect.fn.Return<AttachmentSummary, StoredStateFailure> {
    const attachment = yield* this.#f
      .storeGenerated(input)
      .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    this.#m("stagedPutMany", { attachments: [attachment] });
    return toAttachmentSummary(attachment);
  }, Effect.uninterruptible).bind(this);
  stageGeneratedCopy = Effect.fn("MailboxStore.stageGeneratedCopy")(function* (
    this: MailboxStore,
    input: NativeRecord<"MailboxStoreStageGeneratedCopyInput">,
  ): Effect.fn.Return<AttachmentSummary, StoredStateFailure> {
    const attachment = yield* this.#f
      .storeGenerated(input)
      .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
    this.#m("stagedPutMany", { attachments: [attachment] });
    return toAttachmentSummary(attachment);
  }, Effect.uninterruptible).bind(this);
  listExportAttachments = Effect.fn("MailboxStore.listExportAttachments")(function* (
    this: MailboxStore,
  ): Effect.fn.Return<ExportedAttachmentFile[], StoredStateFailure> {
    try {
      const files: ExportedAttachmentFile[] = [];
      for (const [index, message] of this.#s.messages.entries()) {
        for (const attachment of messageFiles(message)) {
          if (attachment.deletedAt) continue;
          const file = yield* this.#f
            .exportAttachment(attachment, { id: message.id, index })
            .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
          if (file) files.push(file);
        }
      }
      for (const attachment of this.#s.generatedAttachments) {
        if (attachment.deletedAt) continue;
        const file = yield* this.#f
          .exportAttachment(attachment)
          .pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
        if (file) files.push(file);
      }
      return files;
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible).bind(this);
  queuedPositions(): Map<string, number> {
    return new Map(ml<Array<[string, number]>>("queuedPositions", { state: this.#s }));
  }
  readonly #tr = Effect.fn("MailboxStore.transition")(function* (
    this: MailboxStore,
    id: string,
    action: mn.DeliveryAction,
    error: string | null = null,
    continuation?: UsageLimitContinuation,
  ): Effect.fn.Return<boolean, StoredStateFailure> {
    try {
      const delivery = this.#dbi(id);
      if (action.kind === "start" && delivery?.status === "queued" && delivery.editId && !this.#isHeldByEdit(delivery))
        this.#finishCancellation(delivery, false);
      if (action.kind === "start" || action.kind === "steer") this.#aqe(id);
      if (!delivery) {
        if (action.kind === "restoreSteer" || action.kind === "moveSteer" || action.kind === "restart") return false;
        throw new Error(`Unknown delivery: ${id}`);
      }
      const restart = action.kind === "restart" ? `${RESTARTED_RESULT_KEY_PREFIX}${id}` : null;
      const change = mn.deliveryTransitionNative(
        delivery,
        action,
        action.kind === "terminal" && action.status !== "completed" && this.#answeredRequest(id),
        restart ? this.#mb(delivery.messageId) : undefined,
        restart !== null && this.#s.idempotency[restart] !== undefined,
      );
      if (!change) return false;
      if (change.reportError && error !== null) change.patch.error = redactText(error);
      if (continuation) change.patch.resumeAfterUsageLimit = continuation;
      const turn = change.rememberTurn ? `${RESTARTED_TURN_KEY_PREFIX}${id}:${delivery.turnId}` : null;
      if (action.kind === "start") delete delivery.steerFallback;
      const previous = structuredClone(delivery);
      if (action.kind === "steer") delete delivery.steerFallback;
      if (restart) this.#rik(restart, delivery.messageId);
      if (turn) this.#rik(turn, delivery.messageId);
      Object.assign(delivery, change.patch);
      if (change.patch.status === "queued") delete delivery.steeredAt;
      this.#ca("deliveryIds", delivery.id);
      try {
        this.#ps("delivery.updated");
      } catch (cause) {
        restoreObject(delivery, previous);
        this.#cd("deliveryIds", delivery.id);
        if (restart) this.forgetIdempotencyKey(restart);
        if (turn) this.forgetIdempotencyKey(turn);
        throw cause;
      }
      return true;
    } catch (cause) {
      return yield* new StoredStateFailure({ cause });
    }
  }, Effect.uninterruptible);
  #requireMessage(id: string, messages?: ReadonlyMap<string, StoredMessage>): StoredMessage {
    const message = messages ? messages.get(id) : this.#mb(id);
    if (!message) throw new Error(`Mailbox message is missing: ${id}`);
    return message;
  }
  #readStateEffect = Effect.fn("MailboxStore.readState")(function* (
    this: MailboxStore,
  ): Effect.fn.Return<StoredState, StoredStateFailure> {
    const loaded = yield* Effect.result(storedIO(() => readFile(this.#p, "utf8")));
    if (Result.isFailure(loaded)) {
      const error = loaded.failure.cause;
      if (isRecord(error) && error.code === "ENOENT") return structuredClone(EMPTY_STATE);
      return yield* loaded.failure;
    }
    if (isEmptyStoredFile(loaded.success)) return structuredClone(EMPTY_STATE);
    return yield* storedSync(() => {
      const value = parseStoredJson(this.#p, loaded.success, (storedValue) =>
        requireNative(
          mn.operations.toCurrentMailboxStateNative.from.document<DynamicRecord>(
            "object",
            storedValue,
            INPUT_LIMITS.routineName,
            INPUT_LIMITS.accountName,
            INPUT_LIMITS.identifier,
          ),
        ),
      );
      if (!value || !isStoredState(value)) throw new Error(sourceText("error.backend.mailboxStateCorrupt"));
      return value;
    });
  });
  #ps(
    eventType = "mailbox.updated",
    commandId = `mailbox:${eventType}:${randomUUID()}`,
    fileDeletions: string[] = [],
    replaceAll = false,
  ): void {
    this.#m("bumpGeneration");
    const ownsTransaction = !this.#d.connection.isTransaction;
    const wrote = replaceAll
      ? this.#d.replaceMailboxState(commandId, this.#s, eventType, fileDeletions, true)
      : this.#d.applyMailboxChanges(
          commandId,
          this.#s,
          { ...this.#exportChanges(), rowLookup: this.#rowLookup },
          eventType,
          fileDeletions,
        );
    if (!wrote || !ownsTransaction) return;
    this.#cc();
  }
  readonly #rowLookup: MailboxRowLookup = {
    message: (id) => this.#mb(id),
    delivery: (id) => this.#dbi(id),
  };
  #cc(): void {
    this.#m("clearChanges");
  }
  #snapshotChanges(): number {
    const raw = this.#m("snapshotChanges");
    if (!isDynamicRecord(raw) || typeof raw.snapshotId !== "number")
      throw new Error("Native operation is unavailable.");
    return raw.snapshotId;
  }
  #restoreChanges(snapshotId: number): void {
    this.#m("restoreChanges", { snapshotId });
  }
  #dfo = Effect.fn("MailboxStore.drainFileDeletionOutbox")(function* (this: MailboxStore) {
    const pending = yield* storedSync(() => this.#d.pendingFileDeletions());
    for (const item of pending) {
      const removed = yield* Effect.result(
        Effect.gen({ self: this }, function* () {
          yield* this.#f.remove(item.path).pipe(Effect.mapError(({ cause }) => new StoredStateFailure({ cause })));
          yield* storedSync(() => this.#d.completeFileDeletion(item.id));
        }),
      );
      if (Result.isFailure(removed)) {
        const error = removed.failure.cause;
        yield* storedSync(() =>
          this.#d.failFileDeletion(item.id, error instanceof Error ? error.message : String(error)),
        );
      }
    }
  }, Effect.uninterruptible);
}
function restoreObject<T extends object>(target: T, snapshot: T): void {
  for (const key of Object.keys(target)) Reflect.deleteProperty(target, key);
  Object.assign(target, snapshot);
}
export const normalizeStoredState = (value: StoredState): StoredState =>
  requireNative(mn.operations.normalizeStoredStateNative.document<StoredState>("object", value));
function setSenderMember(message: StoredMessage, sender: ConversationMessageSender | undefined): void {
  if (sender) message.senderMember = sender;
  else delete message.senderMember;
}
function readStoredMailboxState(stored: unknown): { state: StoredState; skippedRows: SkippedMailboxRow[] } {
  const nativeCurrent = requireNative(
    mn.operations.toCurrentMailboxStateNative.from.document<DynamicRecord>(
      "object",
      stored,
      INPUT_LIMITS.routineName,
      INPUT_LIMITS.accountName,
      INPUT_LIMITS.identifier,
    ),
  );
  const value: DynamicRecord = nativeCurrent ?? {};
  const messageRows = Array.isArray(value.messages) ? value.messages : [];
  const messagesReadable = messageRows.map((row) => isStoredMessage(row));
  const skippedMessageIds = new Set(
    messageRows.flatMap((row, index) => {
      if (messagesReadable[index]) return [];
      const nativeRowId = requireNative(mn.operations.storedRowIdNative(row));
      return [nativeRowId];
    }),
  );
  const keptMessageIds = new Set(
    messageRows.flatMap((row, index) => (messagesReadable[index] && isStoredMessage(row) ? [row.id] : [])),
  );
  const deliveryRows = Array.isArray(value.deliveries) ? value.deliveries : [];
  const idempotencyEntries = isRecord(value.idempotency) ? Object.entries(value.idempotency) : [];
  return requireNative(
    mn.operations.readStoredMailboxNative.document<{ state: StoredState; skippedRows: SkippedMailboxRow[] }>("json", {
      value,
      messagesReadable,
      deliveriesReadable: deliveryRows.map(
        (row) => isStoredDelivery(row) && !skippedMessageIds.has(row.messageId) && keptMessageIds.has(row.messageId),
      ),
      draftsReadable: (Array.isArray(value.drafts) ? value.drafts : []).map((row) => isStoredDraft(row)),
      generatedReadable: (Array.isArray(value.generatedAttachments) ? value.generatedAttachments : []).map((row) =>
        isStoredGeneratedAttachment(row),
      ),
      pausedReadable: (Array.isArray(value.pausedAgentIds) ? value.pausedAgentIds : []).map((row) => isString(row)),
      idempotencyEntries,
      idempotencyReadable: idempotencyEntries.map(
        (entry) => Array.isArray(entry) && isString(entry[1]) && !skippedMessageIds.has(entry[1]),
      ),
      reactionsReadable: (Array.isArray(value.reactions) ? value.reactions : []).map((row) => isStoredReaction(row)),
    }),
  );
}
function isStoredState(value: unknown): value is StoredState {
  const messages = isRecord(value) && Array.isArray(value.messages) ? value.messages : [];
  const deliveries = isRecord(value) && Array.isArray(value.deliveries) ? value.deliveries : [];
  const reactions = isRecord(value) && Array.isArray(value.reactions) ? value.reactions : [];
  return requireNative(
    mn.operations.isStoredStateNative({
      value,
      steerFallbacks: [...QUEUE_STEER_FALLBACKS],
      senderMemberFlags: messages.map((message) => {
        const senderMember = isRecord(message) ? message.senderMember : undefined;
        return senderMember === undefined || isConversationMessageSender(senderMember);
      }),
      steeredAtFlags: deliveries.map((delivery) => {
        const steeredAt = isRecord(delivery) ? delivery.steeredAt : undefined;
        return isString(steeredAt) && Number.isFinite(Date.parse(steeredAt));
      }),
      emojiFlags: reactions.map((reaction) => {
        const emoji = isRecord(reaction) ? reaction.emoji : undefined;
        return emoji !== undefined && isMessageReaction(emoji);
      }),
    }),
  );
}
const isStoredGeneratedAttachment = (value: unknown): value is StoredGeneratedAttachment =>
  requireNative(mn.operations.isStoredGeneratedNative(value));
const isStoredDraft = (value: unknown): value is StoredDraft => requireNative(mn.operations.isStoredDraftNative(value));
const voiceRecordingTransferId = (messageId: string): string =>
  requireNative(mn.operations.voiceTransferIdNative(messageId));
export const messageFiles = (message: StoredMessage): StoredAttachment[] =>
  message.voiceRecording ? [...message.attachments, message.voiceRecording] : [...message.attachments];
function isStoredMessage(value: unknown): value is StoredMessage {
  const senderMember = isRecord(value) ? value.senderMember : undefined;
  return requireNative(
    mn.operations.isStoredMessageNative(value, senderMember === undefined || isConversationMessageSender(senderMember)),
  );
}
function isStoredDelivery(value: unknown): value is StoredDelivery {
  const steeredAt = isRecord(value) ? value.steeredAt : undefined;
  return requireNative(
    mn.operations.isStoredDeliveryNative(
      value,
      [...QUEUE_STEER_FALLBACKS],
      isString(steeredAt) && Number.isFinite(Date.parse(steeredAt)),
    ),
  );
}
function isStoredReaction(value: unknown): value is StoredReaction {
  const emoji = isRecord(value) ? value.emoji : undefined;
  return requireNative(mn.operations.isStoredReactionNative(value, emoji !== undefined && isMessageReaction(emoji)));
}
function recordFinishedQueueEdit(delivery: StoredDelivery, editId: string, outcome: StoredFinishedEdit): void {
  delivery.finishedEditOutcomes = { ...(delivery.finishedEditOutcomes ?? {}), [editId]: outcome };
}
export const keptDraftExpired = (draft: StoredDraft, now: number): boolean =>
  requireNative(mn.operations.keptDraftExpiredNative.from(draft.createdAt, now, KEPT_DRAFT_MAX_AGE_MS));
function draftGone(id: string): Error {
  logger.warn("A message used an attachment draft that no longer exists.", { draftId: id });
  return new Error(sourceText("error.backend.attachmentDraftGone"));
}
