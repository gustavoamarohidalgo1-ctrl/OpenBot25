// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{RunningLink,WhatsAppConnectHooks,WhatsAppConnectOptions,WhatsAppErrorKey}from"./whatsapp-connect-types";
import{randomUUID}from"node:crypto";
import type{StartWhatsAppLinkInput as SLI,WhatsAppAccount as WA,WhatsAppLinkState as WLS,WhatsAppSender as WS}from"@openbot/contracts/ipc";
import{MESSAGING_LIMITS as ML}from"@openbot/contracts/ipc";
import type{DynamicRecord}from"@openbot/contracts/runtime-values";
import{sourceText}from"@openbot/i18n/source";
import{newStoreKey}from"@openbot/whatsapp/auth-store";
import{isJidGroup}from"@openbot/whatsapp/baileys";
import{Effect as E,Schema}from"effect";
import type{MessagingRulesContract}from"../../messaging-rust-contract";
import { nativeDocument, requireNative } from "../../native-request";
import{bridgeValue}from"../../rust-backend";
import{rustLogic}from"../../rust-logic";
import type{MessagingHistoryStore}from"../messaging-history-store";
import type{MessagingCredentials}from"../messaging-service";
import type{MessagingStore}from"../messaging-store";
import type{WhatsAppHistory}from"./whatsapp-archive";
import type{WhatsAppConnectionHandle,WhatsAppPolicy,WhatsAppRuntime}from"./whatsapp-runtime";
import{WhatsAppPairingRequests as P,answersEveryMessage as A,type WhatsAppSenderRules as R}from"./whatsapp-senders";
type W=WhatsAppConnect;
const rules=rustLogic<MessagingRulesContract>("messagingRules");
const logic=<T>(op:string,fields:DynamicRecord):T=>requireNative(nativeDocument<T>("json",JSON.stringify(bridgeValue({op:`messagingDriverLogic.${op}`,...fields}))));
export class WhatsAppConnectFailed extends Schema.TaggedError<WhatsAppConnectFailed>()("WhatsAppConnectFailed",{cause:Schema.Defect()}){}
const q=3*60_000;
const r=5_000;
const s:WLS={status:"idle",qr:null,code:null,workspaceId:null,error:null};
export class WhatsAppConnect implements WhatsAppPolicy{
readonly#e:WhatsAppRuntime;
readonly#c:MessagingStore;
readonly#n:MessagingHistoryStore;
readonly#a:MessagingCredentials;
readonly#f:WhatsAppConnectHooks;
readonly#g=new P();
#i:RunningLink|null=null;
#d:WLS=s;
constructor(b:WhatsAppConnectOptions){this.#e=b.runtime;this.#c=b.store;this.#n=b.history;this.#a=b.credentials;this.#f=b.hooks;this.#e.setPolicy(this);}
linkState():WLS{return this.#d;}
readonly startLink=E.fn("WhatsAppConnect.startLink")(function*(this:W,c:SLI){yield*this.cancelLink();const g=`link-${randomUUID()}`;const h=newStoreKey();let j:WhatsAppConnectionHandle;try{j=this.#e.open(g,h,true);}catch{this.#d={...s,status:"failed",error:"unavailable"};return this.#d;}const k=setTimeout(()=>this.#f.dispatch(this.#l(m,"timeout")),q);k.unref?.();const m:RunningLink={storeId:g,handle:j,timer:k,unsubscribe:[],finishing:false};this.#i=m;this.#d={...s,status:"waiting"};let n=false;m.unsubscribe.push(j.session.onQr(b=>{if(this.#i!==m)return;if(c.method==="qr"){this.#d={...this.#d,qr:b};return;}if(n||!c.phoneNumber)return;n=true;this.#f.dispatch(j.session.requestPairingCode(c.phoneNumber).pipe(E.flatMap(a=>E.sync(()=>{if(this.#i===m)this.#d={...this.#d,code:rules("pairingCode",{code:a})};})),E.catch(()=>this.#l(m,"refused"))));}),j.session.onState(a=>{if(this.#i!==m)return;const b=rules("linkStep",{state:a,linked:a==="open"&&j.store.linked,finishing:m.finishing});if(b!==null)this.#f.dispatch(b==="finish"?this.#o(m,h,c.ownNumber):this.#l(m,b));}));j.session.start({codeLink:c.method==="code"});return this.#d;});
readonly cancelLink=E.fn("WhatsAppConnect.cancelLink")(function*(this:W){const a=this.#i;if(!a||a.finishing)return;yield*this.#p(a,true);this.#d=s;});
rules(b:string):R{const d=this.#c.connectionForWorkspace("whatsapp",b);if(!d)return{ownNumber:true,contacts:new Map(),groups:new Set(),readOnly:new Set(),everyMessage:new Set()};const e=this.#c.allowedSenders(d.connectionId);const f=logic<{names:[string,string][];groups:string[];readOnly:string[];everyMessage:string[]}>("waSenderPolicy",{senders:e});return{ownNumber:this.#h(d.connectionId),contacts:new Map(f.names),groups:new Set(f.groups),readOnly:new Set(f.readOnly),everyMessage:new Set(f.everyMessage)};}
pairing(a:string,b:string,d:string):{code:string;created:boolean;}|null{const e=this.#c.connectionForWorkspace("whatsapp",a);if(!e?.enabled||this.#h(e.connectionId))return null;return this.#g.request(a,b,d);}
history(a:string):WhatsAppHistory|null{const b=this.#c.connectionForWorkspace("whatsapp",a);return b?{connectionId:b.connectionId,store:this.#n}:null;}
accounts():WA[]{return this.#c.connections().filter(b=>b.platform==="whatsapp"&&this.#a.status(b.connectionId)!=="missing").map(a=>{const c=this.#a.get(a.connectionId);return{workspaceId:a.workspaceId,ownNumber:c?.ownNumber!=="0",workingMessage:c?.workingMessage!=="0",statusReactions:c?.statusReactions!=="0",allowedSenders:this.#c.allowedSenders(a.connectionId).slice(0,ML.allowedSenders),pendingRequests:this.#g.list(a.workspaceId)};});}
readonly addSender=E.fn("WhatsAppConnect.addSender")(function*(this:W,a:string,b:WS){yield*this.#j(a,b,true);});
#j(e:string,f:WS,g:boolean):E.Effect<void,WhatsAppConnectFailed>{return E.gen({self:this},function*(){const a=yield*this.#b(e);const d=f.kind==="contact"?yield*this.#k(a,f.id,g):f.id;if(this.#c.allowedSenders(a).length>=ML.allowedSenders)return yield*u("error.messaging.whatsappTooManySenders");this.#c.addAllowedSender(a,{...f,id:d});});}
#k(d:string,e:string,f:boolean):E.Effect<string,WhatsAppConnectFailed>{const g=this.#m(d)?.session;const h=logic<string[]>("waNumberForms",{number:e});if(!g||!f&&h.length===1)return E.succeed(e);return g.registered(h).pipe(E.map(b=>logic<string|null>("waContactSenderId",{forms:h,registered:b??null,existing:e,force:f})),E.timeoutOrElse({duration:r,orElse:()=>E.succeed(e)}),E.catch(()=>E.succeed(e)),E.flatMap(a=>a===null?u("error.messaging.whatsappNumberNotFound"):E.succeed(a)));}
readonly removeSender=E.fn("WhatsAppConnect.removeSender")(function*(this:W,a:string,d:string){const e=yield*this.#b(a);this.#c.removeAllowedSender(e,d);});
readonly setSenderReadOnly=E.fn("WhatsAppConnect.setSenderReadOnly")(function*(this:W,a:string,d:string,e:boolean){const f=yield*this.#b(a);if(!this.#c.setAllowedSenderReadOnly(f,d,e))return yield*u("error.messaging.whatsappSenderNotFound");});
readonly setGroupEveryMessage=E.fn("WhatsAppConnect.setGroupEveryMessage")(function*(this:W,a:string,d:string,e:boolean){const f=yield*this.#b(a);if(!this.#c.setAllowedGroupEveryMessage(f,d,e))return yield*u("error.messaging.whatsappSenderNotFound");});
readonly answerRequest=E.fn("WhatsAppConnect.answerRequest")(function*(this:W,a:string,c:string,d:boolean){const e=yield*this.#b(a);const f=this.#g.take(a,c);if(!f)return yield*u("error.messaging.whatsappRequestEnded");if(!d)return;yield*this.#j(a,{id:f.senderId,kind:"contact",name:f.name},false);const h=this.#m(e);if(h)yield*h.session.send(`${f.senderId}@s.whatsapp.net`,{text:sourceText("status.messaging.whatsappPairingApproved")}).pipe(E.catch(()=>E.void));});
readonly setOwnNumber=E.fn("WhatsAppConnect.setOwnNumber")(function*(this:W,c:string,d:boolean){const e=yield*this.#b(c);const f=this.#a.get(e);if(!f)return yield*u("error.messaging.whatsappNotConnected");yield*this.#a.set(e,{...f,ownNumber:d?"1":"0"});if(d)this.#g.clear(c);});
readonly setWorkingMessage=E.fn("WhatsAppConnect.setWorkingMessage")(function*(this:W,c:string,d:boolean){const e=yield*this.#b(c);const f=this.#a.get(e);if(!f)return yield*u("error.messaging.whatsappNotConnected");yield*this.#a.set(e,{...f,workingMessage:d?"1":"0"});});
readonly setStatusReactions=E.fn("WhatsAppConnect.setStatusReactions")(function*(this:W,c:string,d:boolean){const e=yield*this.#b(c);const f=this.#a.get(e);if(!f)return yield*u("error.messaging.whatsappNotConnected");yield*this.#a.set(e,{...f,statusReactions:d?"1":"0"});});
readonly groups=E.fn("WhatsAppConnect.groups")(function*(this:W,c:string){const d=yield*this.#b(c);const e=this.#m(d);if(!e?.session.socket())return yield*u("error.messaging.whatsappNotConnected");const f=yield*e.session.groups().pipe(E.mapError(()=>t("error.messaging.whatsappNotConnected")));for(const a of f)e.chats.rememberGroup(a.id,a.subject);const g=logic<{id:string;name:string}[]>("waGroupList",{groups:f.map(a=>({id:a.id,subject:a.subject??null})),nameLimit:ML.name});return{groups:g.sort((a,b)=>a.name.localeCompare(b.name)).slice(0,ML.groups)};});
forget(a:string):void{this.#g.clear(a);}
readonly#o=E.fn("WhatsAppConnect.finish")(function*(this:W,g:RunningLink,h:Uint8Array,j:boolean){if(g.finishing||this.#i!==g)return;g.finishing=true;const k=logic<{number:string;workspaceName:string}|null>("waFinishDetails",{meId:g.handle.store.creds.me?.id??null,meLid:g.handle.store.creds.me?.lid??null,meName:g.handle.store.creds.me?.name??null});if(!k)return yield*this.#l(g,"refused");yield*this.#p(g,false);yield*E.gen({self:this},function*(){const b=yield*this.#f.prepare(k.number,k.workspaceName);const c=this.#a.get(b);const d=c?.storeId;this.#e.promote(g.storeId);yield*this.#f.finish(b,{whatsappStoreKey:Buffer.from(h).toString("base64"),storeId:g.storeId,ownNumber:j?"1":"0",...(c?.workingMessage==="0"?{workingMessage:"0"}:{}),...(c?.statusReactions==="0"?{statusReactions:"0"}:{})});if(d&&d!==g.storeId)this.#e.delete(d);}).pipe(E.onError(()=>E.gen({self:this},function*(){yield*g.handle.session.stop();this.#e.delete(g.storeId);this.#d={...s,status:"failed",error:"unavailable"};})));this.#d={...s,status:"linked",workspaceId:k.number};this.#f.dispatch(g.handle.session.send(`${k.number}@s.whatsapp.net`,{text:sourceText(j?"status.messaging.whatsappWelcomeOwn":"status.messaging.whatsappWelcomeDedicated")}).pipe(E.asVoid,E.catch(()=>E.void)));});
#l(a:RunningLink,b:NonNullable<WLS["error"]>):E.Effect<void>{return E.gen({self:this},function*(){if(this.#i!==a)return;yield*this.#p(a,true);this.#d={...s,status:"failed",error:b};});}
#p(b:RunningLink,c:boolean):E.Effect<void>{return E.gen({self:this},function*(){if(this.#i===b)this.#i=null;clearTimeout(b.timer);for(const a of b.unsubscribe.splice(0))a();if(!c)return;yield*b.handle.session.stop();this.#e.delete(b.storeId);});}
#m(b:string):WhatsAppConnectionHandle|null{const c=this.#a.get(b)?.storeId;return c?this.#e.get(c):null;}
#h(b:string):boolean{return this.#a.get(b)?.ownNumber!=="0";}
postsAsOwner(a:string,b:string):boolean{const d=this.#c.connection(a);if(d?.platform!=="whatsapp"||!this.#h(a))return false;return b.split("@")[0]!==d.workspaceId;}
workingMessage(b:string):boolean{return this.#a.get(b)?.workingMessage!=="0";}
postsStatus(a:string,b:string):boolean{if(this.#c.connection(a)?.platform!=="whatsapp")return true;return this.workingMessage(a)&&!isJidGroup(b);}
everyMessageGroup(a:string,b:string):boolean{const d=this.#c.connection(a);if(d?.platform!=="whatsapp"||!isJidGroup(b))return false;return A(this.rules(d.workspaceId),b);}
statusReactions(b:string):boolean{return this.#a.get(b)?.statusReactions!=="0";}
#b(d:string):E.Effect<string,WhatsAppConnectFailed>{const e=this.#c.connectionForWorkspace("whatsapp",d);return e&&this.#a.status(e.connectionId)!=="missing"?E.succeed(e.connectionId):u("error.messaging.whatsappNotConnected");}
}
const t=(a:WhatsAppErrorKey):WhatsAppConnectFailed=>new WhatsAppConnectFailed({cause:new Error(sourceText(a))});
const u=(a:WhatsAppErrorKey):E.Effect<never,WhatsAppConnectFailed>=>E.fail(t(a));
