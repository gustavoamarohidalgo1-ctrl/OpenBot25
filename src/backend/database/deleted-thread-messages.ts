import type { DatabaseSync } from "node:sqlite";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { databaseMethods } from "../rust-stores";

interface DeletedThreadMessages {
  deletedThreadMessageIds(threadId: string): string[];
  threadMessageIds(threadId: string): string[];
  isDeletedThreadMessage(threadId: string, messageId: string): boolean;
  recordDeletedThreadMessage(threadId: string, messageId: string, deletedAt: string): void;
  recordDeletedThreadHistory(threadId: string, deletedAt: string): void;
}

type Input<Name extends keyof DeletedThreadMessages> = Parameters<DeletedThreadMessages[Name]>;

const deletions = (connection: DatabaseSync): DeletedThreadMessages =>
  databaseMethods("reading.deletions", { connection });

export const deletedThreadMessageIds = (db: DatabaseSync, threadId: string) =>
  new Set(deletions(db).deletedThreadMessageIds(threadId));

export const threadMessageIds = (db: DatabaseSync, threadId: string) => deletions(db).threadMessageIds(threadId);

export const isDeletedThreadMessage = (db: DatabaseSync, ...message: Input<"isDeletedThreadMessage">) =>
  deletions(db).isDeletedThreadMessage(...message);

export function withoutDeletedMessages<Message extends Pick<ConversationMessage, "id">>(
  db: DatabaseSync,
  threadId: string,
  messages: readonly Message[],
): Message[] {
  if (messages.length === 0) return [];
  const deleted = deletedThreadMessageIds(db, threadId);
  return messages.filter((message) => !deleted.has(message.id));
}

export const recordDeletedThreadMessage = (db: DatabaseSync, ...message: Input<"recordDeletedThreadMessage">): void =>
  deletions(db).recordDeletedThreadMessage(...message);

export const recordDeletedThreadHistory = (db: DatabaseSync, ...history: Input<"recordDeletedThreadHistory">): void =>
  deletions(db).recordDeletedThreadHistory(...history);
