import type { ConversationReadState, ConversationSnapshot } from "@openbot/contracts/ipc";
import type { ConversationMarkerExclusions } from "./database/conversation-queries";
import { databaseMethods, type StoreOwner } from "./rust-stores";

export type { ConversationMarkerExclusions } from "./database/conversation-queries";

export interface ConversationReadStore {
  listStates(
    memberId: string,
    agents: readonly (readonly [agentId: string, threadId: string | null])[],
    options?: ConversationMarkerExclusions,
  ): Record<string, ConversationReadState>;
  readStateForThread(
    memberId: string,
    threadId: string | null,
    options?: ConversationMarkerExclusions,
  ): ConversationReadState;
  adoptMemberState(sourceMemberId: string, targetMemberId: string): void;
  readState(memberId: string, snapshot: ConversationSnapshot): ConversationReadState;
  markRead(
    memberId: string,
    snapshot: ConversationSnapshot,
    throughMessageId: string | null,
    options?: ConversationMarkerExclusions,
  ): ConversationReadState;
  markReadForThread(
    memberId: string,
    threadId: string | null,
    throughMessageId: string | null,
    options?: ConversationMarkerExclusions,
  ): ConversationReadState;
  markUnread(memberId: string, snapshot: ConversationSnapshot): ConversationReadState;
  markUnreadForThread(
    memberId: string,
    threadId: string | null,
    fromMessageId?: string | null,
    options?: ConversationMarkerExclusions,
  ): ConversationReadState;
}

export const conversationReadStore = (owner: StoreOwner): ConversationReadStore =>
  databaseMethods("reading.reads", owner);
