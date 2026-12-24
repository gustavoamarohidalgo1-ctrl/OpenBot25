import type { ConversationMessage, MessagePinner } from "@openbot/contracts/ipc";
import { databaseMethods, type StoreOwner } from "../rust-stores";
import type { PinnedThreadMessage } from "./pinned-thread-messages-types";

export interface ThreadPins {
  pinnedThreadMessages(threadIds: readonly string[], limit: number): PinnedThreadMessage[];
  pinnedThreadMessageCount(threadId: string): number;
  threadMessagePinner(threadId: string, messageId: string): MessagePinner | null;
  pinThreadMessage(threadId: string, messageId: string, pinnedAt: string, pinnedBy: MessagePinner): void;
  unpinThreadMessage(threadId: string, messageId: string): void;
  threadMessagesContaining(threadId: string, text: string, limit: number): ConversationMessage[];
}

export const threadPins = (owner: StoreOwner): ThreadPins => databaseMethods("reading.pins", owner);
