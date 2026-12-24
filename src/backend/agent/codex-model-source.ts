// biome-ignore-all format assist/source/organizeImports: compact token layout
import{createHash}from"node:crypto";import{readFile}from"node:fs/promises";import{fileURLToPath}from"node:url";import type{ProviderModelSource}from"@openbot/contracts/ipc";import { DEFAULT_MODEL_SERVERS, PROVIDER_MODEL_SOURCE_NAME_LIMIT }from"@openbot/contracts/ipc";import{Effect}from"effect";import type{AgentClient}from"../agent-client";import { nativeAdapter, nativeInlineAdapter } from "../native-request";import{decodeRecordResponse,getRecord,getString,isRecord}from"../protocol";import { agentTerms } from "./agent-catalog";const h="openai";const i="openbot_environment";export{i as CODEX_VARIABLE_PROVIDER};const native = nativeInlineAdapter("agent/codex-model-source", "openbot_native_codex_model_source_v1");
const { codexOpenaiModelsUrlNative } = nativeAdapter("agent/codex-models-url").required;
const builtInNames = Object.entries(DEFAULT_MODEL_SERVERS).map(([first, { name }]) => ({ first, second: name }));

export function codexModelSource(config: unknown): ProviderModelSource | null {
  const source = native.read<ProviderModelSource | { kind: "none" }>(
    "envelope",
    { op: "codexModelSource", config, nameLimit: PROVIDER_MODEL_SOURCE_NAME_LIMIT, builtInNames, variableProvider: i },
    "",
  );
  return source.kind === "none" ? null : source;
}
function j(b:unknown,c:number){const d=getString(b,"model_provider")?.trim()||h;const e=getRecord(getRecord(b,"model_providers"),d);const f=getString(b,"model_catalog_json")?.trim()||null;const g=(a:string|null)=>JSON.stringify([d,e,f,a]);if(!f)return Effect.succeed(g(null));return Effect.tryPromise({try:async a=>createHash("sha256").update(await readFile(f.startsWith("file:")?fileURLToPath(f):f,{signal:a})).digest("hex"),catch:a=>a}).pipe(Effect.timeout(c),Effect.map(g),Effect.catch(a=>Effect.succeed(isRecord(a)&&a.code==="ENOENT"?g("missing"):null)));}const k = (config: unknown): boolean =>
  native.read("boolean", { op: "codexRoutesToOpenai", config }, "routesToOpenai");
const l="https://api.openai.com/v1";export function codexOpenaiModelsUrl(a:unknown):string|null{const b=getString(a,"model_provider")?.trim()||h;const c=getString(a,"openai_base_url")?.trim()||l;return codexOpenaiModelsUrlNative(b,c)||null;}const m=Effect.fn("Agent.readCodexRoutesToOpenai")(function*(a:AgentClient,b:number){const c=yield*a.request("config/read",{includeLayers:false},decodeRecordResponse,b);return k(getRecord(c,"config"));});export{m as readCodexRoutesToOpenai};const o = (config: unknown): boolean =>
  native.read(
    "boolean",
    { op: "codexKeepsHostedWebSearch", config, azureMarkers: agentTerms("azureMarkers") },
    "keepsHostedWebSearch",
  );
const p=Effect.fn("Agent.readCodexKeepsHostedWebSearch")(function*(a:AgentClient,b:number){const c=yield*a.request("config/read",{includeLayers:false},decodeRecordResponse,b);return o(getRecord(c,"config"));});export{p as readCodexKeepsHostedWebSearch};const q=Effect.fn("Agent.readCodexModelSource")(function*(a:AgentClient,b:number){const c=yield*a.request("config/read",{includeLayers:false},decodeRecordResponse,b);const d=getRecord(c,"config");return{source:codexModelSource(d),startSettings:yield*j(d,b)};});export{q as readCodexModelSource};
