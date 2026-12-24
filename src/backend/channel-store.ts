import { randomUUID } from "node:crypto";
import {
  CHANNEL_PREVIEW_LIMIT,
  type Channel,
  type ChannelDraft,
  type ChannelMessage,
  type ChannelPage,
  type ChannelSummary,
  type ChannelTask,
  isChannelMessage,
  isChannelTask,
  SIGNED_OUT_CHANNEL_MEMBER_ID,
} from "@openbot/contracts/ipc";
import { markdownPreviewText } from "@openbot/contracts/markdown-preview-text";
import type { ChannelAssignment, ChannelChange, ChannelContext, ChannelHistorySummary } from "./channel-store-types";
import { withTransaction } from "./database/sqlite-transaction";
import type { OpenBotDatabase } from "./openbot-database";
import { databaseMethods } from "./rust-stores";
import { wholeTextSlice } from "./whole-text-slice";

export type { ChannelAssignment, ChannelContext } from "./channel-store-types";

type AssignmentState = ChannelAssignment["state"];
type OlderExtent = Pick<ChannelPage, "oldestAt"> & { olderCount: number };
type PagePlace = Omit<ChannelPage, "channel" | "tasks" | "messages">;

interface StoredMethods {
  archivedIds(): string[];
  list(memberId: string, otherId: string): { summary: ChannelSummary; textlessPreview: string }[];
  messages(channelId: string, before?: number, limit?: number): unknown[];
  messagesAfter(channelId: string, sequence: number): unknown[];
  messagesMentioning(channelId: string, sequence: number, values: readonly string[]): unknown[];
  message(channelId: string, messageId: string): unknown[];
  messagesById(channelId: string, ids: readonly string[]): unknown[];
  task(channelId: string, taskId: string): unknown[];
  tasks(channelId: string): unknown[];
  tasksInStates(channelId: string, states: readonly ChannelTask["state"][]): unknown[];
  page(
    channelId: string,
    before: number | undefined,
    limit: number,
    withExtent: boolean,
  ): { channel: Channel; tasks: unknown[]; messages: unknown[]; place: PagePlace };
  commit(operationId: string, change: string): Channel;
  captureMessage(channel: string, message: string): Channel;
  deleteMessage(channel: string, message: string): Channel;
  deleteHistory(channel: string): boolean;
  saveSummary(channelId: string, summary: string): void;
  movedFolders(): string[][];
}

type RustChannels = Omit<ChannelStore, keyof StoredMethods | "database"> & StoredMethods;

interface RustInstances {
  open(): number;
  close(instance: number): void;
}

const instances = (database: OpenBotDatabase): RustInstances => databaseMethods("channels", database);

const unusedInstances = new FinalizationRegistry<{ database: OpenBotDatabase; instance: number }>(
  ({ database, instance }) => {
    try {
      instances(database).close(instance);
    } catch {
      return;
    }
  },
);

function messagesFrom(messages: unknown[]): ChannelMessage[] {
  if (!messages.every(isChannelMessage)) throw new Error("Invalid stored channel message.");
  return messages;
}

function tasksFrom(tasks: unknown[]): ChannelTask[] {
  if (!tasks.every(isChannelTask)) throw new Error("Invalid stored channel task.");
  return tasks;
}

export class ChannelStore {
  #opened: RustChannels | null = null;

  constructor(
    readonly database: OpenBotDatabase,
    private readonly memberFoldersChanged: (agentIds: readonly string[]) => void = () => {},
  ) {}

  get #channels(): RustChannels {
    this.#opened ??= this.#open();
    return this.#opened;
  }

  #open(): RustChannels {
    const instance = instances(this.database).open();
    unusedInstances.register(this, { database: this.database, instance });
    return databaseMethods("channels", this.database, instance);
  }

  #write<Result>(write: (channels: RustChannels) => Result): Result {
    const channels = this.#channels;
    return withTransaction(this.database.connection, () => {
      try {
        return write(channels);
      } finally {
        for (const agentIds of channels.movedFolders()) this.memberFoldersChanged(agentIds);
      }
    });
  }

  memberFolders(agentId: string): readonly string[] {
    return this.#channels.memberFolders(agentId);
  }

  messagesAfterRead(channelId: string, memberId: string, limit: number): number {
    return this.#channels.messagesAfterRead(channelId, memberId, limit);
  }

  completedMessageChanges(channelId: string): number {
    return this.#channels.completedMessageChanges(channelId);
  }

  get(id: string): Channel {
    return this.#channels.get(id);
  }

  ids(): string[] {
    return this.#channels.ids();
  }

  archivedIds(): ReadonlySet<string> {
    return new Set(this.#channels.archivedIds());
  }

  list(memberId: string, signedOut = false): ChannelSummary[] {
    const rows = this.#channels.list(memberId, signedOut ? SIGNED_OUT_CHANNEL_MEMBER_ID : memberId);
    return rows.map(({ summary, textlessPreview }) => {
      const { lastMessage } = summary;
      if (lastMessage) {
        lastMessage.text =
          wholeTextSlice(markdownPreviewText(lastMessage.text), CHANNEL_PREVIEW_LIMIT) || textlessPreview;
      }
      return summary;
    });
  }

  create(id: string, draft: ChannelDraft): Channel {
    return { ...draft, id, archived: false, revision: 0, createdAt: new Date().toISOString() };
  }

  exists(id: string): boolean {
    return this.#channels.exists(id);
  }

  messages(channelId: string, before?: number, limit?: number): ChannelMessage[] {
    return messagesFrom(this.#channels.messages(channelId, before, limit));
  }

  messagesAfter(channelId: string, sequence: number): ChannelMessage[] {
    return messagesFrom(this.#channels.messagesAfter(channelId, sequence));
  }

  messagesMentioning(channelId: string, sequence: number, values: readonly string[]): ChannelMessage[] {
    return messagesFrom(this.#channels.messagesMentioning(channelId, sequence, values));
  }

  message(channelId: string, messageId: string): ChannelMessage | null {
    return messagesFrom(this.#channels.message(channelId, messageId))[0] ?? null;
  }

  messagesById(channelId: string, ids: readonly string[]): ChannelMessage[] {
    return messagesFrom(this.#channels.messagesById(channelId, ids));
  }

  task(channelId: string, taskId: string): ChannelTask | null {
    return tasksFrom(this.#channels.task(channelId, taskId))[0] ?? null;
  }

  tasks(channelId: string): ChannelTask[] {
    return tasksFrom(this.#channels.tasks(channelId));
  }

  tasksInStates(channelId: string, states: readonly ChannelTask["state"][]): ChannelTask[] {
    return tasksFrom(this.#channels.tasksInStates(channelId, states));
  }

  assignments(channelId: string): ChannelAssignment[] {
    return this.#channels.assignments(channelId);
  }

  agentAssignments(channelId: string, agentId: string): ChannelAssignment[] {
    return this.#channels.agentAssignments(channelId, agentId);
  }

  assignment(channelId: string, assignmentId: string): ChannelAssignment | null {
    return this.#channels.assignment(channelId, assignmentId);
  }

  assignmentsInStates(channelId: string, states: readonly AssignmentState[]): ChannelAssignment[] {
    return this.#channels.assignmentsInStates(channelId, states);
  }

  hasTaskInState(states: readonly ChannelTask["state"][]): boolean {
    return this.#channels.hasTaskInState(states);
  }

  hasAssignmentInState(states: readonly AssignmentState[]): boolean {
    return this.#channels.hasAssignmentInState(states);
  }

  hasAgentAssignmentInState(agentId: string, states: readonly AssignmentState[]): boolean {
    return this.#channels.hasAgentAssignmentInState(agentId, states);
  }

  agentWork(
    agentId: string,
    states: readonly AssignmentState[],
  ): Array<{ assignment: ChannelAssignment; channel: Channel }> {
    return this.#channels.agentWork(agentId, states);
  }

  assignmentForDelivery(deliveryId: string): ChannelAssignment | null {
    return this.#channels.assignmentForDelivery(deliveryId);
  }

  page(channelId: string, before?: number, limit = 100): ChannelPage {
    return this.#page(channelId, before, limit, true);
  }

  pageWithoutExtent(channelId: string, before?: number, limit = 100): ChannelPage {
    return this.#page(channelId, before, limit, false);
  }

  #page(channelId: string, before: number | undefined, limit: number, withExtent: boolean): ChannelPage {
    const { channel, tasks, messages, place } = this.#channels.page(channelId, before, limit, withExtent);
    return { channel, tasks: tasksFrom(tasks), messages: messagesFrom(messages), ...place };
  }

  withSeenDependencies(channelId: string, tasks: ChannelTask[]): ChannelTask[] {
    const isWaiting = tasks.some((task) => task.state === "waiting");
    return isWaiting ? this.#channels.withSeenDependencies(channelId, tasks) : tasks;
  }

  olderExtent(channelId: string, before: number): OlderExtent {
    return this.#channels.olderExtent(channelId, before);
  }

  commit(operationId: string, change: ChannelChange): Channel {
    return this.#write((channels) => channels.commit(operationId, JSON.stringify(change)));
  }

  captureMessage(channel: Channel, message: ChannelMessage): Channel {
    return this.#write((channels) => channels.captureMessage(JSON.stringify(channel), JSON.stringify(message)));
  }

  deleteMessage(channel: Channel, message: ChannelMessage): Channel {
    return this.#write((channels) => channels.deleteMessage(JSON.stringify(channel), JSON.stringify(message)));
  }

  deleteHistory(channel: Channel): boolean {
    return this.#write((channels) => channels.deleteHistory(JSON.stringify(channel)));
  }

  update(
    channel: Channel,
    change: Partial<Omit<ChannelChange, "channel">> = {},
    operationId: string = randomUUID(),
  ): Channel {
    return this.commit(operationId, { channel, messages: [], tasks: [], assignments: [], ...change });
  }

  context(channelId: string, agentId: string): ChannelContext {
    return this.#channels.context(channelId, agentId);
  }

  executionThreads(): Array<{ id: string; threadId: string; channelId: string }> {
    return this.#channels.executionThreads();
  }

  contextThreads(channelId: string): string[] {
    return this.#channels.contextThreads(channelId);
  }

  contexts(channelId: string): Array<{ agentId: string; threadId: string }> {
    return this.#channels.contexts(channelId);
  }

  contextResetSequence(channelId: string): number {
    return this.#channels.contextResetSequence(channelId);
  }

  contextThreadsForAgent(agentId: string): string[] {
    return this.#channels.contextThreadsForAgent(agentId);
  }

  clearAgentContexts(agentId: string): void {
    this.#channels.clearAgentContexts(agentId);
  }

  allContextThreads(): string[] {
    return this.#channels.allContextThreads();
  }

  delete(channelId: string, operationId?: string): void {
    this.#write((channels) => channels.delete(channelId, operationId));
  }

  channelForThread(threadId: string): string | null {
    return this.#channels.channelForThread(threadId);
  }

  acceptContext(channelId: string, agentId: string, sessionId: string, through: number, version: number): void {
    this.#channels.acceptContext(channelId, agentId, sessionId, through, version);
  }

  resetContextsForSession(sessionId: string): void {
    this.#channels.resetContextsForSession(sessionId);
  }

  summary(channelId: string): ChannelHistorySummary {
    return this.#channels.summary(channelId);
  }

  saveSummary(channelId: string, summary: ChannelHistorySummary): void {
    this.#channels.saveSummary(channelId, JSON.stringify(summary));
  }

  adoptReads(from: string, to: string): void {
    this.#channels.adoptReads(from, to);
  }

  markRead(channelId: string, memberId: string, sequence: number, operationId: string): Channel {
    return this.#channels.markRead(channelId, memberId, sequence, operationId);
  }

  rebuild(channelId: string): void {
    this.#write((channels) => channels.rebuild(channelId));
  }
}
