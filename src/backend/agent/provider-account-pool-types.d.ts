// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {AccountUsageLimit } from "@openbot/contracts/ipc";import type { NativeRecord } from "../native-protocol-types";export type PoolCandidate = NativeRecord <"PoolCandidate", [Pick <AccountUsageLimit , "primary"|"secondary">] >;
