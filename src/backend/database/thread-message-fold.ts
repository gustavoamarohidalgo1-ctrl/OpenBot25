// biome-ignore-all format assist/source/organizeImports: compact token layout
import { type ConversationSnapshot, isConversationMessage } from "@openbot/contracts/ipc";import type{DynamicRecord}from"@openbot/contracts/runtime-values";import { nativeAdapter, requireTruthyNative } from "../native-request"; import { objectValue } from "./database-rows"; import { currentConversationMessage } from "./legacy-conversation-message";import type{ThreadEventBranch,ThreadEventMessages}from"./thread-message-fold-types";export type{ThreadEventBranch,ThreadEventMessages}from"./thread-message-fold-types";const callNative = nativeAdapter("database/thread-message-fold");

const currentMessages = (value: unknown) => (Array.isArray(value) ? value.map(currentConversationMessage) : []);

export const conversationSnapshotValue = (value: DynamicRecord | null): ConversationSnapshot | null =>
  value &&
  callNative.read<{ snapshot: ConversationSnapshot | null }>({
    op: "snapshotValueRecord",
    value,
    messages: currentMessages(value.messages),
  }).snapshot;

export const threadEventMessages = (record: DynamicRecord | null): ThreadEventMessages => {
  const event = callNative.read<ThreadEventMessages>({
    op: "assembleEventFromRecord",
    record,
    snapshot: conversationSnapshotValue(objectValue(record?.snapshot)),
    appendedMessage: currentConversationMessage(record?.appendedMessage),
    streamedMessage: currentConversationMessage(record?.streamedMessage),
    importedMessage: currentConversationMessage(record?.importedMessage),
    changedEntries: currentMessages(record?.changedMessages),
  });
  return { ...event, activeTurnId: event.activeTurnId };
};
export class ThreadMessageFold{readonly#agentId:string;readonly#threadId:string;#latest:ConversationSnapshot|null=null;#latestSequence=0;constructor(agentId:string,threadId:string){this.#agentId=agentId;this.#threadId=threadId;}get latest():ConversationSnapshot|null{return this.#latest;}get latestSequence():number{return this.#latestSequence;}branchOf(event:ThreadEventMessages):ThreadEventBranch{return requireTruthyNative(callNative.decode("threadMessageFoldBranchNative", { op: "branchEvent", hasLatest: this.#latest !== null, event }));}apply(sequence:number,event:ThreadEventMessages):ThreadEventBranch{const branch=this.branchOf(event);const latest=this.#latest??(branch==="message"||branch==="changes"?this.#ensureLatest():null);const { value } = callNative.read<{ value: { latest: ConversationSnapshot | null; applied: boolean } }>({ op: "applyMergedFoldEvent", branch, latest, event }); if (value.latest) {
        requireTruthyNative(value.latest.messages.every(isConversationMessage)); this.#latest = value.latest;
        if (value.applied)this.#latestSequence=sequence;}return branch;}#ensureLatest():ConversationSnapshot{this.#latest??={agentId:this.#agentId,threadId:this.#threadId,activeTurnId:null,revision:0,messages:[]};return this.#latest;}}