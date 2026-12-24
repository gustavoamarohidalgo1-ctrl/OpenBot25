// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{MarketplaceAppServer,TC as C,TS as S,TT as T,TD as D,TFL as FL}from"./mcp-tools-types";export type{ AgentMcpServers, MarketplaceAppServer }from"./mcp-tools-types";import{CallToolResultSchema}from"@modelcontextprotocol/sdk/types.js";import{INPUT_LIMITS as L}from"@openbot/contracts/input-limits";import*as n0 from"@openbot/contracts/ipc";import{sourceText as st}from"@openbot/i18n/source";import{isSecretName as sn,registerSecretValues as rv}from"@openbot/logging";import{Effect as Ef}from"effect";import{z}from"zod";import type{AgentClient}from"../agent-client";import type{McpToolCallResult}from"../mcp-probe";import{redactMcpSecrets}from"../mcp-redaction";import { nativeDocument as nd, requireNative as rn } from "../native-request";import type{DynamicToolResult}from"../protocol";import{bridgeValue}from"../rust-backend";import{toolDescriptions}from"../tool-descriptions";import{agentTools}from"./agent-catalog";import type{McpGateway,McpGatewayFailed}from"./mcp-gateway";import{profileToolErrorMessage}from"./profile-tools";import{type OpenBotToolResponse as Resp,openBotToolFailure as nf,openBotToolResult as ok}from"./routine-tools";import{ToolOperationFailed as TF,toolStep as ts}from"./tool-operation";
const br=<T,>(o:string,...a:unknown[]):T=>rn(nd<T>("json",JSON.stringify(bridgeValue({op:`mcpFlow.${o}`,a}))));
const r=toolDescriptions("mcpFields",{});const s=z.string().trim().min(1).max(L.mcpServerName).describe(r.serverName);const save=z.strictObject({name:s.describe(r.saveName),transport:z.enum(n0.MCP_TRANSPORTS).optional().describe(r.transport),url:z.string().trim().max(L.mcpUrl).optional().describe(r.url),command:z.string().trim().max(L.mcpCommand).optional().describe(r.command),args:z.array(z.string().max(L.mcpArgValue)).max(L.mcpArgs).optional().describe(r.args),workingDirectory:z.string().max(L.path).optional(),headers:z.array(z.strictObject({name:z.string().trim().min(1).max(L.mcpEnvName),value:z.string().max(L.mcpHeaderValue)})).max(L.mcpHeaders).optional().describe(r.headers),enabled:z.boolean().optional().describe(r.enabled)});const t=z.looseObject({headers:z.array(z.looseObject({name:z.string(),value:z.string()}))});const u=z.strictObject({name:s});const v=z.strictObject({name:s,enabled:z.boolean()});export const MCP_SERVER_TOOL_DEFINITIONS=agentTools("mcpServer",{list_mcp_servers:{},save_mcp_server:save.shape,test_mcp_server:u.shape,set_mcp_server_enabled:v.shape,remove_mcp_server:u.shape});export type McpServerToolName=(typeof MCP_SERVER_TOOL_DEFINITIONS)[number]["name"];const w:ReadonlySet<string>=new Set(MCP_SERVER_TOOL_DEFINITIONS.map(({name:a})=>a));export const isMcpServerTool=(a:string):a is McpServerToolName=>w.has(a);
export function mcpToolCallFallback(a:AgentClient,c:string|undefined){const d=c!==undefined&&a.toolCallRunsHiddenMcpTools?.(c)===true;return br<boolean>("toolCallFallback",a.provider,d);}
export const mcpFallbackRunsServer=(a:C,c:{access?:n0.AgentAccess;})=>br<boolean>("fallbackRuns",a.transport,c.access??null);
export const agentFallbackMcpServers=(a:readonly C[],c:ReadonlySet<string>,d:{access?:n0.AgentAccess;computerUse?:boolean;}):C[]=>br<number[]>("agentFallback",a.map(({id,name,transport})=>({id,name,transport})),[...c],{access:d.access??null,computerUse:d.computerUse??null}).map(i=>rn(a[i]));
export const findAgentMcpTool=(a:readonly C[],c:string)=>{const d=br<[number,string]|null>("findAgentMcpTool",a.map(x=>x.name),c);return d?{config:rn(a[d[0]]),tool:d[1]}:null;};
export function mcpToolCallResponse(c:McpToolCallResult):DynamicToolResult{const d=CallToolResultSchema.safeParse(c);if(!d.success)return{success:true,contentItems:[{type:"inputText",text:JSON.stringify(c)}]};return br<DynamicToolResult>("toolCallResponse",d.data);}
export function mcpServersFromGateway(d:McpGateway,e?:(c:C)=>Ef.Effect<void,unknown>,f:(agentId:string)=>C[]=()=>[],g:(mcpServerId:string,agentId:string)=>boolean=()=>true):S{const te=(a:unknown)=>new TF({cause:a});const h=Ef.mapError((a:McpGatewayFailed)=>te(a.cause));const i=(a:C)=>(e?.(a)??Ef.void).pipe(Ef.mapError(te));return{list:()=>d.list(),builtIn:()=>d.builtIn(),signIns:()=>d.signIns(),signInFailure:a=>d.signInFailure(a.url),accountConfig:a=>d.accountConfig(a),save:a=>d.save({config:a}).pipe(h),setEnabled:(a,b)=>d.setEnabled({mcpServerId:a,enabled:b}).pipe(h),remove:a=>d.remove({mcpServerId:a}).pipe(h),inspect:(a,b)=>i(a).pipe(Ef.andThen(d.inspect(a,b).pipe(h))),signInOffer:a=>d.signInOffer(a),redact:a=>d.redact(a),forAgent:f,allowsAgent:g,callTool:(a,b,c)=>i(a).pipe(Ef.andThen(d.callTool(a,b,c).pipe(h)))};}
const rf=Ef.fnUntraced(function*(a:S,mode:string,d:D,f:T["requestSignIn"],q?:T){
 let s:unknown=null,o:unknown=null;const sf=()=>({l:a.list(),b:a.builtIn(),s:a.signIns()});const base={...d,...sf(),s:d.si??a.signIns(),e:st("error.backend.mcpSignInAppNeeded")};
 for(;;){const r=br<FL>("flow",s,mode,base,o);s=r.s;const k=r.k;
 if(k==="z")return{b:rn(r.b)};if(k==="n")return null;
 if(k==="i")o=yield*a.inspect(rn(r.c),r.t===true?true:undefined);
 else if(k==="o")o=yield*a.signInOffer(rn(r.c));
 else if(k==="s"){yield*f(rn(r.c));o=sf();}
 else if(k==="f"){const x=a.signInFailure(rn(r.c));o=x===null?null:a.redact(x);}
 else if(k==="j")o=a.redact(rn(r.x));
 else if(k==="c")o=a.accountConfig(rn(r.c));
 else if(k==="k")o=yield*rn(q?.keysFromPerson)(rn(r.v));
 else if(k==="v"){yield*a.save(rn(r.c));o=sf();}
 else if(k==="e"){yield*a.setEnabled(rn(r.x),r.z===true);o=sf();}
 else if(k==="x"){yield*a.remove(rn(r.x));o=sf();}
 else if(k==="d"){yield*rn(q?.added)(rn(r.c));o=null;}
 else if(k==="r"){yield*rn(q?.removed)(rn(r.x));o=null;}
 else if(k==="a"){const t=st(r.q?"status.agent.mcpServerChange":"status.agent.mcpServerAdd",{name:rn(r.n),target:rn(r.g)});const x=a.redact(r.h?`${t} ${st("status.agent.mcpServerHeaders",{names:rn(r.h)})}`:t);if(!(yield*rn(q?.approve)(x,r.u??null)))return{f:nf(st("error.agent.mcpServerDeclined"))};o=null;}
 else if(k==="p"){if(!(yield*rn(q?.approve)(st(r.p==="e"?"status.agent.mcpServerEnable":r.p==="d"?"status.agent.mcpServerDisable":"status.agent.mcpServerRemove",{name:rn(r.n)}))))return{f:nf(st("error.agent.mcpServerDeclined"))};o=null;}
 else{if(r.m==="u")return yield*Ef.fail(new TF({cause:new Error(st(r.z?"error.agent.mcpServerBuiltIn":"error.agent.mcpServerUnknown",{name:rn(r.n)}))}));if(r.m==="n")return{f:nf(redactMcpSecrets(a.redact(st("error.agent.mcpServerNotSaved",{error:rn(r.x)})),rn(r.c)))};return{f:nf(r.m==="c"?rn(r.x):st(r.m==="h"?"error.agent.mcpServerHeadersNeedHttp":r.m==="p"?"error.agent.mcpServerHeadersNeedPerson":"error.agent.mcpServerKeysMove",{name:rn(r.n)}))};}}
 });
function F(a:S,c:Ef.Effect<Resp,TF>):Ef.Effect<Resp,TF>{const d=(e:unknown)=>Ef.succeed(nf(a.redact(profileToolErrorMessage(e))));return c.pipe(Ef.catch(e=>d(e.cause)),Ef.catchDefect(d));}
const G=Ef.fn("McpServerTools.handle")(function*(a:S,c:T){
 let g=c.arguments;
 if(c.tool==="save_mcp_server"){S0(g);g=yield*ts(()=>save.parse(g));}
 else if(c.tool==="set_mcp_server_enabled")g=yield*ts(()=>v.parse(g));
 else if(c.tool==="test_mcp_server"||c.tool==="remove_mcp_server")g=yield*ts(()=>u.parse(g));
 if(c.tool==="list_mcp_servers"){const l=a.list();return ok({servers:br<D[]>("listServers",l,a.builtIn(),a.signIns(),l.map(x=>a.allowsAgent(x.id,c.agentId)))});}
 const y=rn((yield*rf(a,"h",{t:c.tool,v:g},c.requestSignIn,c))??undefined);return y.f??ok(rn(y.b));
});
export const handleMcpServerTool=(a:S,c:T)=>F(a,G(a,c));
export const marketplaceAppStatus=(a:S,c:MarketplaceAppServer,f:T["requestSignIn"])=>F(a,Ef.fnUntraced(function*(){const y=rn((yield*rf(a,"m",{c:c.config,p:c.setupSteps},f))??undefined);return y.f??ok(rn(y.b));})());
export const searchSignIns=Ef.fn("McpServerTools.searchSignIns")(function*(a:S,e:readonly C[],f:T["requestSignIn"]){const g=a.signIns();const i=br<C[]>("searchStart",e,g);const j=yield*Ef.forEach(i,c=>rf(a,"s",{c,si:g},f),{concurrency:"unbounded"});return j.flatMap(x=>x?.b?[x.b]:[]);});
function S0(a:unknown):void{const c=t.safeParse(a);if(c.success)rv(c.data.headers.filter(({name:a})=>sn(a)).map(({value:a})=>a));}
