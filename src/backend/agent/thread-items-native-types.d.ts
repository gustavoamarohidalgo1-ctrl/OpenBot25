// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {AgentProvider } from "../agent-client";import type { NativeRecord } from "../native-protocol-types";export type CodexFlags = NativeRecord <"CodexFlags">;export type RefusalFields = {provider : AgentProvider ;imageLimitRepeated : boolean } &Record <string , boolean >;
