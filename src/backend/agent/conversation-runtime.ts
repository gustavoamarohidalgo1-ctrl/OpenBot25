// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {ConversationTransaction , ConversationTransactionResult , EvictedSnapshot , TransactionScope , } from "./conversation-runtime-types";export type { ConversationTransaction } from "./conversation-runtime-types";import {sortConversationMessages } from "@openbot/contracts/conversation-order";import * as n0 from "@openbot/contracts/ipc";import type {DynamicRecord } from "@openbot/contracts/runtime-values";import {sourceText } from "@openbot/i18n/source";import {createOpenBotLogger } from "@openbot/logging";import type {AgentClient } from "../agent-client";import type {AgentStore } from "../agent-store";import {isTurnEndEvent } from "../database/conversation-writer-keys-native";import {withTransaction } from "../database/sqlite-transaction";import {MAILBOX_CONVERSATION_MESSAGE_LIMIT } from "../mailbox-store";import type { NativeRecord } from "../native-protocol-types";import { nativeInlineAdapter, requireNative } from "../native-request";import type {OpenBotDatabase } from "../openbot-database";import {perfCount , perfTimed } from "../perf-probe-hooks";import {bridgeValue } from "../rust-backend";
const historyReplay = nativeInlineAdapter("history-replay-items", "openbot_native_history_replay_items_v1");
export const CONVERSATION_CACHE_BYTES_LIMIT = 8 * 1024 * 1024;export const CONVERSATION_CACHE_TOTAL_BYTES_LIMIT = 64 * 1024 * 1024;const logger = createOpenBotLogger ("conversation-runtime") ;const openTransactions = new WeakMap <OpenBotDatabase , TransactionScope >() ;function conversationFlow <T >(op : string , fields : DynamicRecord = {} ) : T {const value : T |undefined = JSON .parse (JSON .stringify (bridgeValue ({op : `conversationFlow.${op }`, ...fields } ) ) ) ;return requireNative <T >(value ) ;}export function withDatabaseTransaction <T >(database : OpenBotDatabase , work : () => T , onRollback ?: () => void , onCommit ?: () => void , ) : T {const connection = database .connection ;const nested = connection .isTransaction ;const owner = nested ?openTransactions .get (database ) : undefined ;const scope : TransactionScope = owner ?? {rollback : [] , commit : [] } ;const rollbackMark = scope .rollback .length ;const commitMark = scope .commit .length ;let ran = false ;let result : T ;try {result = withTransaction (connection , () => {ran = true ;if (!nested ) openTransactions .set (database , scope ) ;return work () ;} ) ;} catch (error ) {if (!nested ) openTransactions .delete (database ) ;if (!ran ) throw error ;scope .commit .splice (commitMark ) ;for (const restore of scope .rollback .splice (rollbackMark ) .reverse () ) restore () ;onRollback ?.() ;throw error ;} if (owner ) {if (onRollback ) owner .rollback .push (onRollback ) ;if (onCommit ) owner .commit .push (onCommit ) ;return result ;} if (nested ) {onCommit ?.() ;return result ;} openTransactions .delete (database ) ;const failures : unknown [] = [] ;for (const effect of [...scope .commit , onCommit ] ) try {effect ?.() ;} catch (error ) {failures .push (error ) ;} if (failures .length === 1) throw failures [0] ;if (failures .length >1) throw new AggregateError (failures , sourceText ("error.agent.commitEffectsFailed") ) ;return result ;} const CONVERSATION_SNAPSHOT_IDLE_MS = 10 * 60_000;interface CachedSnapshot {snapshot : n0 .ConversationSnapshot ;key : string ;windowedFrom : WeakRef <n0 .ConversationSnapshot >|undefined ;} export class ConversationRuntime {readonly #store: AgentStore ;readonly #emit: (event : n0 .AgentEvent ) => void ;readonly #listAgents: () => n0 .AgentSummary [] ;readonly #snapshots = new Map <string , n0 .ConversationSnapshot >() ;readonly #cachedSnapshots = new Map <string , CachedSnapshot >() ;readonly #evictedSnapshots = new Map <string , EvictedSnapshot >() ;#evictionTimer: NodeJS .Timeout |null = null ;readonly #loadedThreads = new Map <string , AgentClient >() ;readonly #unloadedThreads = new Map <string , AgentClient >() ;readonly #executionSnapshots = new Map <string , n0 .ConversationSnapshot >() ;readonly #cachedExecutionSnapshots = new Map <string , CachedSnapshot >() ;readonly #nativeState: number ;constructor (store : AgentStore , emit : (event : n0 .AgentEvent ) => void , listAgents : () => n0 .AgentSummary [] ) {this.#store = store;
this.#emit = emit;
this.#listAgents = listAgents;
this.#nativeState = conversationFlow<{ instance: number }>("create").instance;} snapshot (agentId : string ) : n0 .ConversationSnapshot |undefined {const live = this .#snapshots .get (agentId ) ;if (live ) {const now = Date .now () ;this.#native("touchSnapshot", {agentId, now, read: true});return live ;} const evicted = this .#evictedSnapshots .get (agentId ) ;if (!evicted ) return undefined ;const retained = evicted .snapshot ?.deref () ;const snapshot = retained ?? pageSnapshot (this .#store .database .readConversationPage (agentId , evicted .threadId , {type : "latest"} , 100 ) ) ;if (retained ) this .#restoreEvictedSnapshot (agentId , snapshot ) ;else this .#keepSnapshot (agentId , snapshot ) ;return this .#snapshots .get (agentId ) ?? snapshot ;} loadedSnapshot (agentId : string ) : n0 .ConversationSnapshot |undefined {return this .#snapshots .get (agentId ) ;} snapshotToUpdate (agentId : string ) : n0 .ConversationSnapshot |undefined {return this .snapshot (agentId ) ;} setSnapshot (agentId : string , snapshot : n0 .ConversationSnapshot ) : void {this .#setSnapshot(agentId , snapshot ) ;} #setSnapshot(agentId : string , snapshot : n0 .ConversationSnapshot ) : void {const current = this.#snapshots.get(agentId);
const decision = this.#native<string>("setSnapshotDecision", { threadId: snapshot.threadId, currentActiveMatches: Boolean(current?.activeTurnId) && current?.activeTurnId === snapshot.activeTurnId });
if (decision === "forgotten") return;
if (decision === "sameActiveTurn" && current) {
  const source = this.#windowSource(snapshot);
  const bounded = this.#native<n0.ConversationSnapshot>("boundSnapshot", { snapshot, outsideWindowIds: source?.outsideIds ?? [], messageLimit: n0.CONVERSATION_SNAPSHOT_MESSAGE_LIMIT, cacheBytesLimit: CONVERSATION_CACHE_BYTES_LIMIT, mailboxLimit: MAILBOX_CONVERSATION_MESSAGE_LIMIT, signature: null });
  copySnapshotContents(current, bounded);
  this.#keepSnapshot(agentId, current, undefined, { snapshot, source });
  this.#evictCachedSnapshots(agentId);
  return;
}
if (snapshot.threadId && snapshot.threadId !== this.#store.get(agentId)?.threadId) this.#setExecutionSnapshot(snapshot.threadId, snapshot);
else { this.#keepSnapshot(agentId, snapshot); this.#evictCachedSnapshots(agentId); }} #keepSnapshot(agentId : string , snapshot : n0 .ConversationSnapshot , signature ?: string , windowed = {snapshot , source : this .#windowSource (snapshot ) , } , ) : void {this.#evictedSnapshots.delete(agentId);
const key = `a:${agentId}`;
const now = Date.now();
const registered = this.#native<n0.ConversationSnapshot>("cacheStore", { key, usedAt: now, snapshot, outsideWindowIds: windowed.source?.outsideIds ?? [], messageLimit: n0.CONVERSATION_SNAPSHOT_MESSAGE_LIMIT, cacheBytesLimit: CONVERSATION_CACHE_BYTES_LIMIT, mailboxLimit: MAILBOX_CONVERSATION_MESSAGE_LIMIT, signature: signature ?? null });
const cached: CachedSnapshot = { snapshot: registered, key, windowedFrom: windowed.source ? new WeakRef(windowed.snapshot) : undefined };
const current = this.#snapshots.get(agentId);
const retained = current === snapshot ? keepOwnMessages(snapshot, cached.snapshot.messages) : cached.snapshot;
this.#snapshots.set(agentId, retained);
this.#cachedSnapshots.set(agentId, retained === cached.snapshot ? cached : { ...cached, snapshot: retained });
this.#evictCachedSnapshots();
this.#native("touchSnapshot", { agentId, now: Date.now() });
this.#evictionTimer ??= setInterval(() => { try { this.evictIdleSnapshots(); } catch { this.dispose(); } }, CONVERSATION_SNAPSHOT_IDLE_MS);
this.#evictionTimer.unref?.();} #setExecutionSnapshot(threadId : string , snapshot : n0 .ConversationSnapshot , signature ?: string , ) : void {const key = `e:${threadId}`;
const now = Date.now();
const registered = this.#native<n0.ConversationSnapshot>("cacheStore", { key, usedAt: now, snapshot, outsideWindowIds: [], messageLimit: n0.CONVERSATION_SNAPSHOT_MESSAGE_LIMIT, cacheBytesLimit: CONVERSATION_CACHE_BYTES_LIMIT, mailboxLimit: MAILBOX_CONVERSATION_MESSAGE_LIMIT, signature: signature ?? null });
const cached: CachedSnapshot = { snapshot: registered, key, windowedFrom: undefined };
const current = this.#executionSnapshots.get(threadId);
const retained = current === snapshot ? keepOwnMessages(snapshot, cached.snapshot.messages) : cached.snapshot;
this.#executionSnapshots.set(threadId, retained);
this.#cachedExecutionSnapshots.set(threadId, retained === cached.snapshot ? cached : { ...cached, snapshot: retained });
this.#evictCachedSnapshots();} #restoreEvictedSnapshot(agentId : string , snapshot : n0 .ConversationSnapshot ) : void {this .#evictedSnapshots .delete (agentId ) ;this .#keepSnapshot(agentId , snapshot ) ;} #dropCachedExecutionSnapshot(threadId : string ) : void {if (!this .#cachedExecutionSnapshots .delete (threadId ) ) return ;this .#native ("cacheDrop", {key : `e:${threadId }` } ) ;} 
  #evictCachedSnapshots(readAgentId?: string): void {const keys = this.#native<string[]>("evictionOrder", {
  totalBytesLimit: CONVERSATION_CACHE_TOTAL_BYTES_LIMIT,
  readAgentId,
  now: Date.now(),
});
for (const key of keys) {
  const id = key.slice(2);
  const agent = key.startsWith("a:");
  const entries = agent ? this.#cachedSnapshots : this.#cachedExecutionSnapshots;
  const cached = entries.get(id);
  if (!cached) continue;
  const { snapshot } = cached;
  const result = this.#native<{ r: number[][]; d: boolean; h: boolean; s: boolean }>("evictEntry", {
    key,
    snapshot,
    totalBytesLimit: CONVERSATION_CACHE_TOTAL_BYTES_LIMIT,
    mailboxLimit: MAILBOX_CONVERSATION_MESSAGE_LIMIT,
  });
  for (const removedIndices of result.r) {
    const removed = new Set(removedIndices);
    let kept = 0;
    for (const [index, message] of snapshot.messages.entries()) {
      if (!removed.has(index)) snapshot.messages[kept++] = message;
    }
    snapshot.messages.length = kept;
  }
  if (result.d) {
    entries.delete(id);
    if (agent) {
      if (snapshot.threadId) {
        this.#evictedSnapshots.set(id, evictedSnapshot(snapshot.threadId, snapshot, result.h));
      }
      this.#snapshots.delete(id);
    } else {
      const current = this.#executionSnapshots.get(id);
      if (current) this.#executionSnapshots.set(id, { ...current, messages: [] });
    }
  }
  if (result.s) return;
}}

  evictIdleSnapshots (now = Date .now () ) : void {if (this.#store.database.connection.isTransaction) return;
const idleEntries = [...this.#snapshots.entries()];
const nativeIdle = this.#native<Array<{ a: string; o: boolean }>>("evictIdle", { now, idleMs: CONVERSATION_SNAPSHOT_IDLE_MS, entries: idleEntries.map(([agentId, snapshot]) => ({ agentId, snapshot, cachedKey: this.#cachedSnapshots.get(agentId)?.key ?? null })) });
for (const { a: agentId, o: hasOutside } of nativeIdle) {
  const snapshot = this.#snapshots.get(agentId);
  if (!snapshot) continue;
  this.#cachedSnapshots.delete(agentId);
  this.#snapshots.delete(agentId);
  if (snapshot.threadId) this.#evictedSnapshots.set(agentId, evictedSnapshot(snapshot.threadId, snapshot, hasOutside));
}
if (this.#snapshots.size === 0) this.dispose();} dispose () : void {if (this .#evictionTimer) clearInterval (this .#evictionTimer) ;this .#evictionTimer = null ;} activeSnapshots () : IterableIterator <[string , n0 .ConversationSnapshot ] >{return [...this .#snapshots .entries () , ...[...this .#executionSnapshots .values () ] .map ((snapshot ) : [string , n0 .ConversationSnapshot ] => [snapshot .agentId , snapshot , ] ) , ] .values () ;} 
  workingSnapshot(agentId: string): n0.ConversationSnapshot | undefined {
    return this.#findSnapshot("working", agentId);
  }

  anyWorkingSnapshot(agentId: string): n0.ConversationSnapshot | undefined {
    return this.#findSnapshot("anyWorking", agentId);
  }

  workingTaskSnapshots(agentId: string): n0.ConversationSnapshot[] {
    return this.#workingThreads("taskList", agentId);
  }

  snapshotWithTurn(agentId: string, turnId: string): n0.ConversationSnapshot | undefined {
    return this.#findSnapshot("withTurn", agentId, turnId);
  }

  workingChannelSnapshots(agentId: string): n0.ConversationSnapshot[] {
    return this.#workingThreads("channelList", agentId);
  }

  registerChannelThread (agentId : string , threadId : string , channelId : string ) : void {if (!this .#registerThread ("channel", threadId , channelId ) ) return ;this .registerExecutionThread (agentId , threadId ) ;} channelForThread (threadId : string |null ) : string |null {return this.#native<string | null>("channelForThread", { threadId });} isSideThread (threadId : string |null ) : boolean {return this .isTaskThread (threadId ) || this .channelForThread (threadId ) !== null ;} registerTaskThread (agentId : string , threadId : string ) : void {if (!this .#registerThread ("task", threadId ) ) return ;this .registerExecutionThread (agentId , threadId ) ;} isTaskThread (threadId : string |null ) : boolean {return threadId !== null && this.#native<boolean>("isTaskThread", { threadId });} registerExecutionThread (agentId : string , threadId : string ) : void {if (!this .#registerThread ("execution", threadId ) ) return ;if (!this .#executionSnapshots .has (threadId ) ) {const page = this .#store .database .readConversationPage (agentId , threadId , {type : "latest"} , 100 ) ;this .#setExecutionSnapshot (threadId , {agentId , threadId : page .threadId , activeTurnId : page .activeTurnId , revision : page .revision , messages : page .messages , } ) ;}} loadedExecutionSnapshot (threadId : string ) : n0 .ConversationSnapshot |undefined {return this .#cachedExecutionSnapshots .has (threadId ) ?this .#executionSnapshots .get (threadId ) : undefined ;} executionSnapshot (threadId : string ) : n0 .ConversationSnapshot |undefined {const execution = this .#executionSnapshots .get (threadId ) ;if (!execution || this .#cachedExecutionSnapshots .has (threadId ) ) return execution ;const page = this .#store .database .readConversationPage (execution .agentId , threadId , {type : "latest"} , 100) ;const reloaded : n0 .ConversationSnapshot = {agentId : execution .agentId , threadId : page .threadId , activeTurnId : page .activeTurnId , revision : page .revision , messages : page .messages , } ;this .#setExecutionSnapshot(threadId , reloaded ) ;return this .loadedExecutionSnapshot (threadId ) ?? reloaded ;} isExecutionThread (threadId : string |null ) : boolean {return threadId !== null && this .#executionSnapshots .has (threadId ) ;} ensureSnapshot (agentId : string , threadId : string |null ) : n0 .ConversationSnapshot {const publicId = threadId ?(this .#native <string |null >("publicThreadFor", {threadId } ) ?? threadId ) :null ;const execution = publicId ?this .#executionSnapshots .get (publicId ) :undefined ;if (execution && publicId ) {if (execution .agentId !== agentId ) throw new Error ("Execution thread belongs to another agent.") ;return this .executionSnapshot (publicId ) ?? execution ;} const cached = this .#snapshots .get (agentId ) ;if (cached && (!publicId || cached .threadId === publicId ) ) return cached ;const publicThreadId = this .#store .get (agentId ) ?.threadId ?? threadId ;const page = this .#store .database .readConversationPage (agentId , publicThreadId , {type : "latest"} , 100 ) ;const snapshot : n0 .ConversationSnapshot = {agentId , threadId : page .threadId ?? publicThreadId , activeTurnId : page .activeTurnId , revision : page .revision , messages : page .messages , } ;if (publicId && this .#executionSnapshots .has (publicId ) ) {this .#setExecutionSnapshot (publicId , snapshot ) ;return this .#executionSnapshots .get (publicId ) ?? snapshot ;} this .#keepSnapshot (agentId , snapshot ) ;return this .#snapshots .get (agentId ) ?? snapshot ;} publicThreadId (agentId : string , fallback : string ) : string {return this.#native<string>("publicThread", { fallback, hasExecution: this.#executionSnapshots.has(fallback), storeThreadId: this.#store.get(agentId)?.threadId ?? null });} hasPublishedConversation (agentId : string ) : boolean {return this.#native<boolean>("signatureHas", { key: this.#store.get(agentId)?.threadId ?? agentId });} emitConversation (snapshot : n0 .ConversationSnapshot , eventType = "conversation.snapshot-updated", detail : unknown = {activeTurnId : snapshot .activeTurnId , messageCount : snapshot .messages .length } , ) : void {this .#emitConversation(snapshot , eventType , detail ) ;} emitReplacedMessage (snapshot : n0 .ConversationSnapshot , messageId : string , eventType : string ) : void {this .#emitConversation(snapshot , eventType , {messageId } , messageId ) ;} #emitConversation(snapshot : n0 .ConversationSnapshot , eventType : string , detail : unknown , replacedMessageId ?: string , ) : void {if (snapshot.threadId && this.#isForgotten(snapshot.threadId)) return;
this.#dropDeletedMessages(snapshot);
if (snapshot.threadId) this.#store.database.keepNewMessagesAfterStored(snapshot.threadId, snapshot.messages);
sortConversationMessages(snapshot.messages);
perfCount("conversation.emit");
const signature = perfTimed("conversation.signature", () => this.#signature(snapshot));
const turnEnd = isTurnEndEvent(eventType);
const flow = this.#native<{ u: boolean; c: boolean; i?: string[]; n?: string[]; r?: string[]; h?: boolean; a?: boolean }>("emitFlow", {
  snapshot,
  signature,
  turnEnd,
  cachedKey: snapshot.threadId ? (this.#cachedSnapshot(snapshot)?.key ?? null) : null,
  replacedMessageId: replacedMessageId ?? null,
});
const unchanged = flow.u;
if (unchanged && !turnEnd) { this.#retainPublishedSnapshot(snapshot, signature); return; }
if (snapshot.threadId) {
  const cached = this.#cachedSnapshot(snapshot);
  let changedMessages: n0.ConversationMessage[] = [];
  let removedMessageIds: string[] = [];
  let cachedHasReplaced = false;
  let cachedActiveSame = false;
  if (cached) {
    const changedIds = new Set(flow.i ?? []);
    const untracked = new Set(flow.n ?? []);
    if (untracked.size > 0) for (const message of this.#store.database.changedConversationMessages(snapshot.threadId, snapshot.messages.filter((message) => untracked.has(message.id)))) changedIds.add(message.id);
    changedMessages = snapshot.messages.filter((message) => changedIds.has(message.id));
    removedMessageIds = flow.r ?? [];
    cachedHasReplaced = flow.h ?? false;
    cachedActiveSame = flow.a ?? false;
  } else {
    changedMessages = this.#store.database.changedConversationMessages(snapshot.threadId, snapshot.messages);
  }
  const plan = this.#native<string>("emitPlan", { hasThread: true, unchanged, turnEnd, hasCached: cached !== undefined, replacedPresent: replacedMessageId !== undefined, changedCount: changedMessages.length, changedOnlyReplaced: changedMessages.length === 1 && changedMessages[0]?.id === replacedMessageId, cachedHasReplaced, removedCount: removedMessageIds.length, cachedActiveSame });
  if (plan === "streaming" && replacedMessageId !== undefined) snapshot.revision = this.#store.database.persistStreamingMessage({ snapshot, messageId: replacedMessageId, eventType, detail });
  else if (plan === "persist") snapshot.revision = this.#store.database.persistConversationChanges({ agentId: snapshot.agentId, threadId: snapshot.threadId, activeTurnId: snapshot.activeTurnId, changedMessages, removedMessageIds, eventType, detail });
  else if (plan === "countUnstored") this.#countUnstoredSend(snapshot, snapshot.threadId);
}
const published = this.#publish(snapshot, signature);
if (published !== undefined) this.#retainPublishedSnapshot(snapshot, published);
else this.#retainPublishedSnapshot(snapshot);} #retainPublishedSnapshot(snapshot : n0 .ConversationSnapshot , signature ?: string ) : void {if (snapshot .threadId !== null && this .#executionSnapshots .has (snapshot .threadId ) ) this .#setExecutionSnapshot (snapshot .threadId , snapshot , signature ) ;else this .#keepSnapshot (snapshot .agentId , snapshot , signature ) ;} #cachedSnapshot(snapshot : n0 .ConversationSnapshot ) : CachedSnapshot |undefined {const cached = this .#cachedSnapshots .get (snapshot .agentId ) ;if (cached ?.snapshot === snapshot ) return cached ;if (snapshot .threadId !== null ) {const execution = this .#cachedExecutionSnapshots .get (snapshot .threadId ) ;if (execution ?.snapshot === snapshot ) return execution ;} return undefined ;}  #countUnstoredSend(snapshot : n0 .ConversationSnapshot , threadId : string ) : void {const result = this.#native<{ w: boolean; s: number }>("unstoredSend", { threadId, now: Date.now() });
if (result.w) logger.warn("A chat was sent again with no stored change many times in one minute.", { agentId: snapshot.agentId, threadId, sends: result.s, messages: snapshot.messages.length });}  publishConversation (snapshot : n0 .ConversationSnapshot , signature ?: string ) : void {this .#publish(snapshot , signature ) ;} #publish(snapshot : n0 .ConversationSnapshot , signature ?: string ) : string |undefined {const forgotten = snapshot.threadId !== null && this.#isForgotten(snapshot.threadId);
const droppedForChoice = snapshot.threadId && forgotten ? false : this.#dropDeletedMessages(snapshot);
const choice = this.#native<{ s: boolean; g?: string }>("publishFlow", { snapshot, signature: signature ?? null, dropped: droppedForChoice });
if (choice.s) return undefined;
this.#emit({ type: "conversation", snapshot: structuredClone(this.publishedWindow(snapshot)) });
return choice.g;} #windowSource(snapshot : n0 .ConversationSnapshot ) {const source = this.#native<string[] | null>("windowSource", { agentId: snapshot.agentId, snapshot });
return source === null ? undefined : { useCached: true, outsideIds: source };} publishedWindow (snapshot : n0 .ConversationSnapshot ) : n0 .ConversationSnapshot {const cached = this.#cachedSnapshots.get(snapshot.agentId);
const windowedKey = cached && cached.windowedFrom?.deref() === snapshot ? cached.key : null;
const result = this.#native<{ c: boolean; k: string[] }>("publishedWindow", { agentId: snapshot.agentId, snapshot, windowedKey });
if (!result.c) return snapshot;
const kept = new Set(result.k);
return { ...snapshot, messages: snapshot.messages.filter((message) => kept.has(message.id)) };} rememberConversationSignature (snapshot : n0 .ConversationSnapshot ) : void {this.#native("rememberSignature", { snapshot });} agentForThread (externalThreadId : string ) : string |undefined {return this.#native<string | null>("agentForThread", { externalThreadId }) ?? undefined;} historyScope (externalThreadId : string , client : AgentClient ) {return this.#native<{ agentId: string; threadId: string } | null>("historyScope", { externalThreadId, clientMatches: this.openClientFor(externalThreadId) === client });} bindThread (externalThreadId : string , agentId : string , publicThreadId ?: string ) : void {this.#native("threadBind", { externalThreadId, agentId, publicThreadId: publicThreadId ?? null });} unbindThread (externalThreadId : string ) : void {this.#native("threadUnbind", { externalThreadId });} loadedClientFor (externalThreadId : string ) : AgentClient |undefined {return this .#loadedThreads .get (externalThreadId ) ;} openClientFor (externalThreadId : string ) : AgentClient |undefined {return this .#loadedThreads .get (externalThreadId ) ?? this .#unloadedThreads .get (externalThreadId ) ;} markThreadLoaded (externalThreadId : string , client : AgentClient ) : void {this .#loadedThreads .set (externalThreadId , client ) ;this .#unloadedThreads .delete (externalThreadId ) ;} unloadThread (externalThreadId : string ) : void {this .#loadedThreads .delete (externalThreadId ) ;this .#unloadedThreads .delete (externalThreadId ) ;} clientThreads (client : AgentClient ) : string [] {return [...this .#loadedThreads, ...this .#unloadedThreads] .filter (([, owner ] ) => owner === client ) .map (([externalThreadId ] ) => externalThreadId ) ;} unloadClientThreads (client : AgentClient ) : void {for (const threads of [this .#loadedThreads, this .#unloadedThreads] ) {for (const [externalThreadId , owner ] of threads ) {if (owner === client ) threads .delete (externalThreadId ) ;} } } unloadAgentThreads (agentId : string ) : void {for (const externalThreadId of this.#native<string[]>("agentThreads", { agentId })) {
  const client = this.#loadedThreads.get(externalThreadId);
  if (!client) continue;
  this.#loadedThreads.delete(externalThreadId);
  this.#unloadedThreads.set(externalThreadId, client);
}} openAgentThreads (agentId : string ) : Array <[externalThreadId : string , client : AgentClient ] >{const open: Array<[string, AgentClient]> = [];
for (const externalThreadId of this.#native<string[]>("agentThreads", { agentId })) {
  const client = this.openClientFor(externalThreadId);
  if (client) open.push([externalThreadId, client]);
}
return open;} registerRoutineSession (agentId : string , externalThreadId : string ) : void {this.#native("routineRegister", { agentId, externalThreadId });} forgetRoutineSession (externalThreadId : string ) : void {this.#native("routineForget", { externalThreadId });} routineSession (agentId : string , publicThreadId : string ) : string |undefined {return this.#native<string | null>("routineSession", { agentId, publicThreadId }) ?? undefined;} hasRoutineSession (agentId : string ) : boolean {return this.#native<boolean>("routineHasAgent", { agentId });} isRoutineSession (externalThreadId : string ) : boolean {return this.#native<boolean>("routineIsSession", { externalThreadId });} forgetExecutionThread (threadId : string ) : void {this .#native ("forgetExecutionThread", {threadId } ) ;this .#executionSnapshots .delete (threadId ) ;this .#dropCachedExecutionSnapshot (threadId ) ;} #dropDeletedMessages(snapshot : n0 .ConversationSnapshot ) : boolean {const threadId = snapshot.threadId;
if (!threadId) return false;
const ids = snapshot.messages.map((message) => message.id);
let filtered = this.#native<{ i: boolean; r: number[] }>("deletedFilter", { threadId, messageIds: ids });
if (!filtered.i) filtered = this.#native<{ i: boolean; r: number[] }>("deletedFilter", { threadId, messageIds: ids, storedIds: [...this.#store.database.deletedConversationMessageIds(threadId)] });
if (filtered.r.length === 0) return false;
const removed = new Set(filtered.r);
const messages = snapshot.messages;
let kept = 0;
for (let index = 0; index < messages.length; index += 1) {
  const message = messages[index];
  if (message && !removed.has(index)) { messages[kept] = message; kept += 1; }
}
messages.length = kept;
return true;} forgetDeletedMessage (agentId : string , threadId : string , messageId : string , revision : number , ) : n0 .ConversationSnapshot |undefined {const remove = (snapshot: n0.ConversationSnapshot): void => {
  const index = snapshot.messages.findIndex((message) => message.id === messageId);
  if (index !== -1) snapshot.messages.splice(index, 1);
  snapshot.revision = Math.max(snapshot.revision, revision);
};
const added = this.#native<boolean>("deletedAdd", { threadId, messageId });
if (!added) this.#native("deletedInit", { threadId, ids: [...this.#store.database.deletedConversationMessageIds(threadId)] });
const execution = this.executionSnapshot(threadId);
if (execution) { remove(execution); this.#setExecutionSnapshot(threadId, execution); return this.loadedExecutionSnapshot(threadId) ?? execution; }
const evicted = this.#evictedSnapshots.get(agentId);
const retained = evicted?.threadId === threadId ? evicted.snapshot?.deref() : undefined;
if (retained) remove(retained);
const live = this.#snapshots.get(agentId);
if (live?.threadId !== threadId) return undefined;
remove(live);
this.#keepSnapshot(agentId, live);
return this.#snapshots.get(agentId);} forgetDeletedHistory (threadId : string ) : void {this.#native("deletedForget", { threadId });} forgetAgent (agentId : string ) : void {const plan = this.#native<string[]>("forgetAgent", { agentId, executionEntries: [...this.#executionSnapshots.entries()].map(([id, snapshot]) => ({ id, snapshotAgentId: snapshot.agentId })), threadId: (this.#snapshots.get(agentId) ?? this.#evictedSnapshots.get(agentId))?.threadId ?? null });
for (const id of plan) { this.#executionSnapshots.delete(id); this.#cachedExecutionSnapshots.delete(id); }
this.#snapshots.delete(agentId);
this.#cachedSnapshots.delete(agentId);
this.#evictedSnapshots.delete(agentId);} withConversationTransaction <T >(agentId : string , work : (transaction : ConversationTransaction ) => ConversationTransactionResult <T >, onRollback ?: () => void , ) : T {const previousAgent = this .requireKnownAgent (agentId ) ;const previousSnapshot = this .snapshot (agentId ) ;const previousSnapshotState = previousSnapshot ?structuredClone (previousSnapshot ) :undefined ;const restorePreviousState = () => {onRollback ?.() ;if (previousAgent .threadId === null ) this .#store .restoreThreadIdentity (agentId , previousAgent .threadId , previousAgent .updatedAt ) ;if (previousSnapshotState ) this .#keepSnapshot (agentId , previousSnapshotState ) ;else {this .#snapshots .delete (agentId ) ;this .#native ("snapshotUsedDelete", {agentId } ) ;}} ;let published : n0 .ConversationSnapshot |undefined ;return withDatabaseTransaction (this .#store .database , () => {const threadId = this .#store .ensureThreadIdNow (agentId ) ;const next = structuredClone (this .ensureSnapshot (agentId , threadId ) ) ;next .threadId = threadId ;const outcome = work ({threadId , snapshot : next } ) ;published = outcome .snapshot ;return outcome .result ;} , restorePreviousState , () => {if (!published ) return ;sortConversationMessages (published .messages ) ;this .#keepSnapshot (agentId , published ) ;this .publishConversation (published , this .#signature (published ) ) ;} , ) ;} withThreadTransaction <T >(agentId : string , threadId : string , work : (transaction : ConversationTransaction ) => ConversationTransactionResult <T >, ) : T {const current = this .ensureSnapshot (agentId , threadId ) ;let published : n0 .ConversationSnapshot |undefined ;return withDatabaseTransaction (this .#store .database , () => {const outcome = work ({threadId , snapshot : structuredClone (current ) } ) ;published = outcome .snapshot ;return outcome .result ;} , undefined , () => {if (!published ) return ;sortConversationMessages (published .messages ) ;this .#setSnapshot (agentId , published ) ;this .publishConversation (published , this .#signature (published ) ) ;} , ) ;} requireKnownAgent (agentId : string ) : n0 .AgentSummary {const agent = this .#listAgents () .find ((candidate ) => candidate .id === agentId ) ;if (!agent ) throw new Error (sourceText ("error.agent.unknown", {id : agentId } ) ) ;return agent ;}#native <T >(op : string , fields : DynamicRecord = {} ) : T {return conversationFlow<T>(op, { ...fields, instance: this.#nativeState });}#signature(snapshot : n0 .ConversationSnapshot ) : string {return this.#native<string>("contentSignature", { snapshot });}#isForgotten(threadId : string ) : boolean {return this.#native<boolean>("isForgotten", { threadId });}#registerThread(kind : "channel"|"task"|"execution", threadId : string , channelId ?: string ) : boolean {return this.#native<boolean>("registerThread", { kind, threadId, channelId: channelId ?? null, ownsThread: this.#store.ownsThread(threadId) });}
  #findSnapshot(mode: "working" | "anyWorking" | "withTurn", agentId: string, turnId?: string) {const snapshots = [...this.activeSnapshots()];
const value = this.#native<number | null>("selectSnapshots", {
  mode,
  agentId,
  turnId,
  entries: snapshots.map(([id, { threadId, activeTurnId }]) => [id, { threadId, activeTurnId }]),
});
return value === null ? undefined : snapshots[value]?.[1];}

  #workingThreads(mode: "taskList" | "channelList", agentId: string) {const entries = [...this.#executionSnapshots.values()].map((snapshot) => [snapshot.agentId, snapshot]);
return this.#native<n0.ConversationSnapshot[]>("selectSnapshots", { mode, agentId, entries });}
} function evictedSnapshot (threadId : string , snapshot : n0 .ConversationSnapshot , hasOutsideWindowIds : boolean , ) : EvictedSnapshot {return { threadId, snapshot: hasOutsideWindowIds ? undefined : new WeakRef(snapshot) };}   const pageSnapshot = (page : NativeRecord <"PageSnapshotPage", [n0 .ConversationMessage ] >) : n0 .ConversationSnapshot => conversationFlow <n0 .ConversationSnapshot >("pageSnapshot", {page } ) ;function keepOwnMessages(snapshot: n0.ConversationSnapshot, bounded: readonly n0.ConversationMessage[]): n0.ConversationSnapshot {
  if (bounded.length === snapshot.messages.length) return snapshot;
  let position = 0;
  snapshot.messages = snapshot.messages.filter((message) => {
    if (bounded[position]?.id !== message.id) return false;
    position += 1;
    return true;
  });
  return snapshot;
}
function copySnapshotContents (target : n0 .ConversationSnapshot , source : n0 .ConversationSnapshot , ) : n0 .ConversationSnapshot {const native = requireNative (historyReplay.select("record", { op: "copySnapshotAll", input: { source } }) ) ;const parsed : n0 .ConversationSnapshot = JSON .parse (JSON .stringify (native ) ) ;target .threadId = parsed .threadId ;target .activeTurnId = parsed .activeTurnId ;target .revision = parsed .revision ;target .messages = parsed .messages ;return target ;}  
