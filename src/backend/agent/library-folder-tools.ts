// biome-ignore-all format assist/source/organizeImports: compact token layout
type St=string
type Bo=boolean

import type{AgentLibraryFolders as A,AttachedLibraryFolder as B,LibraryFileStamp as C,LibraryFolderListing as D,OrganizedLibrary as F}from"./library-folder-tools-types"
export type{ AgentLibraryFolders, LibraryFileStamp }from"./library-folder-tools-types"

import*as n0 from"@openbot/contracts/ipc"

import type{DynamicRecord as G}from"@openbot/contracts/runtime-values"

import{Effect as E}from"effect"

import type{z}from"zod"



import type{MailboxStoredFile as MF}from"../mailbox-store"

import { nativeAdapter, requireNative as R } from "../native-request"; const O = nativeAdapter("library-folders-store");import{StoredStateFailure as S}from"../stored-state-effects"

import{N,Z,type ZO}from"../browser-tools"

const S0=N<{folder:unknown
list:unknown
organize:unknown}>("librarySchemas")

export const libraryFolderArgument=Z<z.ZodString>(S0.folder)

export const listLibraryFoldersToolSchema=Z<ZO<{folder?:St}>>(S0.list)

export const organizeLibraryToolSchema=Z<ZO<{action:"create"|"rename"|"move"|"delete"|"place"
folder?:St
name?:St
to?:St
files?:St[]}>>(S0.organize)

type OA=z.infer<typeof organizeLibraryToolSchema>

const LS=N<{unavailable:St}>("libraryStrings")

const fp = (path: St): St[] => {
const { names, error } = O.request<{ names?: St[]; error?: St }>("folderPathNames", { path, levelsLimit: n0.LIBRARY_FOLDER_LIMITS.levels, nameLimit: n0.LIBRARY_FOLDER_LIMITS.name })
if (error) throw new Error(error)
return R(names)
}

const rr = (c: unknown) => R(O.select("text", { op: "refusalReason", isError: c instanceof Error, hasCode: c instanceof Error && "code" in c, message: c instanceof Error ? c.message : null, fallback: "OpenBot could not save the Library folders." }))

export function placeInLibraryFolder(store:A|null,agentId:St,folder:St,fileIds:readonly St[]){const no=(reason:St):B=>({placed:false,reason})
if(!store)return E.succeed(no(LS.unavailable))
let names:St[]
try{names=fp(folder)}catch(e){return E.succeed(no(rr(e)))}const set=new Set(fileIds)
return store.placeInPath(agentId,names,fileIds,{agentIds:{has:id=>id===agentId},fileAgent:id=>set.has(id)?agentId:undefined}).pipe(E.map(p=>({path:p.path.map(f=>f.name).join("/"),created:p.created})),E.catch(f=>E.succeed(no(rr(f.cause)))),E.catchDefect(d=>E.succeed(no(rr(d)))))
}
export function listLibraryFolders(snapshot:Pick<n0.LibraryFoldersSnapshot,"folders"|"placement">,storedFiles:readonly MF[],fileAgents:ReadonlyMap<St,St|null>,fileWorkflows:ReadonlyMap<St,n0.StoredFileWorkflow>,agentId:St,folder?:St){const listing=N<D&{error?:St}>("libraryList",{a:agentId,f:folder??null,d:snapshot.folders,p:snapshot.placement,s:storedFiles.map(s=>({id:s.attachment.id,name:s.attachment.name,path:s.path})),fa:[...fileAgents],fw:[...fileWorkflows],l:200})
if(listing.error)throw new Error(listing.error)
return listing
}
type OS={s:G
op?:St
stamps?:C[]
action?:n0.LibraryFolderAction
names?:St[]
fileIds?:St[]
result?:F
error?:St
fail?:Bo}

export function organizeLibrary(libraryFolders:A,agentId:St,args:OA,storedFiles:readonly MF[]){return E.gen(function*(){const sn=libraryFolders.getSnapshot()
let st=N<OS>("libraryOrganizeStart",{a:agentId,g:args,d:sn.folders,p:sn.placement,s:storedFiles.map(f=>({id:f.attachment.id,createdAt:f.createdAt})),l:n0.LIBRARY_FOLDER_LIMITS.levels,n:n0.LIBRARY_FOLDER_LIMITS.name})
let fm:ReadonlyMap<St,St|null>|null=null,last:S|null=null
while(st.op){const ctx:n0.LibraryFolderContext={agentIds:{has:id=>id===agentId},fileAgent:fm?(id)=>fm?.get(id):()=>undefined}
let ok=true,v:unknown=null
if(st.op==="fileAgents"){const r=yield*E.result(libraryFolders.fileAgents(st.stamps??[]))
if(r._tag==="Success"){fm=new Map(r.success)
v=[...fm]}else{ok=false
last=r.failure}}else if(st.op==="fileWorkflows"){const r=yield*E.result(libraryFolders.fileWorkflows(st.stamps??[]))
if(r._tag==="Success")v=[...r.success.keys()]
else{ok=false
last=r.failure}}else if(st.op==="mutate"){const r=yield*E.result(libraryFolders.mutate(R(st.action),ctx))
if(r._tag==="Success")v={folders:r.success.folders}
else{ok=false
last=r.failure}}else{const r=yield*E.result(libraryFolders.placeInPath(agentId,st.names??[],st.fileIds??[],ctx))
if(r._tag==="Success")v=r.success
else{ok=false
last=r.failure}}st=N<OS>("libraryOrganizeStep",{s:st.s,o:ok,v,m:last instanceof Error?last.message:String(last??"")})
if(st.fail&&last)return yield*E.fail(last)}if(st.error)throw new Error(st.error)
return R(st.result)}).pipe(E.mapError(safeFailure))
}
const safeFailure=(f:S):S=>new S({cause:new Error(rr(f.cause))})

export function libraryFileAgents(libraryFolders:A,storedFiles:readonly MF[]){const stamped=storedFiles.flatMap(f=>f.createdAt===null?[]:[{id:f.attachment.id,storedAt:f.createdAt}])
return libraryFolders.fileAgents(stamped).pipe(E.mapError(safeFailure))
}
export function libraryFileWorkflows(libraryFolders:A,storedFiles:readonly MF[]){const g=storedFiles.flatMap(f=>f.source==="generated"&&f.agentId===null?[{id:f.attachment.id,storedAt:null}]:[])
if(g.length===0)return E.succeed(new Map<St,n0.StoredFileWorkflow>())
return libraryFolders.fileWorkflows(g).pipe(E.mapError(safeFailure))
}
