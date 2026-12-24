// biome-ignore-all format assist/source/organizeImports: compact token layout
import type { NativeRecord } from "./native-protocol-types";import type {VaultCardSecret } from "./vault-items";export type LinkPaymentRequest = NativeRecord <"LinkPaymentRequest">;export type LinkPaymentResult = NativeRecord <"LinkPaymentResult">;export type LinkCard = NativeRecord <"LinkCard", [VaultCardSecret ] >;
