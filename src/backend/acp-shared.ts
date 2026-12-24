// biome-ignore-all format assist/source/organizeImports: compact token layout
export type { AcpAgentCalls, AcpHistoryPersistence, AcpProviderOptions, AcpSavedSignInCheck } from "./acp-shared-types";import type {DynamicToolNamespace } from "./local-mcp-bridge";
import { nativeAdapter } from "./native-request";
const { isDynamicToolNamespaceNative, withStartModelsNative } = nativeAdapter("acp-shared").required;
export const ACP_SESSION_PROCESS_START_TIMEOUT_MS = 180_000;export const OPENBOT_ACP_CLIENT_CAPABILITIES = {fs : {readTextFile : false , writeTextFile : false } , terminal : false , elicitation : {form : {} } , session : {configOptions : {boolean : {} } } , } as const ;export const OPENBOT_ACP_CLIENT_INFO = {name : "openbot", title : "OpenBot", version : "0.1.0"} as const ;export const withStartModels = withStartModelsNative;export const isDynamicToolNamespace = (value : unknown ) : value is DynamicToolNamespace => isDynamicToolNamespaceNative (value ) ;
