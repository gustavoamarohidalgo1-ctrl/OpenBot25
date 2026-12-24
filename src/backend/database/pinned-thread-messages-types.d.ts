// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {ConversationMessage , MessagePinner } from "@openbot/contracts/ipc";import type { NativeRecord } from "../native-protocol-types";export type PinnedThreadMessage = NativeRecord <"PinnedThreadMessage", [ConversationMessage , MessagePinner ] >;
