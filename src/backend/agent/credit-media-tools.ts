// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import type{ CreditAsksPerson as A, CreditMediaAnswerBefore as B, CreditMediaApproval as C, CreditMediaOutcome as D, CreditMediaRun as G, CreditMediaShown as H, CreditMediaToolsOptions as J, Delivery as L, UnfinishedJob as V }from"./credit-media-tools-types"
export type{ CreditAsksPerson, CreditMediaReport, CreditMediaShown }from"./credit-media-tools-types"

import{createHash as z,randomUUID as T}from"node:crypto"

import{attachmentMimeTypeForName as q}from"@openbot/contracts/attachment-files"

import type*as n0 from"@openbot/contracts/credit-media"

import type*as n1 from"@openbot/contracts/ipc"

import type{DynamicRecord as AB}from"@openbot/contracts/runtime-values"

import{sourceText as AC,type SourceMessages as AD}from"@openbot/i18n/source"

import{Effect as E,Exit,Fiber as AE,Option}from"effect"

import{imageSizeOfBytes as sz}from"../image-header-size"

import { requireNative as Q } from "../native-request";import type{DynamicToolResult as DR}from"../protocol"

import{toolDescriptions as td}from"../tool-descriptions"

import type{CreditMediaAgentRequest as CRQ,CreditMediaInputRead as CIR,CreditMediaWorkflows as W}from"../workflows/credit-media"

import{agentTools as at}from"./agent-catalog"

import type{CreditsHoldAnswer as CHA,CreditsHoldCall as CHC,CreditsHoldWallet as CHW}from"./attention-registry"

import{openBotToolFailure as F,openBotToolResult as OK}from"./routine-tools"

import{N,Z,type ZO}from"../browser-tools"

export const LIST_MEDIA_MODELS_TOOL="list_media_models"

const GI="generate_image",GV="generate_video"

export const CREDIT_MEDIA_TOOL_NAMES:ReadonlySet<St>=new Set([LIST_MEDIA_MODELS_TOOL,GI,GV])

export const DEFAULT_MEDIA_APPROVAL_CREDITS=50

const UJ=60*60_000,U="Native operation is unavailable."

type M=n0.CreditMediaModel
type K=n0.CreditMediaGenerationKind
type R=G
type O=J
type TC=CreditMediaToolCall

type FK="error.billing.mediaSignInRequired"|"error.agent.creditMediaDeclined"|"error.agent.creditMediaNotSaved"

type RP={model:St
credits:Nu
balance:Nu
file:St
reason:St
channel:St}

type RK=Extract<keyof AD,`status.agent.credit${St}`>

type FF={t?:St
k?:FK}

type CR={s:AB
r:R
o?:St
f?:FF
n?:St
k?:St
v?:RP
ps?:St[]
rq?:CRQ
fs?:Omit<H,"bytes"|"mimeType">
of?:n1.MediaApprovalOffer
c?:Nu
b?:Nu|null
d?:Omit<L,"files">
m?:Bo
p?:A|null
h?:Bo
y?:AB
w?:M}

const isRK=(k:St):k is RK=>k.startsWith("status.agent.credit")

const S=(k:St,p:RP):St=>isRK(k)?AC(k,p):k

const ft=(f:FF):St=>f.t!==undefined?f.t:f.k?AC(f.k):""

const xo=(e:Exit.Exit<unknown,unknown>,o:D):D=>Exit.isSuccess(e)?o:Exit.hasInterrupts(e)?"stopped":"failed"

const idg=(files:readonly Uint8Array[]):St=>{const h=z("sha256")
for(const f of files)h.update(`${f.byteLength}:`).update(f)
return h.digest("hex")}

const ftx=td("mediaFields",{}),S0=N<{list:unknown
image:unknown
video:unknown}>("creditSchemas")

type Img={prompt:St
model?:St
aspect?:St
resolution?:St
images?:St[]}

type Vid=Img&{duration?:Nu
audio?:Bo
firstFrame?:St
lastFrame?:St}

const lmts=Z<ZO<{kind?:"image"|"video"}>>(S0.list,ftx),gis=Z<ZO<Img>>(S0.image,ftx),gvs=Z<ZO<Vid>>(S0.video,ftx)

export const CREDIT_MEDIA_TOOL_DEFINITIONS=at("creditMedia",{[LIST_MEDIA_MODELS_TOOL]:lmts.shape,[GI]:gis.shape,[GV]:gvs.shape})

export interface CreditMediaToolCall{agentId:St
turnId:St
tool:St
arguments:unknown
readInputs:(paths:readonly St[])=>E.Effect<readonly Uint8Array[],CreditMediaToolInputFailed>
approve:(reason:St,offer:n1.MediaApprovalOffer)=>E.Effect<C>
hold:(reason:St,hold:{call:CHC
balance:Nu|null
wallet:CHW})=>E.Effect<CHA>
requesters:readonly St[]
show:(media:H)=>E.Effect<St|null,unknown>
answerBefore?:B
}
export class CreditMediaToolInputFailed extends Error{}

export class CreditMediaTools{
readonly#o:O
readonly#u=new Map<St,V>()

constructor(o:O){this.#o=o
}
#t(c:TC){return N<{ok:Bo
error?:St
kind?:"image"|"video"|null}>("creditToolArgs",{t:c.tool,g:c.arguments})}
#k(models:M[],balance:n0.CreditMediaBalance|null,kind:K|null){const o=this.#o
return N<AB>("creditListResult",{m:models,b:balance,k:kind,aa:o.agentsAllowed(),ac:o.approvalCredits(),i:o.defaultModels("image"),v:o.defaultModels("video")})}
#l(k:K,r:DR):St{const c=r.contentItems[0]
return N<St>("creditLateText",{s:r.success,k,t:c?.type==="inputText"?c.text:null,x:{f:AC("status.agent.creditMediaLateFailed",{reason:"__REASON__"}),n:AC("error.agent.creditMediaNotSaved"),si:AC("status.agent.creditImageLateShown"),sv:AC("status.agent.creditVideoLateShown"),ft:AC("status.agent.creditMediaLateFile",{file:"__FILE__"})}})}
#r(r:R,o:D){const p=this.#o.report
return p?E.sync(()=>p({...r.facts,outcome:o,durationMs:Date.now()-r.startedAt})).pipe(E.catchDefect(()=>E.void)):E.void}
#m(j:L){const n=Date.now()
for(const[k,e]of this.#u)if(n-e.at>UJ)this.#u.delete(k)
const{files,key,jobId,planned,roles}=j
this.#u.set(key,{jobId,planned,roles,digest:idg(files),at:n})}
readonly handle=E.fn("CreditMediaTools.handle")(function*(this:CreditMediaTools,c:TC){const o=this.#o,m=o.media()
if(c.tool===LIST_MEDIA_MODELS_TOOL){if(!m?.available())return F(AC("error.billing.mediaSignInRequired"))
const a=this.#t(c)
if(!a.ok)return F(Q(a.error))
const[models,balance]=yield*E.all([m.models(),m.balance()],{concurrency:"unbounded"})
return OK(this.#k(models,balance,a.kind??null))}const s=N<CR>("creditStart",{a:c.agentId,t:c.turnId,u:c.tool,g:c.arguments,v:m?.available()===true,n:Date.now(),al:o.agentsAllowed(),ac:o.approvalCredits(),dm:o.defaultModels(c.tool===GI?"image":"video"),ab:o.askWhenBlocked(),mu:o.asksMuted(c.requesters)}),r=s.r
return yield*this.#g(m,c,r,s).pipe(E.onExit(e=>r.delivering?E.void:this.#r(r,xo(e,r.facts.outcome))))}).bind(this)

#g=E.fn("CreditMediaTools.generate")(function*(this:CreditMediaTools,m:W|null,c:TC,r:R,a:CR){const Y=(x:CR)=>{Object.assign(r,x.r)
return x},o=this.#o
let f:readonly Uint8Array[]=[],s=Y(a)
const X=(e:AB={})=>Y(N<CR>("creditStep",{s:s.s,...e}))
if(s.f)return F(ft(s.f))
const w=Q(m??undefined),k=s.n??"",ear=this.#u.get(k)
if(ear&&o.agentsAllowed()){const l=Date.now()-ear.at<=UJ?yield*E.result(w.unfinished(ear.jobId)):null
if(l?._tag==="Failure"){r.facts.outcome="failed"
return F(l.failure.message)}this.#u.delete(k)
if(l?.success===true){const d=yield*E.result(c.readInputs(ear.roles.map(x=>x.path)))
if(d._tag==="Success")f=d.success
s=d._tag==="Success"&&idg(d.success)===ear.digest?X({j:ear.jobId,p:ear.planned,rs:ear.roles}):X()}else s=X()}else s=X()
if(s.f)return F(ft(s.f))
while(s.o&&s.o!=="make"){switch(s.o){case"models":s=X({ms:yield*w.models()})
break
case"balance":s=X({ba:yield*w.balance()})
break
case"hold":{const W0:CHW={agentsAllowed:()=>o.agentsAllowed(),enableAgents:()=>o.enableAgents(),balance:()=>w.balance().pipe(E.map(b=>b?N<Nu|null>("creditSpendable",{b,w:s.w?.welcome===true}):null))}
s=X({an:yield*c.hold(S(s.k??"",Q(s.v)),{call:{kind:r.facts.kind,cost:Q(s.c)},balance:s.b??null,wallet:W0})})
if(s.m)yield*o.muteAsks(s.p??null).pipe(E.ignore)
break}case"inputs":{const d=yield*E.result(c.readInputs(Q(s.ps)))
if(d._tag==="Failure"){r.facts.outcome="input_failed"
return F(d.failure.message)}f=d.success
s=X({j:T()})
break}case"approve":{const p=yield*c.approve(S(s.k??"",Q(s.v)),Q(s.of))
s=X({a:p.accepted,c:p.choice??null,v:p.via??null})
break}default:throw new Error(U)}if(s.f)return F(ft(s.f))}const b=s.d
if(s.o!=="make"||!b)throw new Error(U)
return yield*this.#e(w,c,r,{...b,files:f},s)}).bind(this)

#e(w:W,c:TC,r:R,d:L,s:CR){const ri:CIR=(id)=>{const i=Number(id),ro=d.roles[i],b=d.files[i]
return E.succeed(ro&&b?{mimeType:q(ro.path),bytes:E.succeed(b)}:null)}
return E.suspend(()=>{r.delivering=true
return this.#v(w,c,r,ri,s,d).pipe(E.onExit(e=>this.#r(r,xo(e,r.facts.outcome))),E.forkIn(this.#o.scope(),{startImmediately:true}),E.flatMap(f=>this.#a(c,r,f)))})}
#a=E.fn("CreditMediaTools.answer")(function*(this:CreditMediaTools,c:TC,r:R,d:AE.Fiber<DR>){const a=c.answerBefore
if(!a)return yield*AE.join(d)
const e=yield*AE.join(d).pipe(E.timeoutOption(Math.max(0,a.at-Date.now())))
if(Option.isSome(e))return e.value
yield*AE.join(d).pipe(E.flatMap(x=>E.sync(()=>a.late(this.#l(r.facts.kind,x)))),E.ignore,E.forkIn(this.#o.scope(),{startImmediately:true}))
return N<DR>("creditMaking")}).bind(this)

#v=E.fn("CreditMediaTools.deliver")(function*(this:CreditMediaTools,m:W,c:TC,r:R,ri:CIR,a:CR,d:L){let s=a,b:Uint8Array|undefined,mt=""
const Y=(x:CR)=>{Object.assign(r,x.r,{delivering:true})
return x},X=(e:AB={})=>Y(N<CR>("creditStep",{s:s.s,...e}))
while(s.o){if(s.o==="make"){const a=yield*E.result(m.make(ri,Q(s.rq)))
if(a._tag==="Failure")s=X({o:false,m:a.failure.message})
else{b=a.success.bytes
mt=a.success.mimeType
s=X({o:true,mt,cr:a.success.credits})}}else if(s.o==="size")s=X({z:yield*sz(Q(b))})
else if(s.o==="show"){const f=Q(s.fs),a=yield*E.result(c.show({bytes:Q(b),mimeType:mt,...f}))
s=a._tag==="Success"?X({o:true,f:a.success}):X({o:false})}else throw new Error(U)
if(s.h)this.#m(d)
if(s.f)return F(ft(s.f))}if(!s.y)throw new Error(U)
const fit=r.facts.kind==="image"?this.#o.fitImage?.(Q(b)):null
if(fit&&typeof fit!=="string")return{success:true,contentItems:[{type:"inputText",text:JSON.stringify(s.y)},{type:"inputImage",imageUrl:fit.dataUrl}]}satisfies DR
return OK(s.y)}).bind(this)

}
