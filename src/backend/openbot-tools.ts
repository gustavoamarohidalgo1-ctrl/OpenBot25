// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Nu=number
type Bo=boolean

import*as n0 from"@openbot/contracts/chat-visual"
import type{DynamicRecord as n}from"@openbot/contracts/runtime-values"
import{CONNECTOR_IDS as p}from"@openbot/contracts/ipc"
import{isUiBlockId as B,type UiConfirmBlock as C}from"@openbot/contracts/ui-blocks"
import type{z}from"zod"
import pluginCatalog from"../../resources/plugin-catalog/catalog.json"
import{addAgentFoldersToolSchema as D}from"./agent/agent-folders-tool"
import{interruptAgentToolSchema as E}from"./agent/agent-interrupt-tool"
import{setBrowserProfileToolSchema as F}from"./agent/browser-profile-tool"
import{createChannelToolSchema as G,listChannelsToolSchema as H,updateChannelToolSchema as I}from"./agent/channel-agent-tools"
import{setCommitCoAuthorToolSchema as J}from"./agent/commit-co-author-tool"
import{CREDIT_MEDIA_TOOL_DEFINITIONS as AB}from"./agent/credit-media-tools"
import{CRM_TOOL_DEFINITIONS as AC}from"./agent/crm-tool"
import{dashboardToolSchema as K}from"./agent/dashboard-tools"
import{DATA_TOOL_DEFINITIONS as AD}from"./agent/data-tools"
import{deleteAgentToolSchema as L}from"./agent/delete-agent-tool"
import{HISTORY_TOOL_DEFINITIONS as AE}from"./agent/history-tools"
import{readImageToolShape as M}from"./agent/image-reader"
import*as n2 from"./agent/library-folder-tools"
import{MCP_SERVER_TOOL_DEFINITIONS as AF}from"./agent/mcp-tools"
import{MEMORY_RECALL_TOOL_DEFINITIONS as AG}from"./agent/memory-tool-inputs"
import*as n3 from"./agent/profile-tools"
import{ROUTINE_NO_UPDATE_TOOL as O}from"./agent/routine-quiet-runs"
import{captureScreenToolShape as P}from"./agent/screen-capture"
import*as n4 from"./agent/sidebar-tools"
import{LOCAL_SKILL_TOOL_DEFINITIONS as AH}from"./agent/skill-tools"
import{readVideoToolShape as R}from"./agent/video-reader"
import*as n5 from"./agent-tasks/agent-tasks"
import*as n6 from"./agent-waits/agent-waits"
import{CHANNEL_TOOL_DEFINITIONS as AI}from"./channel-tools"
import{MESSAGING_TOOL_DEFINITIONS as AJ}from"./messaging/messaging-tools"
import type{OpenBotToolDefinition as S}from"./openbot-tools-types"
import{ROUTINE_FLOW_TOOL_DEFINITIONS as AK}from"./routine-flows/routine-flow-tools"
import*as U from"./routine-tool-schema"
import{N,Z,type ZO}from"./browser-tools"
import{advertisedTools as V,catalogTools as W,toolDescriptions as l}from"./tool-descriptions"
import{WORKFLOW_ANSWER_TOOL_DEFINITION as m,WORKFLOW_TOOL_DEFINITIONS as AL}from"./workflows/workflow-tools"
const b=240
const c=1_600
const d=728
export{d as CHAT_VISUAL_PREVIEW_DEFAULT_WIDTH}
const e=l("openbotFields",{minHeight:String(n0.CHAT_VISUAL_MIN_HEIGHT),maxHeight:String(n0.CHAT_VISUAL_MAX_HEIGHT),minWidth:String(b),maxWidth:String(c),defaultWidth:String(d),instructionRule:U.ROUTINE_INSTRUCTION_RULE})
const OBS=N<{namespace:St}>("openbotStrings")
const OP:Record<St,(v:unknown,a:unknown[])=>Bo>={uiBlockId:B}
const X={a:n2.libraryFolderArgument,b:U.routineInstructionZodSchema,c:U.routineScheduleZodSchema,d:U.routineLimitPolicyZodSchema,e:U.routineMissedPolicyZodSchema,f:U.routineRunPlaceZodSchema,g:U.routineCheckScriptZodSchema,h:U.webhookEventTypeZodSchema,i:U.webhookFiltersZodSchema,j:U.routineMissedPolicyUpdateZodSchema,k:U.routineCheckScriptUpdateZodSchema}
const S0=N<{catalog:n}&n>("openbotSchemas")
const Q=<T>(q:unknown)=>Z<ZO<T>>(q,e,OP,X),Y=(s:{shape:z.ZodRawShape})=>s.shape

const f=Z<ZO<{html:St
title:St
height?:Nu}>&{shape:z.ZodRawShape&{height:z.ZodType}}>(S0.htmlRender,e,OP,X)
export{f as htmlRenderToolSchema}
const h=Q<{html:St
title:St
bubbles?:{yours?:St
agents?:St}}>(S0.setBackdrop)
export{h as setBackdropToolSchema}
const i=Q<{html:St
width?:Nu
appearance?:"dark"|"light"}>(S0.htmlPreview)
export{i as htmlPreviewToolSchema}
const o=Q<{reason:St}>(S0.routineFailure)
export{o as routineReportFailureToolSchema}
export const ACKNOWLEDGE_REQUEST_ACTIONS={start:"start",alternative:"alternative",cancel:"cancel"}as const
const q=Q<{message:St
steps:{label:St
step:St}[]
startLabel:St
cancelLabel:St
alternativeLabel?:St}>(S0.acknowledge)
export{q as acknowledgeRequestToolSchema}
const r=Q<{blockId?:St
block:C}>(S0.askUi)
export{r as askUiToolSchema}
const t=Q<{name:St
title:St
placeholder?:St
submit?:St}>(S0.requestApiKey)
export{t as requestApiKeyToolSchema}
const u=Q<{name:St}>(S0.removeApiKey)
export{u as removeApiKeyToolSchema}
const v=Q<{reason:St}>(S0.requestLocation)
export{v as requestLocationToolSchema}
const w=Q<{name:St
key:St
notes?:St}>(S0.saveApiKey)
export{w as saveApiKeyToolSchema}
const x=Q<{query:St}>(S0.webSearch)
export{x as webSearchToolSchema}
const y=Q<{name:St}>(S0.serverInstallCommand)
export{y as serverInstallCommandToolSchema}
const A=Q<{channelId:St
text:St
recipientAgentIds?:St[]
paths?:St[]}>(S0.sendToChannel)
export{A as sendToChannelToolSchema}
export const MARKETPLACE_APP_IDS:readonly St[]=[...pluginCatalog.plugins.map(a=>a.slug),...p]
const built:Record<St,z.ZodRawShape>={...Object.fromEntries(Object.entries(S0.catalog).map(([k,v])=>[k,Q<unknown>(v).shape])),html_render:Y(f),html_preview:Y(i),set_backdrop:Y(h),ask_ui:Y(r),request_api_key:Y(t),request_location:Y(v),save_api_key:Y(w),remove_api_key:Y(u),acknowledge_request:Y(q),routine_report_failure:Y(o),web_search:Y(x),create_server_install_command:Y(y),send_to_channel:Y(A)}
const EX:Record<St,z.ZodRawShape>={list_library_folders:Y(n2.listLibraryFoldersToolSchema),organize_library:Y(n2.organizeLibraryToolSchema),dashboard:Y(K),capture_screen:P,read_video:R,read_image:M,create_section:Y(n4.createSectionToolSchema),rename_section:Y(n4.renameSectionToolSchema),delete_section:Y(n4.deleteSectionToolSchema),assign_agent_section:Y(n4.assignAgentSectionToolSchema),list_channels:Y(H),create_channel:Y(G),update_channel:Y(I),list_models:Y(n3.listModelsToolSchema),interrupt_agent:Y(E),read_agent:Y(n3.readAgentToolSchema),create_agent:Y(n3.createAgentToolSchema),update_profile:Y(n3.updateProfileToolSchema),update_agents:Y(n3.updateAgentsToolSchema),set_browser_profile:Y(F),add_agent_folders:Y(D),set_commit_co_author:Y(J),delete_agent:Y(L),[O]:{},[n6.AWAIT_EVENT_TOOL]:Y(n6.awaitEventToolSchema),[n6.CLOSE_WAIT_TOOL]:Y(n6.closeWaitToolSchema),[n6.LIST_WAITS_TOOL]:Y(n6.listWaitsToolSchema),[n5.START_TASK_TOOL]:Y(n5.startTaskToolSchema),[n5.MESSAGE_TASK_TOOL]:Y(n5.messageTaskToolSchema),[n5.CLOSE_TASK_TOOL]:Y(n5.closeTaskToolSchema)}
export const OPENBOT_TOOL_DEFINITIONS:readonly S[]=[...AI,...AJ,...AE,...AD,...AH,...AK,...AL,m,...AC,...AB,...AF,...W("openbot",Object.assign(Object.create(null),built,EX),{contextLimit:String(n0.CHAT_VISUAL_CONTEXT_LIMIT)}),...AG,...W("conversation",Object.assign(Object.create(null),built),{memoryLimit:"500"})]
export const OPENBOT_DYNAMIC_TOOLS={type:"namespace",name:"openbot",description:OBS.namespace,tools:V(OPENBOT_TOOL_DEFINITIONS)}as const

