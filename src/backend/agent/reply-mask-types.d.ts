// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "../native-protocol-types";export type ReplyOwner = NativeRecord <"ReplyOwner">;export interface FinishedReply extends ReplyOwner {messageId : string ;text : string ;} export interface MaskedStream extends ReplyOwner {raw : string ;settledRaw : number ;settledText : string ;}
