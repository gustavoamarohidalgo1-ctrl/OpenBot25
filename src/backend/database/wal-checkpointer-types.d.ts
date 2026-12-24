// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {DatabaseSync } from "node:sqlite";import type { NativeRecord } from "../native-protocol-types";export type CheckpointResult = NativeRecord <"CheckpointResult">;export interface WalCheckpointerOptions {path : string ;connection : DatabaseSync ;}
