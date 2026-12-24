// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{JournalEntry,Pending,WhatsAppTransportOptions}from"./whatsapp-transport-types";
import type{MessagingConnectionState}from"@openbot/contracts/ipc";
import type{DynamicRecord}from"@openbot/contracts/runtime-values";
import{sourceText}from"@openbot/i18n/source";
import{createOpenBotLogger}from"@openbot/logging";
import{proto,type WAMessage}from"@openbot/whatsapp/baileys";
import{Effect as E}from"effect";
import { nativeDocument, requireNative } from "../../native-request";
import{bridgeValue}from"../../rust-backend";
import{CANCEL_TEXT,type InboundMessage,type MessagingTransport,type TransportSink}from"../messaging-types";
import*as n0 from"./whatsapp-events";
import type{WhatsAppConnectionHandle,WhatsAppRuntime}from"./whatsapp-runtime";
import type{WhatsAppSessionState}from"./whatsapp-session";
const logic=<T>(op:string,fields:DynamicRecord):T=>requireNative(nativeDocument<T>("json",JSON.stringify(bridgeValue({op:`messagingDriverLogic.${op}`,...fields}))));
const y=createOpenBotLogger("whatsapp");
const z=2_000;
const A=1_500;
const B=60_000;
const C=60*60_000;
export class WhatsAppTransport implements MessagingTransport{
readonly#n:WhatsAppRuntime;
readonly#a:WhatsAppConnectionHandle;
readonly#j:()=>n0.WhatsAppIdentity;
readonly#e:string;
readonly#o=new Set<string>();
readonly#b=new Map<string,Pending>();
readonly#k=new Map<string,ReturnType<typeof setTimeout>>();
readonly#g:{spans:number[];pausedUntil:number}={spans:[],pausedUntil:0};
#c:TransportSink|null=null;
#p:Promise<void>=Promise.resolve();
#i:Array<()=>void>=[];
#l:ReturnType<typeof setInterval>|null=null;
#d=false;
constructor(b:WhatsAppTransportOptions){this.#n=b.runtime;this.#a=b.handle;this.#j=b.identity;this.#e=b.workspaceId;}
#st(b:WhatsAppSessionState):void{const a=logic<{forward:boolean;state:MessagingConnectionState|null}>("waTransportState",{state:b,sinkPresent:Boolean(this.#c)});if(a.forward&&a.state)this.#c?.state(a.state);}
start(g:TransportSink):void{this.#c=g;const{session:h,store:j}=this.#a;this.#i.push(h.onState(a=>this.#st(a)),h.onUpsert(({messages:c,type:d})=>{const e=h.upsertWindow();for(const b of c){const a=logic<"fresh"|"append"|"skip">("waTransportUpsert",{type:d,sentMs:n0.sentAt(b),openedAt:e.openedAt,synced:e.synced,now:e.now});if(a==="fresh")this.#f(b,true);else if(a==="append")this.#f(b,false,true);}}));j.prune();this.#l=setInterval(()=>this.#a.store.prune(),C);this.#l.unref?.();g.state(logic<MessagingConnectionState>("waTransportInitial",{sessionOpen:h.state==="open"}));for(const b of j.unhandled()){const a=F(b.payload);if(a)this.#f(a,false);}h.start();}
reconnect():void{this.#a.session.reconnect();}
readonly stop=E.fn("WhatsAppTransport.stop")(function*(this:WhatsAppTransport){this.#c=null;for(const a of this.#i.splice(0))a();for(const a of this.#b.values())clearTimeout(a.timer);this.#b.clear();for(const[b,c]of this.#k){clearTimeout(c);this.#a.store.markHandled(b);}this.#k.clear();if(this.#l)clearInterval(this.#l);this.#l=null;yield*this.#a.session.stop();});
#f(b:WAMessage,c:boolean,d=false):void{this.#p=this.#p.then(()=>this.#v(b,c,d)).catch((a:unknown)=>{y.warn("A WhatsApp message could not be read.",{cause:a instanceof Error?a.name:"unknown"});});}
async#v(f:WAMessage,h:boolean,i:boolean):Promise<void>{const k=f.key.remoteJid;const l=logic<string|null>("waDedupKey",{chat:k??null,id:f.key.id??null});if(!l||f.messageStubType===proto.WebMessageInfo.StubType.CIPHERTEXT)return;if(i?this.#o.has(l):this.#q(l))return;const{session:m,store:p,chats:r}=this.#a;let x:n0.WhatsAppEvent|null;try{x=await n0.whatsAppInbound(f,{me:this.#j(),openedAt:m.openedAt,now:Date.now(),rules:this.#n.policy.rules(this.#e),chats:r,isOwnPost:a=>m.isOwnPost(a),threadOf:a=>p.getPost(a)?.threadKey??null,numberForLid:async a=>{const b=m.socket()?.signalRepository.lidMapping;const c=b?await b.getPNForLID(a).catch(()=>null):null;return c?logic<string>("waNormalizedUser",{jid:c}):null;},historyOnly:i});}catch(a){y.warn("A WhatsApp message could not be read.",{cause:a instanceof Error?a.name:"unknown"});return;}if(!x||!this.#c)return;if(x.type==="pairing")return this.#w(x);if(x.type==="otherOpenBot"){if(this.#d)return;this.#d=await this.#s(x.chatJid,"status.messaging.whatsappOtherOpenBot");return;}if(x.type==="action"){this.#c.action(x.action);return;}if(h&&x.chatJid===n0.userJid(this.#j().number)){const a=n0.sentAt(f)||Date.now();const c=logic<{action:"allow"|"pause"|"paused";spans:number[];pausedUntil:number}>("waSelfChatLimit",{at:a,isCancel:CANCEL_TEXT.test(x.message.text.trim()),spans:this.#g.spans,pausedUntil:this.#g.pausedUntil});this.#g.spans=c.spans;this.#g.pausedUntil=c.pausedUntil;const d=c.action;if(d==="pause"){y.warn("The owner's own WhatsApp chat got too many requests; it gets no answers for a while.");await this.#s(x.chatJid,"status.messaging.whatsappPaused");return;}if(d==="paused")return;}if(h)p.journal({dedupKey:l,payload:J(f),receivedAt:Date.now()});if(x.isGroup)p.putPost(x.message.platformMessageId,{chatJid:x.chatJid,threadKey:x.message.threadKey});if(h)this.#u(x.message,l);else this.#t(x.message,l);}
#u(a:InboundMessage,c:string):void{const d=`${a.platformChannelId}:${a.threadKey}:${a.authorId}`;const e=this.#b.get(d);const f=logic<{action:"merge"|"flushDirect"|"direct"|"pending";message?:InboundMessage}>("waQueueStep",{pending:e?.message??null,incoming:a});if(f.action==="merge"&&e&&f.message){clearTimeout(e.timer);e.followers.push(c);e.message=f.message;e.timer=this.#m(d);return;}if(f.action==="flushDirect"&&e)this.#r(d);if(f.action==="flushDirect"||f.action==="direct"){this.#t(a,c);return;}this.#b.set(d,{message:a,head:c,followers:[],timer:this.#m(d)});}
#m(a:string):ReturnType<typeof setTimeout>{const b=setTimeout(()=>this.#r(a),A);b.unref?.();return b;}
#r(d:string):void{const e=this.#b.get(d);this.#b.delete(d);if(!e||!this.#c)return;clearTimeout(e.timer);this.#c.message(e.message);for(const b of e.followers)this.#a.store.markHandled(b);this.#h(e.head);}
#t(a:InboundMessage,b:string):void{this.#c?.message(a);this.#h(b);}
#h(b:string):void{const c=setTimeout(()=>{this.#k.delete(b);this.#a.store.markHandled(b);},B);c.unref?.();this.#k.set(b,c);}
async#w(b:Extract<n0.WhatsAppEvent,{type:"pairing";}>):Promise<void>{const c=this.#n.policy.pairing(this.#e,b.senderId,b.name);if(!c?.created)return;await E.runPromise(this.#a.session.send(b.chatJid,{text:sourceText("status.messaging.whatsappPairingCode",{code:c.code})}).pipe(E.catch(()=>E.void)));}
#s(b:string,c:"status.messaging.whatsappOtherOpenBot"|"status.messaging.whatsappPaused"){return E.runPromise(this.#a.session.send(b,{text:sourceText(c)}).pipe(E.as(true),E.catch(()=>E.succeed(false))));}
#q(b:string):boolean{if(this.#o.has(b))return true;this.#o.add(b);if(this.#o.size>z){const a=this.#o.values().next().value;if(a!==undefined)this.#o.delete(a);}return false;}
}
function J(a:WAMessage):string{const b:JournalEntry={message:Buffer.from(proto.WebMessageInfo.encode(a).finish()).toString("base64"),...(a.key.remoteJidAlt?{remoteJidAlt:a.key.remoteJidAlt}:{}),...(a.key.participantAlt?{participantAlt:a.key.participantAlt}:{})};return JSON.stringify(b);}
function F(f:string):WAMessage|null{try{const{message:a,remoteJidAlt:b,participantAlt:c}=JSON.parse(f);if(typeof a!=="string")return null;const d=proto.WebMessageInfo.decode(Buffer.from(a,"base64"));if(!d.key)return null;const e={...d.key,...(typeof b==="string"?{remoteJidAlt:b}:{}),...(typeof c==="string"?{participantAlt:c}:{})};return Object.assign(d,{key:e});}catch{return null;}}
