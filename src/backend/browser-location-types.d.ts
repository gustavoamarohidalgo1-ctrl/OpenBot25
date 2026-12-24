// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "./native-protocol-types";export type Answer = (granted : boolean ) => void ;export interface PendingLocation {id : string ;origin : string ;answers : Answer [] ;deadline : ReturnType <typeof setTimeout >;} export type TabLocation = NativeRecord <"TabLocation", [PendingLocation ] >;
