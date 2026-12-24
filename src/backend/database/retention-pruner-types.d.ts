// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "../native-protocol-types";export type RetentionPruneResult = NativeRecord <"RetentionPruneResult">;export type RetentionPruneCursor = NativeRecord <"RetentionPruneCursor">;export interface RetentionPruneBatch extends RetentionPruneResult {next : RetentionPruneCursor |null ;}
