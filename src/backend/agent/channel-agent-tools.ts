// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import type{ChannelAgentToolDependencies as F}from"./channel-agent-tools-types"

import*as G from"@openbot/contracts/ipc"

import{sourceText as Sx}from"@openbot/i18n/source"

import{Effect as E}from"effect"

import type{AgentToolRules}from"../agent-tools-rust-contract"

import { nativeAdapter, requireNative as R } from "../native-request";import type{DynamicToolCallParams as DP}from"../protocol"

import{N,Z,type ZO}from"../browser-tools"

import{rustLogic}from"../rust-logic"

import{toolDescriptions as td}from"../tool-descriptions"

import{loadAvatarFile as la}from"./avatar-file"

import{profileToolErrorMessage as pm,profileToolText}from"./profile-tools"

import{openBotToolResult as ok}from"./routine-tools"

import{toolCallIdempotencyKey as ik}from"./tool-call-idempotency"

import{ToolOperationFailed as TF,toToolOperationFailed as tof}from"./tool-operation"

import{unknownAgentMessage as um}from"./unknown-agent"

const rules=rustLogic<AgentToolRules>("agentToolRules")

const B:ReadonlySet<St>=new Set(["create_channel","update_channel"])

export{B as CHANNEL_AGENT_TOOL_NAMES}

const CS=N<{missing:St
sameChannel:St
leadMember:St
callingGone:St
needsLocalPerson:St
archiveRunning:"error.backend.channelArchiveRunning"
nativeUnavailable:St}>("channelStrings")

const P=(n:St)=>(v:unknown)=>N<Bo>("channelRef",{n,v})

const CP:Record<St,(v:unknown,a:unknown[])=>Bo>={uniqueMembers:P("uniqueMembers"),avatarHue:P("avatarHue"),notBothIconImage:P("notBothIconImage"),updateIconImage:P("updateIconImage"),anyChannelChange:P("anyChannelChange")}

type Icon={name:G.ChannelIconName
hue:Nu}

type CA={name:St
title?:St
instructions?:St
memberAgentIds:St[]
leadAgentId?:St
isolated?:Bo
icon?:Icon
imagePath?:St}

type UA={channelId:St
name?:St
title?:St
instructions?:St
addMemberAgentIds?:St[]
removeMemberAgentIds?:St[]
leadAgentId?:St|null
isolated?:Bo
icon?:Icon|null
imagePath?:St|null
archived?:Bo}

const E0=td("channelFields",{hues:G.AVATAR_HUES.join(", ")})

const S0=N<{list:unknown
create:unknown
update:unknown}>("channelSchemas")

export const listChannelsToolSchema=Z<ZO<{archived?:Bo}>>(S0.list,E0,CP)

export const createChannelToolSchema=Z<ZO<CA>>(S0.create,E0,CP)

export const updateChannelToolSchema=Z<ZO<UA>>(S0.update,E0,CP)

const H=Object.keys(createChannelToolSchema.shape),I=Object.keys(updateChannelToolSchema.shape),J=["name","hue"]

const KE=(b:St,c:unknown):St=>pm(c,a=>profileToolText("channelUnsupportedText",{tool:b,path:a,createFields:H,updateFields:I,iconFields:J}))

export{KE as channelAgentToolErrorMessage}

function D(b:CA,c:readonly G.AgentSummary[]):G.ChannelDraft{const d=N<{error?:St
missing?:St
draft?:G.ChannelDraft}>("channelCreateDraft",{a:b,g:c})
if(d.missing)throw new Error(um(d.missing,c))
if(d.error)throw new Error(CS.leadMember)
return R(d.draft)
}
function Q(f:G.Channel|null,g:UA,h:readonly G.AgentSummary[]):G.ChannelDraft{if(!f)throw new Error(CS.nativeUnavailable)
const e=N<{missing?:St
error?:St
draft?:G.ChannelDraft}>("channelUpdateDraft",{c:f,a:g,g:h})
if(e.missing)throw new Error(um(e.missing,h))
if(e.error)throw new Error(e.error)
return R(e.draft)
}
const CI=(a:DP):St=>nativeAdapter("agent/channel-agent-tools").required.createdChannelIdNative(ik(a))

const V=(a:G.Channel,b:readonly G.AgentSummary[])=>N<unknown>("channelResult",{c:a,g:b})

const T=E.fn("ChannelAgentTool.handle")(function*(e:DP,f:St,g:F){const{channels:h,listAgents:i,decodeAvatar:j,taskChannelId:k}=g
const l=i()
const m=l.find(a=>a.id===f)
if(!m)throw new Error(CS.callingGone)
const n=ik(e)
const o=(a:St|null|undefined)=>a===undefined||a===null?E.succeed(a):la(a,m.workspacePath,j).pipe(tof)
const p=(a:G.Channel)=>a.imageUrl?h.setImage(a.id,null):E.succeed(a)
if(e.tool==="create_channel"){const a=createChannelToolSchema.parse(e.arguments,{reportInput:true})
const b=yield*o(a.imagePath)
const c=CI(e)
let d=yield*h.agentSave({channelId:c,operationId:n,agentId:f,create:true},()=>D(a,l))
if(b)d=yield*h.setImage(c,b).pipe(E.mapError(()=>new TF({cause:new Error(N<St>("channelPictureError",{i:c}))})))
return ok({status:"created",channel:V(d,l)})
}const q=updateChannelToolSchema.parse(e.arguments,{reportInput:true})
const{channelId:r,archived:s,imagePath:t,...u}=q
if(r===k)throw new Error(CS.sameChannel)
const v=yield*o(t)
if(!h.store.exists(r))throw new Error(CS.missing)
const w=h.agentActor(f)
const y=h.store.get(r)
const x=rules("channelUpdatePlan",{archived:s??null,isArchived:y.archived,hasRunningTask:s===true&&!y.archived&&h.store.tasks(r).some(a=>a.state==="running"),editedFields:Object.entries(u).flatMap(([a,b])=>b===undefined?[]:[a]),image:v?"set":v===null?"clear":"keep",setsIcon:q.icon!==undefined&&q.icon!==null})
if(x.blockedByRunningTask)throw new Error(Sx(CS.archiveRunning))
if(x.restore){if(x.checkBeforeRestore)Q(y,q,l)
yield*h.command({type:"restore",operationId:`${n}:restore`,channelId:r},w)
}let A=x.save?yield*h.agentSave({channelId:r,operationId:n,agentId:f,create:false},a=>Q(a,q,l)):h.store.get(r)
if(x.picture==="set"&&v)A=yield*h.setImage(r,v)
else if(x.picture==="clear")A=yield*p(A)
if(x.archive&&!A.archived)A=yield*h.command({type:"archive",operationId:`${n}:archive`,channelId:r},w)
return ok({status:"updated",channel:V(A,l)})
})
export{T as handleChannelAgentTool}

export const CHANNEL_AGENT_TOOL_NEEDS_LOCAL_PERSON=CS.needsLocalPerson

