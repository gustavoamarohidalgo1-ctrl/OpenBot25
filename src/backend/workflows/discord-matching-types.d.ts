// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {MessagingDiscordSend } from "../messaging/messaging-threads";import type { NativeRecord } from "../native-protocol-types";export type DiscordTriggerMessage = NativeRecord <"DiscordTriggerMessage">;export type DiscordOutputPlan = {connectionId : string ;send : MessagingDiscordSend } |{error : string } ;
