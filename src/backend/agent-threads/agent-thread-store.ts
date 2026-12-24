import type { AgentTaskOutcome, AttachmentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods, fileMethods } from "../rust-stores";

export type AgentThreadOrigin = "user" | "agent";
export type AgentThreadTitleSource = "auto" | "agent" | "user";

export interface ThreadListPosition {
  updatedAt: string;
  threadId: string;
}

export interface AgentThreadRecord {
  taskId: string;
  agentId: string;
  threadId: string;
  origin: AgentThreadOrigin;
  title: string;
  titleSource: AgentThreadTitleSource;
  outcome: AgentTaskOutcome | null;
  error: string | null;
  createdAt: string;
  updatedAt: string;
  closedAt: string | null;
  branch: { sourceThreadId: string; sourceMessageId: string; throughMessageId: string } | null;
  routineId: string | null;
}

export interface StoredHistoryThread {
  main: boolean;
  title: string;
  titleSource: AgentThreadTitleSource;
  origin: AgentThreadOrigin;
  archived: boolean;
  routineId: string | null;
  messages: string[];
}

interface ExecutionThread {
  id: string;
  threadId: string;
}

export interface AgentThreadStore {
  task(taskId: string): AgentThreadRecord | null;
  threadForRoutine(agentId: string, routineId: string): AgentThreadRecord | null;
  taskForThread(threadId: string): AgentThreadRecord | null;
  list(agentId: string): AgentThreadRecord[];
  archivedPage(agentId: string, before: ThreadListPosition | null, limit: number): AgentThreadRecord[];
  recent(agentId: string, since: string | null, limit: number, before?: ThreadListPosition | null): AgentThreadRecord[];
  executionThreads(): ExecutionThread[];
  openExecutionThreads(): ExecutionThread[];
  openTaskIds(agentId: string): string[];
  taskIdsForAgent(agentId: string): string[];
  threadIdsForAgent(agentId: string): string[];
  threadIdsWithUserMessages(threadIds: readonly string[]): string[];
  titles(agentId: string): string[];
  history(agentId: string, mainThreadId: string | null): StoredHistoryThread[];
  branchFor(agentId: string, requestId: string): AgentThreadRecord | null;
  branchSource(threadId: string, messageId: string): string[] | null;
  branch(input: {
    agentId: string;
    requestId: string;
    threadId: string;
    title: string;
    sourceThreadId: string;
    sourceMessageId: string;
    messages: readonly ConversationMessage[];
  }): AgentThreadRecord;
  create(input: {
    agentId: string;
    origin: AgentThreadOrigin;
    title: string;
    titleSource: "auto" | "agent";
    routineId?: string;
  }): AgentThreadRecord;
  rename(threadId: string, title: string): void;
  retitle(threadId: string, title: string): void;
  setOutcome(taskId: string, outcome: AgentTaskOutcome): void;
  setError(taskId: string, error: string | null): void;
  touch(taskId: string): void;
  close(taskId: string): void;
  reopen(taskId: string): void;
  delete(taskId: string): void;
  deleteForAgent(agentId: string): void;
}

export const agentThreadStore = (database: Pick<OpenBotDatabase, "connection">): AgentThreadStore =>
  databaseMethods("agentThreads", database);

type IdMap = Readonly<Record<string, string>>;
type FileCopies = Readonly<Record<string, AttachmentSummary>>;

export const messageCopies = fileMethods<{
  copiedMessages(messages: readonly ConversationMessage[], files: FileCopies): ConversationMessage[];
  routineCopies(message: ConversationMessage, routineIds: IdMap, runIds: IdMap): ConversationMessage;
  importedMessages(
    messages: readonly ConversationMessage[],
    agentIds: IdMap,
    routineIds: IdMap,
    runIds: IdMap,
  ): ConversationMessage[];
  withFiles(messages: readonly ConversationMessage[], files: FileCopies): ConversationMessage[];
}>("agentThreads");
