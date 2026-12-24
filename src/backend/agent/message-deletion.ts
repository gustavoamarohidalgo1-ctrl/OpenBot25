// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{DeletionTarget,MessageDeletionOptions}from"./message-deletion-types";import type{DeleteConversationMessageInput}from"@openbot/contracts/ipc";import{Effect,Result}from"effect";import type{AgentStore}from"../agent-store";import type{AgentTasks}from"../agent-tasks/agent-tasks";import type{MailboxStore}from"../mailbox-store";import{type MessageDeleteAccess,MessageDeleteRefused}from"../message-delete";import { createNativeRequest, nativeInlineAdapter, requireTruthyNative } from "../native-request";import{StoredStateFailure,storedSync}from"../stored-state-effects";import type{ConversationRuntime}from"./conversation-runtime";const t="conversation.message-deleted";const native = createNativeRequest("openbot_message_deletion", "utf8_growing");
const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;

export class MessageDeletion {readonly#c:AgentStore;readonly#b:MailboxStore;readonly#a:ConversationRuntime;readonly#d:AgentTasks;constructor(e:MessageDeletionOptions){this.#c=e.store;this.#b=e.mailbox;this.#a=e.conversation;this.#d=e.tasks;}readonly delete=Effect.fn("MessageDeletion.delete")(function*(this:MessageDeletion,g:DeleteConversationMessageInput,h:MessageDeleteAccess):Effect.fn.Return<void,MessageDeleteRefused|StoredStateFailure>{const i=yield*storedSync(()=>this.#e(g));if(!i)return yield*new MessageDeleteRefused({reason:"not-found"});const{agentId:j,threadId:k,taskId:l,snapshot:m,message:n}=i;const guard = native.read<"ok" | "forbidden" | "busy">(
      "text",
      {
        op: "messageDeletionGuard",
        deleteAny: h.deleteAny,
        memberId: h.memberId,
        author: n.author,
        source: n.source,
        senderMemberId: n.senderMember?.id,
        status: n.status,
        turnId: n.turnId,
        activeTurnId: m.activeTurnId,
        deliveryStatus: n.delivery?.status,
        mailboxDeliveryStatus: this.#b.getDelivery(n.id)?.delivery?.status,
      },
      "kind",
    );
    if (guard !== "ok") return yield* new MessageDeleteRefused({ reason: guard });
    const p=yield*this.#b.deleteShownMessage(j,n.id);if(p==="busy")return yield*new MessageDeleteRefused({reason:"busy"});const q=yield*storedSync(()=>{const b=l?this.#d.read(j,l):this.#a.ensureSnapshot(j,k);const e=b.threadId===k?b.activeTurnId:this.#c.database.readConversationPage(j,k,{type:"latest"},1).activeTurnId;return{activeTurnId:e};});const r=yield*Effect.result(this.#c.database.persistConversationChangesAsync({agentId:j,threadId:k,activeTurnId:q.activeTurnId,changedMessages:[],deletedMessageIds:[n.id],eventType:t,detail:{messageId:n.id}}));if(Result.isFailure(r))return yield*new StoredStateFailure({cause:r.failure});const s=r.success;yield*storedSync(()=>{const b=this.#a.forgetDeletedMessage(j,k,n.id,s);if(b)this.#a.publishConversation(b);if(l)this.#d.changed(j);});},Effect.uninterruptible);#e(b:DeleteConversationMessageInput):DeletionTarget|null{const f=this.#c.list().find(a=>a.id===b.agentId);const g=b.taskId??null;const h=f!==undefined&&g!==null&&this.#d.has(f.id,g);const i=(()=>{if(!f)return null;if(g!==null){if(!h)return null;return this.#d.read(f.id,g);}if(!f.threadId)return null;return this.#a.ensureSnapshot(f.id,f.threadId);})();const j=f&&i?.threadId?i.messages.find(a=>a.id===b.messageId)??this.#c.database.readConversationMessages(f.id,i.threadId,[b.messageId])[0]:undefined;const k=requireTruthyNative(agentServiceOps.deletionTargetDecisionNative({agentFound:f!==undefined,taskIdPresent:g!==null,taskOwned:h,agentThreadPresent:f?.threadId!=null,snapshotThreadPresent:i?.threadId!=null,messageFound:j!==undefined}));if(k.code!=="proceed")return null;if(!f||!i?.threadId||!j)return null;return{agentId:f.id,threadId:i.threadId,taskId:g,snapshot:i,message:j};}}
