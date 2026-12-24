// biome-ignore-all format assist/source/organizeImports: compact token layout
import{mkdir,mkdtemp,rm,writeFile}from"node:fs/promises";import{tmpdir}from"node:os";import{join}from"node:path";import{Effect}from"effect";import { nativeInlineAdapter, requireNative } from "./native-request";import*as n0 from"./opencode-config";import{operations as opencodeConfigOps}from"./opencode-config-native";import type{EndpointPayload}from"./pi-custom-endpoints-types";import type{PiMcpExtension}from"./pi-mcp";import{providerScript}from"./provider-catalog";import{providerCall}from"./provider-client-effects";const VARIABLE="OPENBOT_PI_CUSTOM_ENDPOINTS";const h=128_000;const native=nativeInlineAdapter("pi-custom-endpoints","openbot_native_pi_custom_endpoints_v1");const piNative=native.required;const i=(a:string):boolean=>piNative.keepsPiCompatNative(a);const j=(a:string):string|null=>piNative.geminiNativeBaseUrlNative(a);function k({ baseUrl, apiKey }: n0.CustomProviderConfig): Pick<EndpointPayload, "api" | "baseUrl" | "compat"> {
  return native.read("record", {
    op: "piEndpoint",
    baseUrl,
    isMistral: n0.isMistralApi(baseUrl),
    mistralBaseUrl: baseUrl.replace(/\/v1\/*$/u, ""),
    geminiBaseUrl: apiKey ? j(baseUrl) : null,
    keepsCompat: i(baseUrl),
  });
}
const l=providerScript("piCustomEndpoints",VARIABLE);function payload(b:n0.CustomProviderConfig):EndpointPayload{const c=k(b);return nativeInlineAdapter("pi-endpoints","openbot_native_pi_endpoints_v1").required.endpointPayloadNative.document<EndpointPayload>("json",{endpoint:b,piApi:c,maxTokens:b.models.map(a=>n0.customModelOutputLimit(a,a.contextWindow??h)),defaultContextWindow:h});}export function piCustomEndpointSecrets(configs: readonly n0.CustomProviderConfig[]): string[] {
  const names = { publicNames: [...n0.PUBLIC_HEADER_NAMES], secretParts: [...n0.SECRET_HEADER_NAME_PARTS] };
  const isSecret = ({ name, value }: { name: string; value: string }) =>
    requireNative(
      opencodeConfigOps.isSecretHeaderNative({ name, value, ...names, plainWord: n0.PLAIN_WORD.test(value) }),
    );
  const providers = configs
    .filter(({ models }) => models.length > 0)
    .map(({ id, name, apiKey, headers }) => ({
      id,
      name,
      apiKey: apiKey ?? null,
      headers: headers.map((header) => ({ value: header.value, isSecret: isSecret(header) })),
    }));
  return piNative.piCustomEndpointSecrets(providers);
}
const m=Effect.fn("PiCustomEndpoints.createExtension")(function*(b:readonly n0.CustomProviderConfig[],c?:string){const usable=b.filter(a=>a.models.length>0);if(usable.length===0)return null;const d=c??tmpdir();yield*providerCall(()=>mkdir(d,{recursive:true,mode:0o700}));const folder=yield*providerCall(()=>mkdtemp(join(d,"openbot-pi-")));const path=join(folder,"custom-endpoints.mjs");yield*providerCall(()=>writeFile(path,l,{mode:0o600})).pipe(Effect.onError(()=>providerCall(()=>rm(folder,{recursive:true,force:true})).pipe(Effect.orDie)));return{path,environment:{[VARIABLE]:JSON.stringify(usable.map(payload))},secrets:piCustomEndpointSecrets(usable),close:()=>providerCall(()=>rm(folder,{recursive:true,force:true}))}satisfies PiMcpExtension;});export{m as createPiCustomEndpointExtension};
