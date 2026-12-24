// biome-ignore-all format assist/source/organizeImports: compact token layout
import type * as n0 from "@openbot/contracts/ipc";import type { NativeRecord } from "./native-protocol-types";export type StreamingMessageWrite = NativeRecord <"StreamingMessageWrite", [n0 .ConversationSnapshot ] >;export type StreamingMessageResult = {revision : number } |{error : unknown } ;
