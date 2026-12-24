// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "./native-protocol-types";export type DiagnosticPushState = NativeRecord <"DiagnosticPushState">;export interface DiagnosticPushResult extends DiagnosticPushState {readonly emitted : readonly string [] ;}
