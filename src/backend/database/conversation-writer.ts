import { randomUUID } from "node:crypto";
import type { DatabaseSync } from "node:sqlite";
import type { ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../native-protocol-types";
import { nativeLibrary, requireNative } from "../native-request";
import { perfTimed } from "../perf-probe-hooks";
import { bridgeValue } from "../rust-backend";
import type { AgentRoster } from "./agent-roster";
import { changedMessagesOnly, prepareChanges, SUMMARY_EVENTS, writeProjection } from "./conversation-projection";
import * as conversationNative from "./conversation-writer-keys-native";
import type { ConversationWriterOptions, StreamedEvent } from "./conversation-writer-types";
import { type DatabaseCore, deleteReceiptsOf, deleteThreadAttachments } from "./database-core";
import { databaseRow, databaseRows, readColumns, requiredNumberColumn, requiredStringColumn } from "./database-rows";
import * as n0 from "./deleted-thread-messages";
import { currentConversationMessage } from "./legacy-conversation-message";
import { mutationSql, prepareMutation } from "./mutation";
import { coreRead, readQuery, readSql } from "./read-query";
import * as n1 from "./thread-message-order";
export const withoutQueuePositions = (message: ConversationMessage): ConversationMessage =>
  requireNative(
    conversationNative.operations.withoutQueuePositionsNative.document<ConversationMessage>("object", message),
  );
export class ConversationWriter {
  readonly #core: DatabaseCore;
  readonly #roster: AgentRoster;
  readonly #streamedEvents = new StreamedEventSequences();
  constructor(options: ConversationWriterOptions) {
    this.#core = options.core;
    this.#roster = options.roster;
  }
  persistConversation(
    written: ConversationSnapshot,
    eventType: string,
    payload: unknown = {},
    commandId = `conversation:${eventType}:${randomUUID()}`,
  ): ConversationSnapshot {
    if (!written.threadId) return structuredClone(written);
    const threadId = written.threadId;
    const snapshot = {
      ...written,
      messages: n0.withoutDeletedMessages(this.#core.connection, threadId, written.messages),
    };
    const recovery = conversationRecoveryState(this.#core.connection, threadId, snapshot.activeTurnId);
    const result = this.#core.dispatch(
      commandId,
      [{ aggregateType: "thread", aggregateId: threadId, eventType, payload: { detail: payload, snapshot, recovery } }],
      (db, sequences) => {
        const sequence = sequences[0] ?? snapshot.revision;
        const agent = this.#roster.getAgent(snapshot.agentId);
        if (!agent) throw new Error(`Unknown agent for conversation: ${snapshot.agentId}`);
        this.#roster.ensureThreadProjection(db, agent, sequence);
        const storedIds = readQuery(db, "conversationWriter.persistConversation")
          .rows(threadId)
          .map((row) => requiredStringColumn(row, "message_id"));
        writeProjection(this.#core, {
          mode: "snapshot",
          threadId,
          sequence,
          agent,
          storedIds,
          activeTurnId: snapshot.activeTurnId,
          messages: snapshot.messages,
          eventType,
          detail: payload,
        });
        n1.refreshThreadOrder(db, threadId);
        pruneConversationSnapshots(db, threadId, sequence);
        return { revision: sequence };
      },
    );
    return { ...structuredClone(snapshot), revision: result.revision };
  }
  persistStreamingMessage(
    input: NativeRecord<"ConversationWriterPersistStreamingMessageInput", [ConversationSnapshot]>,
  ): number {
    const { snapshot, messageId } = input;
    const threadId = snapshot.threadId;
    if (threadId && n0.isDeletedThreadMessage(this.#core.connection, threadId, messageId))
      return this.#threadRevision(threadId);
    if (!threadId) return snapshot.revision;
    const message = snapshot.messages.find((candidate) => candidate.id === messageId);
    if (!message) return this.#threadRevision(threadId);
    n1.keepNewMessagesAfterStored(this.#core.connection, threadId, [message]);
    return this.#core.dispatch(
      input.commandId ?? `conversation:${input.eventType}:${randomUUID()}`,
      [
        {
          aggregateType: "thread",
          aggregateId: threadId,
          eventType: input.eventType,
          payload: { detail: input.detail ?? {}, streamedMessage: message, activeTurnId: snapshot.activeTurnId },
        },
      ],
      (db, sequences) => {
        const sequence = sequences[0] ?? snapshot.revision;
        const agent = this.#roster.getAgent(snapshot.agentId);
        if (!agent) throw new Error(`Unknown agent for conversation: ${snapshot.agentId}`);
        this.#roster.ensureThreadProjection(db, agent, sequence);
        const streamedEvent = { threadId, messageId, eventType: input.eventType };
        perfTimed("db.supersedeStreamed", () =>
          supersedeStreamedMessageEvents(this.#core, streamedEvent, sequence, this.#streamedEvents.get(streamedEvent)),
        );
        this.#streamedEvents.set(streamedEvent, sequence);
        const orderBefore = n1.readOrderInputs(db, threadId, [message.id]);
        const stored = coreRead(this.#core, "conversationWriter.storedMessageKey").row(threadId, message.id);
        const ordinal = stored ? requiredNumberColumn(stored, "ordinal") : nextOrdinal(this.#core, threadId);
        writeProjection(this.#core, {
          mode: "stream",
          threadId,
          sequence,
          agent,
          ordinal,
          stored,
          messages: [message],
          activeTurnId: snapshot.activeTurnId,
          refreshOrder: () => n1.refreshChangedOrder(db, threadId, orderBefore, [message.id]),
        });
        return { revision: sequence };
      },
    ).revision;
  }
  appendConversationMessage(
    input: NativeRecord<"ConversationWriterAppendConversationMessageInput", [ConversationMessage]>,
  ): number {
    if (n0.isDeletedThreadMessage(this.#core.connection, input.threadId, input.message.id))
      return this.#threadRevision(input.threadId);
    n1.keepNewMessagesAfterStored(this.#core.connection, input.threadId, [input.message]);
    const result = this.#core.dispatch(
      input.commandId ?? `conversation:${input.eventType}:${randomUUID()}`,
      [
        {
          aggregateType: "thread",
          aggregateId: input.threadId,
          eventType: input.eventType,
          occurredAt: input.message.createdAt,
          payload: { detail: input.detail ?? {}, appendedMessage: input.message, activeTurnId: input.activeTurnId },
        },
      ],
      (db, sequences) => {
        const sequence = sequences[0] ?? 0;
        const agent = this.#roster.getAgent(input.agentId);
        if (!agent || agent.threadId !== input.threadId)
          throw new Error(`Unknown agent thread for conversation append: ${input.agentId}`);
        this.#roster.ensureThreadProjection(db, agent, sequence);
        const ordinalRow = readQuery(db, "conversationWriter.appendConversationMessage").row(input.threadId);
        const ordinal = ordinalRow ? requiredNumberColumn(ordinalRow, "ordinal") : 0;
        writeProjection(this.#core, {
          mode: "append",
          threadId: input.threadId,
          sequence,
          agent,
          ordinal,
          activeTurnId: input.activeTurnId,
          eventType: input.eventType,
          detail: input.detail ?? {},
          messages: [input.message],
          refreshOrder: () => n1.refreshChangedOrder(db, input.threadId, new Map(), [input.message.id]),
        });
        return { revision: sequence };
      },
    );
    return result.revision;
  }
  changedConversationMessages(
    threadId: string,
    written: readonly ConversationMessage[],
    known: ReadonlyMap<string, ConversationMessage> = new Map(),
  ): ConversationMessage[] {
    const messages = n0.withoutDeletedMessages(this.#core.connection, threadId, written);
    if (messages.length === 0) return [];
    const unknown = messages.filter((message) => !known.has(message.id));
    const fetched = new Map<string, ConversationMessage | null>();
    if (unknown.length > 0)
      for (const row of readQuery(
        this.#core.connection,
        "conversationWriter.changedConversationMessages",
        unknown.map(() => "?").join(", "),
      ).rows(threadId, ...unknown.map((message) => message.id)))
        fetched.set(
          requiredStringColumn(row, "message_id"),
          currentConversationMessage(JSON.parse(requiredStringColumn(row, "message_json"))),
        );
    return changedMessagesOnly(messages, known, fetched);
  }
  persistConversationChanges(
    input: NativeRecord<"ConversationWriterPersistConversationChangesInput", [ConversationMessage]>,
  ): number {
    const deletedMessageIds = input.deletedMessageIds ?? [];
    const { changedMessages, removedMessageIds, writtenMessageIds } = prepareChanges(
      input.changedMessages,
      n0.deletedThreadMessageIds(this.#core.connection, input.threadId),
      deletedMessageIds,
      input.removedMessageIds ?? [],
    );
    n1.keepNewMessagesAfterStored(this.#core.connection, input.threadId, changedMessages);
    const result = this.#core.dispatch(
      input.commandId ?? `conversation:${input.eventType}:${randomUUID()}`,
      [
        {
          aggregateType: "thread",
          aggregateId: input.threadId,
          eventType: input.eventType,
          payload: { detail: input.detail ?? {}, changedMessages, removedMessageIds, activeTurnId: input.activeTurnId },
        },
      ],
      (db, sequences) => {
        const sequence = sequences[0] ?? 0;
        const agent = this.#roster.getAgent(input.agentId);
        const threadOwner = coreRead(this.#core, "conversationWriter.persistConversationChanges").row(input.threadId);
        if (
          !agent ||
          (threadOwner ? requiredStringColumn(threadOwner, "agent_id") !== agent.id : agent.threadId !== input.threadId)
        )
          throw new Error(`Unknown agent for conversation changes: ${input.agentId}`);
        if (!threadOwner) this.#roster.ensureThreadProjection(db, agent, sequence);
        const orderBefore = n1.readOrderInputs(db, input.threadId, writtenMessageIds);
        const findOrdinal = this.#core.statement(
          readSql("conversationWriter.persistConversationChangesProjectionThreadMessages"),
        );
        const nextOrdinal = this.#core.statement(
          readSql("conversationWriter.persistConversationChangesProjectionThreadMessages2"),
        );
        let appendOrdinal: number | undefined;
        for (const imported of changedMessages) {
          const existingRow = databaseRow(findOrdinal.get(input.threadId, imported.id));
          const existing = existingRow
            ? currentConversationMessage(JSON.parse(requiredStringColumn(existingRow, "message_json")))
            : null;
          const message = existing ? mergeLiveMessage(existing, imported) : imported;
          let ordinal: number;
          if (existingRow) ordinal = requiredNumberColumn(existingRow, "ordinal");
          else {
            appendOrdinal ??= requiredNumberColumn(
              databaseRow(nextOrdinal.get(input.threadId)) ?? { ordinal: 0 },
              "ordinal",
            );
            ordinal = appendOrdinal;
            appendOrdinal += 1;
          }
          writeProjection(this.#core, {
            mode: "change",
            threadId: input.threadId,
            sequence,
            agent,
            ordinal,
            messages: [message],
          });
        }
        const deletedAt = new Date().toISOString();
        for (const messageId of deletedMessageIds)
          n0.recordDeletedThreadMessage(db, input.threadId, messageId, deletedAt);
        writeProjection(this.#core, {
          mode: "finishChanges",
          threadId: input.threadId,
          sequence,
          removed: removedMessageIds,
          eventType: input.eventType,
          detail: input.detail ?? {},
          activeTurnId: input.activeTurnId,
          refreshOrder: () => n1.refreshChangedOrder(db, input.threadId, orderBefore, writtenMessageIds),
        });
        if (input.eventType === CONVERSATION_UPDATED && input.commandId === undefined)
          supersedePreviousConversationUpdate(db, input.threadId, sequence, changedMessages, input.activeTurnId);
        return { revision: sequence };
      },
    );
    return result.revision;
  }
  deleteThreadHistory(input: { agentId: string; threadId: string }): number {
    const eventType = "conversation.history-deleted";
    return this.#core.dispatch(
      `conversation:${eventType}:${randomUUID()}`,
      [
        {
          aggregateType: "thread",
          aggregateId: input.threadId,
          eventType,
          payload: { detail: {}, changedMessages: [], removedMessageIds: [], activeTurnId: null },
        },
      ],
      (db, sequences) => {
        const sequence = sequences[0] ?? 0;
        const threadOwner = readQuery(db, "conversationWriter.persistConversationChanges").row(input.threadId);
        if (!threadOwner || requiredStringColumn(threadOwner, "agent_id") !== input.agentId)
          throw new Error(`Unknown agent for conversation changes: ${input.agentId}`);
        n0.recordDeletedThreadHistory(db, input.threadId, new Date().toISOString());
        deleteThreadAttachments(db, input.threadId);
        const summaryCommands = readQuery(db, "conversationWriter.deleteThreadHistory", SUMMARY_EVENTS)
          .rows(input.threadId)
          .map((row) => requiredStringColumn(row, "command_id"));
        writeProjection(this.#core, { mode: "deleteHistory", threadId: input.threadId, sequence });
        deleteReceiptsOf(db, summaryCommands);
        return sequence;
      },
    );
  }
  upsertProviderHistoryMessage(
    input: NativeRecord<"ConversationWriterUpsertProviderHistoryMessageInput", [ConversationMessage]>,
  ): number {
    const eventType = input.eventType ?? "provider-history.message-imported";
    if (n0.isDeletedThreadMessage(this.#core.connection, input.threadId, input.message.id))
      return this.#threadRevision(input.threadId);
    const existingBeforeWrite = readQuery(this.#core.connection, "conversationWriter.upsertProviderHistoryMessage").row(
      input.threadId,
      input.message.id,
    );
    if (existingBeforeWrite && input.activeTurnId === undefined) {
      const existingMessage = currentConversationMessage(
        JSON.parse(requiredStringColumn(existingBeforeWrite, "message_json")),
      );
      if (
        existingMessage &&
        JSON.stringify(mergeImportedMessage(existingMessage, input.message)) === JSON.stringify(existingMessage)
      )
        return this.#threadRevision(input.threadId);
    }
    const result = this.#core.dispatch(
      input.commandId ?? `conversation:${eventType}:${randomUUID()}`,
      [
        {
          aggregateType: "thread",
          aggregateId: input.threadId,
          eventType,
          occurredAt: input.message.createdAt,
          payload: {
            detail: input.detail ?? {},
            importedMessage: input.message,
            ...(input.activeTurnId === undefined ? {} : { activeTurnId: input.activeTurnId }),
          },
        },
      ],
      (db, sequences) => {
        const sequence = sequences[0] ?? 0;
        const agent = this.#roster.getAgent(input.agentId);
        if (!agent) throw new Error(`Unknown agent thread for provider history: ${input.agentId}`);
        const threadRow = readQuery(db, "conversationWriter.persistConversationChanges").row(input.threadId);
        if (threadRow && requiredStringColumn(threadRow, "agent_id") !== agent.id)
          throw new Error(`Provider history thread belongs to another agent: ${input.threadId}`);
        if (!threadRow) {
          if (agent.threadId !== input.threadId) throw new Error(`Unknown provider history thread: ${input.threadId}`);
          this.#roster.ensureThreadProjection(db, agent, sequence);
        }
        const existingRow = readQuery(
          db,
          "conversationWriter.upsertProviderHistoryMessageProjectionThreadMessages",
        ).row(input.threadId, input.message.id);
        const existing = existingRow
          ? currentConversationMessage(JSON.parse(requiredStringColumn(existingRow, "message_json")))
          : null;
        const message = existing ? mergeImportedMessage(existing, input.message) : input.message;
        const orderBefore = n1.readOrderInputs(db, input.threadId, [message.id]);
        const ordinal = existingRow
          ? requiredNumberColumn(existingRow, "ordinal")
          : requiredNumberColumn(
              readQuery(db, "conversationWriter.upsertProviderHistoryMessageProjectionThreadMessages2").row(
                input.threadId,
              ) ?? { ordinal: 0 },
              "ordinal",
            );
        writeProjection(this.#core, {
          mode: "import",
          importedAt: input.message.createdAt,
          threadId: input.threadId,
          sequence,
          agent,
          ordinal,
          messages: [message],
          activeTurnId: input.activeTurnId,
          eventType,
          detail: input.detail ?? {},
          refreshOrder: () => n1.refreshChangedOrder(db, input.threadId, orderBefore, [message.id]),
        });
        return { revision: sequence };
      },
    );
    return result.revision;
  }
  #threadRevision(threadId: string): number {
    const revision = readQuery(this.#core.connection, "conversationWriter.threadRevision").row(threadId);
    return revision ? requiredNumberColumn(revision, "last_event_sequence") : 0;
  }
}
export const isTurnEndEvent = (eventType: string): boolean =>
  requireNative(conversationNative.operations.isTurnEndEventNative(eventType));
export const activityTurnId = (eventType: string, detail: unknown, activeTurnId: string | null): string | null =>
  requireNative(
    conversationNative.operations.activityTurnIdNative({
      eventType,
      detailTurnId: isDynamicRecord(detail) && isString(detail.turnId) ? detail.turnId : null,
      activeTurnId,
    }),
  );
function nextOrdinal(core: DatabaseCore, threadId: string): number {
  const row = coreRead(core, "conversationWriter.persistConversationChangesProjectionThreadMessages2").row(threadId);
  return requireNative(
    conversationNative.operations.nextOrdinalNative(row !== null, row ? requiredNumberColumn(row, "ordinal") : null),
  );
}
const mergeImportedMessage = (existing: ConversationMessage, imported: ConversationMessage): ConversationMessage =>
  requireNative(
    conversationNative.operations.mergeImportedMessageNative.document<ConversationMessage>(
      "object",
      existing,
      imported,
    ),
  );
const mergeLiveMessage = (existing: ConversationMessage, updated: ConversationMessage): ConversationMessage =>
  requireNative(
    conversationNative.operations.mergeLiveMessageNative.document<ConversationMessage>("object", existing, updated),
  );
export function conversationRecoveryState(
  db: DatabaseSync,
  threadId: string,
  activeTurnId: string | null,
): { turnProviderSessionIds: Record<string, string | null> } {
  const rows = readQuery(db, "conversationWriter.conversationRecoveryState")
    .rows(threadId)
    .map((row) => readColumns(row, "columns.rows"));
  let activeSessionId: string | null = null;
  if (activeTurnId && !rows.some((row) => row.turn_id === activeTurnId)) {
    const activeSession = readQuery(db, "conversationWriter.conversationRecoveryStateProjectionProviderSessions").row(
      threadId,
    );
    activeSessionId = activeSession ? requiredStringColumn(activeSession, "id") : null;
  }
  return requireNative(
    conversationNative.operations.conversationRecoveryStateNative.document<{
      turnProviderSessionIds: Record<string, string | null>;
    }>("json", { rows, activeTurnId, activeSessionId }),
  );
}
type ConversationWriterStatePayload = {
  instance?: number;
  key?: string;
  sequence?: number;
};

const releaseConversationWriterStates = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "conversationWriterState.drop", instance });
  } catch {
    return;
  }
});

function callConversationWriterState<T>(op: string, payload: ConversationWriterStatePayload): T {
  const encoded = JSON.parse(JSON.stringify({ op, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(encoded)));
}

function createConversationWriterState(owner: StreamedEventSequences): number {
  const created = bridgeValue({ op: "conversationWriterState.create" });
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseConversationWriterStates.register(owner, created.instance);
  return created.instance;
}

class StreamedEventSequences {
  readonly #state = createConversationWriterState(this);
  get(event: StreamedEvent): number | undefined {
    const value = callConversationWriterState<number | null>("conversationWriterState.get", {
      instance: this.#state,
      key: streamedEventKey(event),
    });
    return value ?? undefined;
  }
  set(event: StreamedEvent, sequence: number): void {
    callConversationWriterState<null>("conversationWriterState.set", {
      instance: this.#state,
      key: streamedEventKey(event),
      sequence,
    });
  }
}
const streamedEventKey = (event: StreamedEvent): string =>
  requireNative(
    conversationNative.operations.streamedEventKeyNative.from(event.threadId, event.eventType, event.messageId),
  );
function supersedeStreamedMessageEvents(
  core: DatabaseCore,
  event: StreamedEvent,
  retainedSequence: number,
  rememberedSequence: number | undefined,
): void {
  const { threadId, messageId, eventType } = event;
  const previous =
    coreRead(core, "conversationWriter.supersedeStreamedMessageEvents").row(
      threadId,
      messageId,
      threadId,
      eventType,
      retainedSequence,
      messageId,
    ) ??
    (rememberedSequence === undefined
      ? undefined
      : coreRead(core, "conversationWriter.supersedeStreamedMessageEventsOrchestrationEvents").row(
          rememberedSequence,
          threadId,
          eventType,
          retainedSequence,
          messageId,
        ));
  const native = conversationNative.supersedeStreamedNative({
    previousSequence: previous ? requiredNumberColumn(previous, "sequence") : null,
    previousCommandId: previous ? requiredStringColumn(previous, "command_id") : null,
  });
  if (native)
    try {
      const plan: { action?: string; sequence?: number; commandId?: string } = JSON.parse(native);
      if (plan.action === "delete" && plan.sequence !== undefined && plan.commandId) {
        core.statement(mutationSql("conversationWriter.deleteOrchestrationEvents")).run(plan.sequence);
        deleteReceiptsOf(core.connection, [plan.commandId]);
      }
      return;
    } catch {
      return;
    }
}
export const CONVERSATION_UPDATED = "conversation.snapshot-updated";
export const GENERATED_UPDATE_COMMAND =
  /^conversation:conversation\.snapshot-updated:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const updateActivityId = (sequence: number): string =>
  requireNative(conversationNative.operations.updateActivityIdNative(String(sequence)));
function supersedePreviousConversationUpdate(
  db: DatabaseSync,
  threadId: string,
  sequence: number,
  changedMessages: readonly ConversationMessage[],
  activeTurnId: string | null,
): void {
  const previous = readQuery(db, "conversationWriter.supersedePreviousConversationUpdate").row(threadId, sequence);
  if (!previous) return;
  const commandId = requiredStringColumn(previous, "command_id");
  const previousSequence = requiredNumberColumn(previous, "sequence");
  const payloadRow = readQuery(db, "conversationWriter.supersedePreviousConversationUpdateOrchestrationEvents").row(
    previousSequence,
  );
  const payload = payloadRow ? JSON.parse(requiredStringColumn(payloadRow, "payload_json")) : null;
  const native = conversationNative.operations.supersedeUpdateNative({
    eventType: requiredStringColumn(previous, "event_type"),
    commandId,
    sequence: previousSequence,
    payload,
    changedMessages,
    activeTurnId,
    updatedConstant: CONVERSATION_UPDATED,
  });
  if (native)
    try {
      const plan: { action?: string; sequence?: number; commandId?: string } = JSON.parse(native);
      if (plan.action === "delete" && plan.sequence !== undefined && plan.commandId) {
        prepareMutation(db, "conversationWriter.deleteThreadActivitiesForSupersedePreviousConversationUpdate").run(
          updateActivityId(plan.sequence),
        );
        prepareMutation(db, "conversationWriter.deleteOrchestrationEvents").run(plan.sequence);
        deleteReceiptsOf(db, [plan.commandId]);
      }
      return;
    } catch {
      return;
    }
}
function pruneConversationSnapshots(db: DatabaseSync, threadId: string, retainedSequence: number): void {
  const { value: statements } = nativeLibrary("database/conversation-prune").request<{
    value: { deleteActivitiesSql: string; deleteEventsSql: string };
  }>("conversationPruneAll");
  db.prepare(statements.deleteActivitiesSql).run(threadId, threadId, retainedSequence);
  const supersededCommandIds = databaseRows(db.prepare(statements.deleteEventsSql).all(threadId, retainedSequence)).map(
    (row) => requiredStringColumn(row, "command_id"),
  );
  deleteReceiptsOf(db, supersededCommandIds);
}
