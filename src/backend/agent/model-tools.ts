// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import type{CustomEndpointModels as A,ListModelsRequest as B,ModelRequest as C,ProviderAccountRows as D,ProviderModels as I,ProviderStatusRow as J}from"./model-tools-types"
export type{ ListedCustomEndpoint, ModelRequest, ProviderAccountRows, ProviderStatusRow }from"./model-tools-types"

import type{AgentBackupModels as K,AgentModelChoice as L,AgentModelOption as M,AgentProviderState as O,AgentReasoningEffort as P,AgentSummary as Q,ProviderAccountStatus as R,UpdateAgentInput as T}from"@openbot/contracts/ipc"

import{AGENT_PROVIDERS as U,DEFAULT_PROVIDER_ACCOUNT_ID as V}from"@openbot/contracts/ipc"

import{sourceText as W,matchingSourceKeys as Y,type SourceMessages as S}from"@openbot/i18n/source"

import type{AgentProvider as Z}from"../agent-client"

import type { NativeRecord as i } from "../native-protocol-types";import{shortenDiagnostic as j}from"../stderr-diagnostics"

import{AgentSettingsRefused as l}from"./agent-settings-refused"

import type{AgentAccountSetupNative as y}from"./model-tools-native-types"

import{providerLabel as pl}from"./thread-items"

import{N}from"../browser-tools"

type FP={model:St
provider:St
models:St
effort:St
efforts:St}

type FK=Extract<keyof S,`error.agent.model${"Unavailable"|"VariantNotListed"|"NotListed"}`|`error.agent.reasoningEffort${"NotConfigurable"|"Unsupported"}`>

const isFK=(k:St):k is FK=>k.startsWith("error.agent.model")||k.startsWith("error.agent.reasoningEffort")

type Fail={error:St
provider?:Z
key?:St
params?:FP}

type LM=i<"ListModelsPayload",[Z,I,O,A]>

type RD=Pick<T,"provider"|"model"|"reasoningEffort">

const KS=N<{fixIn:St
unavailable:St}>("modelStrings")

const u=(a:Z,b:readonly J[]):Bo=>N<Bo>("modelCanRun",{p:a,s:b})

export{u as providerCanRun}

export function requireRunnableProvider(b:Pick<M,"provider"|"id">,c:readonly J[]):void{if(!u(b.provider,c))throw new l(v(b.id,pl(b.provider),c.find(a=>a.id===b.provider)))
}
const v=(a:St,b:St,c:J|undefined):St=>{const k=N<St>("modelNotReadyKind",{r:c??null})
if(k==="failed")return providerFailedText(a,b,c?.message??"")
const key=k==="error.agent.modelProviderSignInRequired"?k:k==="error.agent.modelProviderNotInstalled"?k:k==="error.agent.modelProviderOutdated"?k:"error.agent.modelProviderNotConnected"
return W(key,{model:a,provider:b})
}

export{v as providerNotReadyText}

export function providerFailedText(a:St,b:St,c:St):St{return W(Y(c).length>0?"error.agent.modelProviderFailed":"error.agent.modelProviderFailedCheck",{model:a,provider:b,detail:j(c)})
}
function w(d:Z,e:readonly J[]):St{const f=e.find(a=>a.id===d),g=f?.message?.trim()??"",p=pl(d)
const r=N<{key:St
notReady:Bo}>("providerWithoutModels",{p:f!==undefined,c:u(d,e),o:f?.off===true,m:g.length>0})
if(r.key==="error.agent.providerOff")return W(r.key,{provider:p,settings:KS.fixIn})
if(r.key==="error.agent.providerNotReady")return W(r.key,{provider:p,reason:x(j(g)),settings:KS.fixIn})
return W("error.agent.providerNotListed",{provider:p})
}
const x=(a:St):St=>/[.!?]$/.test(a)?a:`${a}.`

export function requireRunnableChange(c:Pick<Q,"provider"|"model">,d:Pick<T,"provider"|"model">,e:readonly J[]):void{if(d.provider!==undefined&&d.model!==undefined&&(d.provider!==c.provider||d.model!==c.model))requireRunnableProvider({provider:d.provider,id:d.model},e)
}
export function listModelsPayload(b:M[],c:Z,accounts:D,d:readonly J[],e:B={}):LM{const io=e.inUse??[]
return N<LM>("listModels",{m:b,p:c,ps:U,a:U.map(a=>[a,accounts(a)??null]),s:d,l:U.map(a=>[a,pl(a)]),q:e.query??null,r:e.provider??null,i:io,c:(e.customEndpoints??[]).filter(a=>e.provider===undefined||a.provider===e.provider),t:b.map(a=>e.hiddenModels?.(a.provider)?.has(a.id)===true&&!io.some(x=>x.provider===a.provider&&x.model===a.id))})
}
const E=(a:Q):y=>N<y>("agentAccountSetup",{a})

export{E as agentAccountSetup}

const F=(a:Z,b:St,c:readonly R[]|undefined):St=>N<St>("listedAccountId",{p:a,id:b,r:c??null})

export function requestedBackupModels(m:K|null,n:(choice:Pick<L,"provider"|"providerAccountId">)=>M[],o:D,p:L,q:readonly J[],r:K|null|undefined):K|null{if(m===null)return null
const items=m.order.map(b=>{const rows=o(b.provider),h=F(b.provider,b.providerAccountId??V,rows),miss=rows?!rows.some(a=>a.id===h):h!==V
return{provider:b.provider,model:b.model,providerAccountId:b.providerAccountId??null,reasoningEffort:b.reasoningEffort??null,providerLabel:pl(b.provider),rows:rows??null,models:miss?null:n({provider:b.provider,...(h===V?{}:{providerAccountId:h})})}
})
const t=N<{error?:St
failure?:Fail
result?:K|null}>("requestedBackupModels",{a:m.automatic,o:p,e:items,pv:r??null,d:V,s:q})
if(t.error)throw new l(W("error.provider.accountNotFound",{provider:t.error}))
if(t.failure)X(t.failure,q)
if("result"in t)return t.result??null
throw new Error(KS.unavailable)
}
const G=(a:M[],b?:Z):St=>N<St>("modelList",{m:a,s:b??null})

export{G as modelList}

const X=(e:Fail,s:readonly J[]):never=>{const p=e.params,k=e.key
if(e.error==="providerWithoutModels"&&e.provider)throw new l(w(e.provider,s))
if(k&&p&&isFK(k))throw new l(W(k,{model:p.model,provider:p.provider,models:p.models,effort:p.effort,efforts:p.efforts}))
throw new Error(KS.unavailable)
}

export function requestedToolModel(b:C,c:M[],_d:readonly J[]):M|null{const e=N<{index?:Nu
failure?:Fail}>("requestedToolModel",{r:b,m:c})
if(e.failure)X(e.failure,_d)
return c[e.index??0]??null
}
export function requireReasoningEffort(a:M,b:P):void{const r=N<{key?:St
params?:FP}>("reasoningCheck",{m:a,e:b}),k=r.key,p=r.params
if(k&&p&&isFK(k))throw new l(W(k,{model:p.model,provider:p.provider,models:p.models,effort:p.effort,efforts:p.efforts}))
}
export function agentReasoningEffort(b:Pick<Q,"provider"|"model"|"reasoningEffort">,c:M[]):{reasoningEffort?:P}{return N<Bo>("agentReasoningEffort",{p:b.provider,m:b.model,ms:c})?{reasoningEffort:b.reasoningEffort}:{}
}

export function requestedRuntime(b:Pick<Q,"provider"|"model"|"reasoningEffort"|"pendingRuntime">,c:C,d:M[],e:readonly J[]):RD{const h=N<{result?:RD
failure?:Fail}>("requestedRuntime",{a:b,r:c,m:d,s:e})
if(h.failure)X(h.failure,e)
return h.result??{}
}
