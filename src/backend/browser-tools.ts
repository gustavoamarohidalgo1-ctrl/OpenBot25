// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import type{BrowserToolArguments as B}from"./browser-tools-types"
export type{BrowserToolArguments}from"./browser-tools-types"
import type{BrowserTarget as E}from"@openbot/contracts/ipc"
import{isNearRecipient as F,isNearRuleDomain as G}from"@openbot/contracts/ipc"
import{type DynamicRecord as H,isDynamicRecord as I}from"@openbot/contracts/runtime-values"
import{z}from"zod"
import{nativeInlineAdapter}from"./native-request";import{bridgeValue as L}from"./rust-backend"
const native=nativeInlineAdapter("browser-step","openbot_native_browser_step_v1")
import{repairBrowserStep as Q,repairBrowserToolInput as R}from"./browser-tool-input"
import{advertisedTools as W,toolDescriptions as Y}from"./tool-descriptions"
const g="openbot_browser"
export{g as OPENBOT_BROWSER_NAMESPACE}
export const N=<T>(a:St,b:H={}):T=>JSON.parse(JSON.stringify(L({op:`agentToolsLogic.${a}`,...b})))
const DBS=N<{namespace:St
description:St
invalid:St}>("browserStrings")
type BPred=(v:unknown,a:unknown[])=>Bo
const BP:Record<St,BPred>={notBlank:v=>typeof v==="string"&&v.trim().length>0,httpsUrl:v=>typeof v==="string"&&URL.canParse(v)&&new URL(v).protocol==="https:",nearDomain:G,nearRecipient:F,expiryExclusive:v=>{if(!I(v))return false
const{expiry:e,expMonth:m,expYear:y}=v
return!(e&&(m||y))
},uniqueRefs:v=>Array.isArray(v)&&new Set(v.map(f=>I(f)?f.ref:null)).size===v.length,fillFieldsBytes:(v,a)=>Array.isArray(v)&&v.reduce((b,f)=>b+new TextEncoder().encode(I(f)&&typeof f.text==="string"?f.text:"").byteLength,0)<=Number(a[0])}
export type ZO<T>=z.ZodType<T>&{shape:z.ZodRawShape}
export function Z<T extends z.ZodType=z.ZodType>(q:unknown,D?:Record<St,St>,P?:Record<St,BPred>,X?:Record<St,z.ZodType>):T

export function Z(q:unknown,D:Record<St,St>={},P:Record<St,BPred>={},X:Record<St,z.ZodType>={}):z.ZodType{if(q!==null&&typeof q==="object"&&!Array.isArray(q))return z.object(Object.fromEntries(Object.entries(q).map(([n,v])=>[n,Z(v,D,P,X)])));const a=Array.isArray(q)?[...q]:[q]
const k=a.shift()
let s:z.ZodType
if(k==="s")s=z.string()
else if(k==="n")s=z.number()
else if(k==="b")s=z.boolean()
else if(k==="l")s=z.literal(a.shift())
else if(k==="e")s=z.enum(a.shift())
else if(k==="a")s=z.array(Z(a.shift(),D,P,X))
else if(k==="o"||k==="S"){const shape=Object.fromEntries(Object.entries(a.shift()).map(([n,v])=>[n,Z(v,D,P,X)]))
s=k==="S"?z.strictObject(shape):z.object(shape)
}else if(k==="u"){const opts=a.shift()
s=z.union(opts.map((x:unknown)=>Z(x,D,P,X)))
}else if(k==="d"){const key=a.shift()
const opts=a.shift()
s=z.discriminatedUnion(key,opts.map((x:unknown)=>Z(x,D,P,X)))
}else{const x=X[String(a.shift())]
if(!x)throw new Error(DBS.invalid)
s=x
}for(const o of a){const[t,...v]=Array.isArray(o)?o:[o]
if(t==="opt")s=s.optional()
else if(t==="null")s=s.nullable()
else if(t==="desc")s=s.describe(D[String(v[0])]??"")
else if(t==="def")s=s.default(v[0])
else if(t==="eopt")s=s.exactOptional()
else if(t==="ref"){const f=P[String(v[0])]
if(!f)throw new Error(DBS.invalid)
s=s.refine((x:unknown)=>f(x,Array.isArray(v[1])?v[1]:[]),v[2]??undefined)
}else if(t==="min"||t==="max"){const n=Number(v[0]),m=t==="min"
if(s instanceof z.ZodString)s=m?s.min(n):s.max(n)
else if(s instanceof z.ZodNumber)s=m?s.min(n):s.max(n)
else if(s instanceof z.ZodArray)s=m?s.min(n):s.max(n)
}else if(t==="int"&&s instanceof z.ZodNumber)s=s.int()
else if(t==="nonneg"&&s instanceof z.ZodNumber)s=s.nonnegative()
else if(t==="pos"&&s instanceof z.ZodNumber)s=s.positive()
else if(t==="trim"&&s instanceof z.ZodString)s=s.trim()
else if(t==="re"&&s instanceof z.ZodString)s=s.regex(new RegExp(String(v[0]),String(v[1]??"")),v[2]??undefined)
}return s
}const fieldText=Y("browserFields",{})
const S0=N<{target:unknown
tools:{name:St
spec:unknown}[]}>("browserSchemas")
const browserDescriptions:Record<St,St>=Y("browser",{})
function browserTool(c:St,schema:z.ZodObject<z.ZodRawShape>){return{name:c,description:browserDescriptions[c]??"",shape:schema.shape,schema,parse(a:unknown){const b=schema.safeParse(a)
if(!b.success)throw new Error(`${DBS.invalid}${z.prettifyError(b.error)}`)
return{tool:c,args:b.data}}}}
export const BROWSER_TOOL_DEFINITIONS=S0.tools.map(t=>browserTool(t.name,Z<z.ZodObject<z.ZodRawShape>>(t.spec,fieldText,BP)))
type Mods=("Alt"|"Control"|"Meta"|"Shift")[]
type T=E
type Tab={tabId:St}
type A={timeoutMs?:Nu}
type S={snapshot?:Bo}
type C={fullName?:St
address?:St
address2?:St
city?:St
region?:St
postalCode?:St
country?:St
phone?:St
email?:St}
type U=Tab&A
type V=U&S
type B0={ref?:St
text?:St
submit?:Bo
key?:St
deltaY?:Nu}
type BAct=B0&({type:"click"|"type"
ref:St}|{type:"key"
key:St}|{type:"scroll"
deltaY:Nu}|{type:"back"|"forward"|"reload"})
interface Bt{open:{url:St
browser?:"chrome"}
list_tabs:H
status:H
list_vault_items:H
snapshot:Tab&{image?:"auto"|"always"|"never"
full?:Bo}
submit_secret:Tab&{method:"password"|"otp"|"authenticator"
targets:T[]
digits:Nu
submission:"click"|"enter"|"on_input"
submitTarget?:T
loginId?:St
username?:St}
list_logins:Tab
save_vault_item:C&{kind:"contact"|"login"|"card"
id?:St
label?:St
website?:St
username?:St
password?:St
twoStepKey?:St
nameOnCard?:St
expMonth?:Nu
expYear?:Nu
billingContactId?:St|null}
request_vault_item:C&{kind:"login"|"card"|"contact"
title:St
label?:St
website?:St
username?:St
nameOnCard?:St
expMonth?:Nu
expYear?:Nu}
delete_vault_item:{id:St}
fill_card:U&{cardId:St
targets:{number:T
securityCode?:T
expiry?:T
expMonth?:T
expYear?:T
nameOnCard?:T}}
request_link_payment:{amount:Nu
currency?:St
merchantName:St
merchantUrl:St
context:St}
request_near_payment:{domain:St
recipient:St
asset:St
amount:St
reason:St}
request_takeover:Tab&{reason?:"sign-in-blocked"}
navigate:U&{url?:St
direction?:"back"|"forward"|"reload"}
click:V&{target:T
button?:"left"|"middle"|"right"
clickCount?:Nu
modifiers?:Mods}
type:V&{target?:T
text:St
mode?:"replace"|"append"
submit?:Bo}
fill_fields:Tab&{revision:Nu
fields:{ref:St
text:St}[]
timeoutMs?:Nu}
press:V&{key:St
target?:T}
hover:V&{target:T}
scroll:V&{target?:T
deltaX?:Nu
deltaY?:Nu}
select_option:V&{target:T
values:St[]}
set_checked:V&{target:T
checked:Bo}
drag:V&{source:T
target:T}
upload_files:V&{target:T
paths:St[]}
wait_for:U&{target?:T
text?:St
url?:St
state?:"load"|"domcontentloaded"|"dom-quiet"}
evaluate:U&{expression:St
awaitPromise?:Bo}
set_environment:Tab&{preset?:"fill"|"desktop"|"tablet"|"mobile"|"custom"
width?:Nu
height?:Nu
deviceScaleFactor?:Nu
colorScheme?:"light"|"dark"|"system"
reducedMotion?:Bo}
recording_start:Tab
recording_stop:Tab
act:Tab&{revision:Nu
action:BAct}
screenshot:Tab&{ref?:St
save?:Bo}
run_script:Tab&{script:St
finalSnapshot?:Bo
timeoutMs?:Nu}
handle_dialog:Tab&{dialogId:St
accept:Bo}
close_tab:Tab
}export type BrowserToolCall={[K in keyof Bt]:{tool:K
args:Bt[K]}}[keyof Bt]
type StepKeys="navigate"|"click"|"type"|"press"|"hover"|"scroll"|"select_option"|"set_checked"|"wait_for"|"evaluate"
export type BrowserStep=({[K in StepKeys]:{action:K}&Omit<Bt[K],"tabId"|"snapshot">}[StepKeys])|{action:"snapshot"}|{action:"sleep"
ms:Nu}
const q=[{type:"namespace"as const,name:g,description:DBS.description,tools:W(BROWSER_TOOL_DEFINITIONS)}]
export{q as BROWSER_DYNAMIC_TOOLS}
export const BROWSER_SCRIPT_MAX_STEPS=200
export const BROWSER_SCRIPT_MAX_SLEEP_MS=25_000
export const BROWSER_SCRIPT_DEFAULT_TIMEOUT_MS=60_000
export const BROWSER_SCRIPT_EVALUATE_MAX_BYTES=1024*1024
function refuse(tool:unknown,args:unknown):never{BROWSER_TOOL_DEFINITIONS.find(t=>t.name===tool)?.parse(args)
throw new Error(`${DBS.invalid}${String(tool)}`)
}export function parseBrowserStep(a:unknown){const b=I(a)?Q(a):{}
const c=native({op:"parseStep",step:b})?.value
const{action:d,...e}=b
return c?JSON.parse(JSON.stringify(c)):refuse(d,{...e,tabId:"tab"})
}export function parseBrowserToolCall(a:St,b:unknown):BrowserToolCall{const c=R(a,b).value
const d=native.api.parseBrowserToolCallNative(a,c)??refuse(a,c)
return JSON.parse(JSON.stringify({tool:a,args:d}))
}export function parseBrowserToolArguments(tool:"upload_files",value:unknown):B<"upload_files">
export function parseBrowserToolArguments(tool:St,value:unknown):BrowserToolCall["args"]
export function parseBrowserToolArguments(a:St,b:unknown):BrowserToolCall["args"]{return parseBrowserToolCall(a,b).args
}
