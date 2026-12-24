// biome-ignore-all format assist/source/organizeImports: compact token layout
import{open as OP}from"node:fs/promises";
import{type DiscordApiRequest as DQ,type DiscordEmbed as DE,type DiscordHistoryMessage as DH,DISCORD_UPLOAD_BYTES_LIMIT as UL}from"@openbot/contracts/signal-protocol/discord-api";
import type{DynamicRecord as DR}from"@openbot/contracts/runtime-values";
import{sourceText as ST}from"@openbot/i18n/source";
import{Deferred as DF,Effect as E,Result as R}from"effect";
import{causeHelpers as CH}from"../../effect-boundary";
import { nativeDocument, requireNative } from "../../native-request";
import{bridgeValue}from"../../rust-backend";
import{mentionNames as MN}from"../messaging-mentions";
import type{MessagingAnswerFile as AF}from"../messaging-threads";
import{type ConnectionIdentity as CI,DiscordApiError as DA,type InboundFile as IF,type MessageBody as MB,type MessageTarget as MT,MessagingAdapterError as AE,type MessagingDriver as MD,type MessagingDriverOptions as MO,type MessagingIngress as MI,type MessagingPlaces as PS,type StatusReaction as SR,type ContextEntry as XE}from"../messaging-types";
import*as DN from"./discord-native";
import{DiscordTransport as DT}from"./discord-transport";
const logic=<T>(op:string,fields:DR):T=>requireNative(nativeDocument<T>("json",JSON.stringify(bridgeValue({op:`messagingDriverLogic.${op}`,...fields}))));
const io=CH(AE).io;
const P0=(fields:DR):DQ=>logic<DQ>("discordPlan",fields);
const CH0=(fields:DR):string[]=>logic<string[]>("discordChunks",fields);
const IG=()=>{};
type RecentState={cursor:string};
class D{readonly platform="discord"as const;readonly#g:MI;readonly#i:string;readonly#n:string;readonly#a:string;readonly#l:(a:string)=>void;readonly#m=new Map<string,DF.Deferred<string>>();readonly#p=new Map<string,DF.Deferred<string>>();
constructor(g:MI,c:Record<string,string>,o:MO){this.#g=g;this.#i=c.guildId??"";this.#n=c.guildName??this.#i;this.#a=c.appId??"";this.#l=o.rateLimited;}
identify():E.Effect<CI,AE>{return E.succeed({workspaceId:this.#i,workspaceName:this.#n,botUserId:this.#a,appId:this.#a,missingScopes:[]});}
readonly post=E.fnUntraced(function*(this:D,t:MT,b:MB){const p=P0({kind:"post",guildId:this.#i,channelId:t.platformChannelId,threadId:t.replyThreadId,text:b.text,buttons:b.buttons??[],embeds:b.embeds});const r=yield*this.#call(p,(v:unknown)=>v);const id=yield*DN.discordMessageIdDecodeNative(r);if(id===null)return yield*new AE({cause:new DA("createMessage","invalid_answer")});return id;});
readonly edit=E.fnUntraced(function*(this:D,t:MT,m:string,b:MB){const p=P0({kind:"edit",guildId:this.#i,channelId:t.platformChannelId,messageId:m,text:b.text,buttons:b.buttons??[]});yield*this.#call(p,IG);return m;});
readonly postPrivate=E.fnUntraced(function*(this:D,_t:MT,_u:string,x:string,h?:string){if(!h)return;const p=P0({kind:"interactionReply",guildId:this.#i,interactionId:h,text:x});yield*this.#call(p,IG);});
readonly react=E.fnUntraced(function*(this:D,t:MT,m:string,r:SR,on:boolean){const p=P0({kind:"statusReact",guildId:this.#i,channelId:t.platformChannelId,messageId:m,reaction:r,on});yield*this.#call(p,IG);});
readonly addEmoji=E.fnUntraced(function*(this:D,t:MT,m:string,e:string){const p=P0({kind:"react",guildId:this.#i,channelId:t.platformChannelId,messageId:m,emoji:e,on:true});yield*this.#call(p,IG);});
readonly postAnswer=E.fnUntraced(function*(this:D,t:MT,md:string,rep:string|null){const[first="",...rest]=CH0({text:md});let id:string;if(rep){id=rep;const u=yield*E.result(this.edit(t,rep,{text:first}));if(!R.isSuccess(u)){const p=P0({kind:"delete",guildId:this.#i,channelId:t.platformChannelId,messageId:rep});yield*this.#call(p,IG).pipe(E.catch(()=>E.void));id=yield*this.post(t,{text:first});}}else id=yield*this.post(t,{text:first});for(const c of rest)yield*this.post(t,{text:c});return id;});
readonly postEmbeds=E.fnUntraced(function*(this:D,t:MT,md:string,embeds:DE[]){const[first="",...rest]=CH0({text:md});const id=yield*this.post(t,{text:first,embeds});for(const c of rest)yield*this.post(t,{text:c});return id;});
readonly upload=E.fnUntraced(function*(this:D,t:MT,files:AF[]){const sk:string[]=[];for(const f of files){const a=yield*E.result(E.gen({self:this},function*(){const b=yield*readAtMost(f.path,UL);if(b===null||b.byteLength===0)return false;const p=P0({kind:"upload",guildId:this.#i,channelId:t.platformChannelId,threadId:t.replyThreadId,filename:f.name});yield*this.#call(p,IG,{bytes:b,mimeType:f.mimeType});return true;}));if(R.isFailure(a)||!a.success)sk.push(f.name);}return{skipped:sk,firstId:null};});
readonly postFileWithText=E.fnUntraced(function*(this:D,t:MT,md:string,f:AF){const p=logic<DQ|null>("discordPlan",{kind:"uploadText",guildId:this.#i,channelId:t.platformChannelId,threadId:t.replyThreadId,filename:f.name,markdown:md});if(p===null)return null;const b=yield*readAtMost(f.path,UL).pipe(E.catch(()=>E.succeed(null)));if(b===null||b.byteLength===0)return null;const pr=yield*E.result(this.#call(p,(v:unknown)=>v,{bytes:b,mimeType:f.mimeType}));let fl:AE;if(R.isSuccess(pr)){const id=yield*DN.discordMessageIdDecodeNative(pr.success);if(id!==null)return id;fl=new AE({cause:new DA("upload","invalid_answer")});}else fl=pr.failure;const rf=yield*DN.discordReplyNative<{refused:boolean}>("refusedStep",{isApiError:fl.cause instanceof DA,code:fl.cause instanceof DA?fl.cause.code:null});if(rf.refused)return null;return yield*E.fail(fl);});
readonly history=E.fnUntraced(function*(this:D,ch:string,k:string,a:string|null,b:string){const m=yield*this.#hp(ch,k===b?"preceding":"chain",k,b);const v=yield*this.#vis(m,{excludeBots:true,afterId:a});return yield*this.#ent(v);});
readonly recent=E.fnUntraced(function*(this:D,ch:string,k:string|null,l:number){const now=Date.now();const st=yield*DN.discordReplyNative<{mode:"thread";before:string}|{mode:"channel";state:RecentState}>("recentStart",{nowMs:now,limit:l,threadKey:k});if(st.mode==="thread"){const c=yield*this.#hp(ch,"chain",k,st.before);const v=yield*this.#vis(c,{excludeBots:false,afterId:null});return{messages:(yield*this.#ent(v)).slice(-l)};}let vis:DH[]|null=null;let state=st.state;let stop=false;while(!stop){const rd:DH[]=[];let done=false;while(!done){const b=yield*this.#lm(ch,state.cursor);rd.push(...b);const s=yield*DN.discordReplyNative<{state:RecentState;done:boolean}>("recentRead",{state,batchLength:b.length,lastId:b.at(-1)?.id??null});state=s.state;done=s.done;}const wv=yield*this.#vis(rd,{excludeBots:false,afterId:null});const s=yield*DN.discordReplyNative<{state:RecentState;useVisible:boolean;breakAfter:boolean}>("recentWindow",{state,hasVisible:vis!==null,visibleCount:wv.length});if(!s.useVisible)break;vis=wv;state=s.state;stop=s.breakAfter;}if(!vis)return{messages:[]};const r=yield*DN.discordReplyNative<{indices:number[];note:string|null}>("recentResult",{state,messages:vis});const ids=r.indices;const pick=<T,>(xs:readonly T[],ix:readonly number[]):T[]=>ix.flatMap(i=>{const v=xs[i];return v===undefined?[]:[v];});return{messages:yield*this.#ent(pick(vis,ids)),...(r.note?{note:r.note}:{})};});
readonly#hp=E.fnUntraced(function*(this:D,ch:string,k:"chain"|"preceding",tk:string|null,b:string){const st=yield*DN.discordReplyNative<{cursor:string}>("historyStart",{kind:k,threadKey:tk,before:b});let cur=st.cursor;const pgs:DH[][]=[];for(let p=1;;p++){const b0=yield*this.#lm(ch,cur);pgs.push(b0);const s=yield*DN.discordReplyNative<{done:boolean;cursor:string|null}>("historyPage",{batchLength:b0.length,lastId:b0.at(-1)?.id??null,before:b,pagesUsed:p});if(s.done)break;cur=s.cursor??cur;}const sel=yield*DN.discordReplyNative<{indices:number[]}>("historySelect",{kind:k,threadKey:tk,before:b,pages:pgs});const flat=pgs.flat();return sel.indices.flatMap(i=>{const v=flat[i];return v===undefined?[]:[v];});});
#lm(ch:string,af:string):E.Effect<DH[],AE>{return E.gen({self:this},function*(){const p=P0({kind:"listMessages",guildId:this.#i,channelId:ch,after:af});const r=yield*this.#call(p,(v:unknown)=>v);const d=yield*DN.discordHistoryDecodeNative(r);if(d===null)return yield*new AE({cause:new DA("listMessages","invalid_answer")});return d;});}
readonly#vis=E.fnUntraced(function*(this:D,m:DH[],o:{readonly excludeBots:boolean;readonly afterId:string|null}){const s=yield*DN.discordReplyNative<{indices:number[]}>("visibleMessages",{messages:m,excludeBots:o.excludeBots,afterId:o.afterId});return m.filter((_,i)=>s.indices.includes(i));});
readonly#ent=E.fnUntraced(function*(this:D,m:DH[]){const{ids}=yield*DN.discordReplyNative<{ids:string[]}>("messageMentionIds",{messages:m});const nm=yield*MN(ids,(u)=>this.authorName(u));return(yield*DN.discordReplyNative<{messages:XE[]}>("entries",{messages:m,names:[...nm.entries()]})).messages;});
download(f:IF,d:string,m:number):E.Effect<void,AE>{return nativeDownload("downloadFile",{url:f.url,destination:d,maxBytes:m}).pipe(E.asVoid);}
readonly#name=E.fnUntraced(function*(this:D,cache:Map<string,DF.Deferred<string>>,key:string,plan:DQ,fb:string,render:(v:string)=>string){const c=cache.get(key);if(c)return yield*DF.await(c);const n=DF.makeUnsafe<string>();cache.set(key,n);yield*E.forkDetach(E.gen({self:this},function*(){const p=yield*this.#call(plan,(v:unknown)=>v);const d=yield*DN.discordNameDecodeNative(p);if(d===null)return yield*E.fail(new AE({cause:new Error("Signal returned an invalid Discord value.")}));return render(d);}).pipe(E.catch(()=>E.sync(()=>{cache.delete(key);return fb;})),E.flatMap((r)=>DF.succeed(n,r)),E.uninterruptible));return yield*DF.await(n);});
readonly authorName=E.fnUntraced(function*(this:D,u:string){return yield*this.#name(this.#m,u,P0({kind:"member",guildId:this.#i,userId:u}),u,(v)=>v);});
readonly placeName=E.fnUntraced(function*(this:D,ch:string){return yield*this.#name(this.#p,ch,P0({kind:"channel",guildId:this.#i,channelId:ch}),ch,(v)=>`#${v}`);});
places():E.Effect<PS,AE>{return E.gen({self:this},function*(){const p=P0({kind:"listChannels",guildId:this.#i});const r=yield*this.#call(p,(v:unknown)=>v);return yield*DN.discordReplyNative<PS>("placesResult",{payload:r});});}
roles():E.Effect<Array<{id:string;name:string}>,AE>{return E.gen({self:this},function*(){const p=P0({kind:"listRoles",guildId:this.#i});const r=yield*this.#call(p,(v:unknown)=>v);return yield*DN.discordRolesDecodeNative(r);});}
mention(u:string):string{return/^[0-9]+$/.test(u)?`<@${u}>`:u;}
#call<A>(request:DQ,decode:(v:unknown)=>A,file?:{bytes:Uint8Array;mimeType:string},attempt=0):E.Effect<A,AE>{return this.#g.discord(request,decode,file).pipe(E.catch((f)=>E.gen({self:this},function*(){const e=f.cause;const ae=e instanceof DA?e:null;const s=yield*DN.discordReplyNative<{action:"retry"|"fail";waitMs:number;notice:boolean}>("rateLimitStep",{isApiError:ae!==null,code:ae?.code??null,retryAfterMs:ae?.retryAfterMs??null,attempt});if(s.action!=="retry")return yield*E.fail(f);if(s.notice)this.#l(new Date(Date.now()+s.waitMs).toISOString());return yield*E.sleep(s.waitMs).pipe(E.andThen(this.#call(request,decode,file,attempt+1)));})));}
}
export const discordDriver=(o:{ingress?:MI}={}):MD=>({platform:"discord",requiredCredential:"guildId",createAdapter(c,d){if(!o.ingress)throw new Error(ST("error.messaging.discordUnsupported"));return new D(o.ingress,c,d);},createTransport(_c,i){if(!o.ingress)throw new Error(ST("error.messaging.discordUnsupported"));return new DT(o.ingress,i.workspaceId);}});
const readAtMost=E.fnUntraced(function*(p:string,l:number){return yield*E.acquireUseRelease(io(()=>OP(p,"r")),(f)=>io(async()=>{const{size}=await f.stat();if(size>l)return null;const b=Buffer.alloc(Math.min(size,l)+1);let n=0;for(;;){const{bytesRead}=await f.read(b,n,b.length-n,null);if(bytesRead===0)break;n+=bytesRead;if(n===b.length)return null;}return b.subarray(0,n);}),(f)=>E.promise(()=>f.close()));});
type Download<Ok> =
  | (Ok & { readonly tag: "ok" })
  | { readonly tag: "error"; readonly code: string }
  | { readonly tag: "io"; readonly message: string };
const nativeDownload = <Ok>(method: string, request: DR): E.Effect<Ok, AE> =>
  DN.discordReplyNative<Download<Ok>>(method, request).pipe(
    E.flatMap((outcome: Download<Ok>) => {
      if (outcome.tag === "ok") return E.succeed(outcome);
      return E.fail(
        new AE({ cause: outcome.tag === "error" ? new DA("download", outcome.code) : new Error(outcome.message) }),
      );
    }),
  );
export const downloadDiscordAttachment = (url: string, maxBytes: number, allowedOrigins?: readonly string[]) =>
  nativeDownload<{ bytesBase64: string }>("downloadBytes", { url, maxBytes, allowedOrigins }).pipe(
    E.map(({ bytesBase64 }: { bytesBase64: string }) => Buffer.from(bytesBase64, "base64")),
  );
