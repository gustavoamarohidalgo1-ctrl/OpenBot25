// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{ScanAcpAgentsOptions}from"./acp-agent-scan-types";import{homedir}from"node:os";import { ACP_AGENT_PRESETS, type AcpAgentPreset, AGENT_PROVIDERS, type DetectedAcpAgent } from "@openbot/contracts/ipc";import{Effect}from"effect";import{resolveAgentCommand}from"./acp-agent-command";import { nativeAdapter, nativeInlineAdapter } from "./native-request";
const { expandHomePathNative } = nativeAdapter("mcp-shapes").required;
const agentScan = nativeInlineAdapter("acp-agent-scan", "openbot_native_acp_agent_scan_v1");
const n=10_000;const o=4;const p=Effect.fn("AcpAgents.scan")(function*(d:ScanAcpAgentsOptions){const e=d.presets??ACP_AGENT_PRESETS;const f=d.platform??process.platform;const g=d.home??homedir();const h=d.resolve??resolveAgentCommand;const i=d.folders.map((folder) => expandHomePathNative(folder, g, f === "win32"));const j=(a:string)=>agentScan.required.scanCommandNamesNative(a, f === "win32");const k=Effect.fn("AcpAgents.lookup")((a:string,b?:readonly string[])=>h(a,{platform:f,home:g,...(b?{searchPath:b}:{})}).pipe(Effect.catch(()=>Effect.succeed(null))));const l=Effect.fn("AcpAgents.find")(function*(c:AcpAgentPreset){if(i.length>0)for(const b of j(c.command)){const a=yield*k(b,i);if(a)return a;}return yield*k(c.command);});const m=yield*Effect.forEach(e,l,{concurrency:o}).pipe(Effect.timeoutOrElse({duration:d.timeoutMs??n,orElse:()=>Effect.succeed(e.map(()=>null))}));return agentScan.request<{ rows: DetectedAcpAgent[] }>("scanRows", {
    presets: e.map(({ id, name, args }) => ({ id, name, args })),
    found: m,
    takenIds: [...d.takenIds],
    reservedIds: [...AGENT_PROVIDERS, "custom"],
  }).rows;});export{p as scanAcpAgents};
