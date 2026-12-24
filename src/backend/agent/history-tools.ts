// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import type * as n0 from"@openbot/contracts/ipc"
import type{DynamicRecord as F}from"@openbot/contracts/runtime-values"
import{sourceText as Sx}from"@openbot/i18n/source"
import{redactSecrets as rs}from"@openbot/logging"
import{Effect as E}from"effect"
import{z}from"zod"
import type { AgentThreadRecord as AR, ThreadListPosition } from"../agent-threads/agent-thread-store"
import{type AgentHistorySelection as AS,HistoryReferenceUnavailable as HRU}from"../database/agent-history-queries"
import type{ProviderSession as PS}from"../database/provider-sessions-types"
import type{AgentToolRules}from"../agent-tools-rust-contract"
import { nativeAdapter, nativeLibrary, requireNative as R } from "../native-request";
import{rustLogic}from"../rust-logic"
import{N,Z,type ZO}from"../browser-tools"
import{agentTools as at}from"./agent-catalog"
import type{HistoryEntry as HE,HistoryToolOptions as HO}from"./history-tools-types"
import{openBotToolResult as G}from"./routine-tools"
import{ToolOperationFailed as TF,toolStep as ts}from"./tool-operation"

const rules=rustLogic<AgentToolRules>("agentToolRules")

const U="main"
export{U as MAIN_CHAT_TASK_ID}

const HS=N<{cursorRule:St
readBefore:St
invalidCursor:St
unavailable:"error.agent.historyUnavailable"
noCursorRule:St
searchNext:St}>("historyStrings")

const historyFormat = nativeLibrary("agent/history-format");
const W = (text: string, nowMs: number): string | null =>
  historyFormat.read("nullableText", {
    op: "windowBound",
    text,
    nowMs,
    timezoneOffset: new Date(`${text}T00:00`).getTimezoneOffset(),
  });

const _=8,$=8_000

type SA={taskId?:St
query?:St
after?:St
cursor?:St
limit?:Nu}

type RA={taskId?:St
messageId?:St
before?:St
offset?:Nu
limit?:Nu
includeWorkSteps?:Bo
workStepsOffset?:Nu}

const HP:Record<St,(v:unknown,a:unknown[])=>Bo>={afterBound:v=>typeof v==="string"&&W(v,Date.now())!==null}

const S0=N<{search:unknown
read:unknown}>("historySchemas")

const ajBase=Z<ZO<SA>>(S0.search,{},HP),af=ajBase.shape

const aj=ajBase.refine(a=>a.cursor===undefined||(ah(a.cursor)===null?a.query!==undefined:a.query===undefined&&a.taskId===undefined),{path:["cursor"],message:HS.cursorRule})

const ag=Z<ZO<RA>>(S0.read,{},HP).shape

const al=z.strictObject(ag,{error:a=>a.code==="unrecognized_keys"&&a.keys.includes("cursor")?`${HS.noCursorRule} ${HS.readBefore}`:undefined}).refine(a=>!(a.messageId&&a.before)&&(a.offset===undefined||Boolean(a.messageId))&&(a.workStepsOffset===undefined||Boolean(a.messageId&&a.includeWorkSteps)))

const P=<T>(s:z.ZodType,a:unknown):T=>JSON.parse(JSON.stringify(s.parse(a)))

const ah = (text: string): { after: string | null; last: ThreadListPosition | null } | null =>
  historyFormat.read("nullableRecord", { op: "decodeListCursor", text });

export const historyCursorThread = (cursor: unknown): string | null =>
  historyFormat.read("nullableText", { op: "historyCursorThread", cursor });
const { unknownReferenceMessageNative } = nativeAdapter("agent/history-unknown-reference").required;

function ao(a:"messageId"|"before",b:St){return new z.ZodError([{code:"custom",path:[a],input:b,message:unknownReferenceMessageNative(a)}])
}
const readContent = (message: n0.ConversationMessage | undefined): string =>
  historyFormat.read("text", { op: "readContent", present: true, message });

export const isHistoryBrowse = (tool: string, args: unknown): boolean =>
  tool === "history_search" &&
  (args === undefined || args === null || (typeof args === "object" && !("query" in args) && !("taskId" in args)));
const aq=at("history",{history_search:af,history_read:ag})
export{aq as HISTORY_TOOL_DEFINITIONS}

type HP2={s:F
op?:St
q?:AS
id?:St
v?:St[]
session?:PS
err?:St
input?:St
result?:{messages:HE[]
nextCursor:St|null
order:St
next?:St}}

export class HistoryTools{
readonly#a:HO

constructor(b:HO){this.#a=b
}
readonly threads=E.fn("HistoryTools.threads")(function*(this:HistoryTools,r:St,s:St,t:unknown){const u=P<SA>(aj,t??{})
if(u.query!==undefined||u.taskId!==undefined)throw new Error(Sx(HS.unavailable))
const v=u.cursor===undefined?null:ah(u.cursor),w=Date.now(),x=v?v.after:u.after===undefined?null:W(u.after,w),y=u.limit??8,A=this.#a.store,B=(b:St)=>this.#a.redact(rs(b)),C=(a:St,b:"user"|"assistant")=>A.database.readAgentHistory(r,a,{author:b,acrossResets:true,limit:1}).messages[0]?.message??null,D=(taskId:St,threadId:St,d:AR|null)=>{const e=C(threadId,"user"),f=C(threadId,"assistant")
return{taskId,threadId,title:d?B(d.title):"Main chat",record:d?{updatedAt:d.updatedAt,closedAt:d.closedAt??null,outcome:d.outcome??null,routineId:d.routineId??null,branch:d.branch??null}:null,user:e?{text:B(e.text),createdAt:e.createdAt}:null,assistant:f?{text:B(f.text),createdAt:f.createdAt}:null}
},m=u.cursor===undefined?A.list().find(a=>a.id===r)?.threadId??null:null,p=this.#a.recentThreads(r,x,y+1,v?.last??null)
return G(N("historyThreadsPayload",{n:w,z:Intl.DateTimeFormat().resolvedOptions().timeZone||"UTC",a:x,l:y,c:s,m:m?D(U,m,null):null,p:p.map(a=>D(a.taskId,a.threadId,a))}))
}).bind(this)

readonly call=(a:St,b:St,d:St,e:unknown)=>this.#c(a,b,d,e).pipe(E.map(G))

readonly searchAll=E.fn("HistoryTools.searchAll")(function*(this:HistoryTools,h:St,i:St,j:unknown){const k=P<SA>(aj,j)
if(k.query===undefined||k.taskId!==undefined||k.cursor!==undefined)throw new Error(Sx(HS.unavailable))
const l=k.after===undefined?null:W(k.after,Date.now()),m=k.limit??5,n=yield*ts(()=>this.#b(h,l,_)),q=rules("historySearchOrder",{currentThreadId:i,pageSize:_,threads:n.map(a=>({threadId:a.threadId,recent:a.record!==null}))}),o=q.order.map(a=>a===null?{taskId:null,threadId:i,record:null}:R(n[a]))
let st:{messages:HE[]
more:Bo
nextCursor?:St|null
next:St}={messages:[],more:q.more,next:HS.searchNext}
for(const g of o){if(st.messages.length===m){st.more=true
break}const b=g.threadId===i,d=this.#c(h,g.threadId,"history_search",{query:k.query,limit:m-st.messages.length,...(k.after===undefined?{}:{after:k.after})}),e=b?yield*d:yield*d.pipe(E.catch(()=>E.succeed(null)),E.catchDefect(()=>E.succeed(null)))
if(e===null)continue
const r=N<{state:typeof st
stop:Bo}>("historyMergeSearch",{s:st,p:e,c:b,t:g.taskId,l:$})
st=r.state
if(r.stop)break
}return G(N("historySearchFinalize",{...st}))
}).bind(this)

#b(c:St,d:St|null,e:Nu):Array<{taskId:St|null
threadId:St
record:AR|null}>{const f=this.#a.store.list().find(a=>a.id===c)?.threadId??null
return[...(f?[{taskId:U,threadId:f,record:null}]:[]),...this.#a.recentThreads(c,d,e,null).map(a=>({taskId:a.taskId,threadId:a.threadId,record:a}))]
}
readonly#c=E.fn("HistoryTools.page")(function*(this:HistoryTools,s:St,t:St,u:St,v:unknown){const w=u==="history_search"?yield*ts(()=>aj.parse(v)):null,x=w?null:yield*ts(()=>P<RA>(al,v)),after=w?.after===undefined?null:W(w.after,Date.now()),C=this.#a.store
let st=N<HP2>("historyPageStart",{a:s,t,u,g:w??x,b:after}),readFail:unknown
while(st.op){let e:F
if(st.op==="read"){const r=yield*E.result(C.database.readAgentHistoryAsync(s,t,R(st.q)))
e=r._tag==="Success"?{o:true,v:r.success}:{o:false,r:r.failure instanceof HRU}
if(r._tag==="Failure")readFail=r.failure
}else if(st.op==="sessions"){e={o:true,v:C.database.listProviderSessions(t)}}else if(st.op==="pageText"){e={o:true,v:yield*this.#a.pageText(R(st.id))}}else if(st.op==="redact"){e={o:true,vs:R(st.v).map(a=>this.#a.redact(rs(a)))}}else if(st.op==="captured"){const map=yield*this.#a.capturedSteps(R(st.session))
e={o:true,v:map?[...map]:null}}else if(st.op==="trace"){e={o:true,v:yield*ts(()=>C.database.readTurnTrace(t,R(st.id)))}}else{const b=yield*ts(()=>C.database.readAgentHistory(s,t,{messageId:R(st.id),outgoing:true,notices:true,acrossResets:true,activeUserMessages:true,limit:1}))
e={o:true,rs:b.resetMessageId,c:b.messages.length,cn:readContent(b.messages[0]?.message)}
}st=N<HP2>("historyPageStep",{s:st.s,...e})
}if(st.err==="cursor")return yield*new TF({cause:new Error("Invalid history cursor.")})
if(st.err==="messageId"||st.err==="before")return yield*new TF({cause:ao(st.err,st.input??"")})
if(st.err==="read")return yield*new TF({cause:readFail})
if(st.err)throw new Error(Sx("error.agent.historyUnavailable"))
return R(st.result)
}).bind(this)

}
