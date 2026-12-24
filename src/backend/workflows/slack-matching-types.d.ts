// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {MessagingSlackSend } from "../messaging/messaging-threads";import type { NativeRecord } from "../native-protocol-types";export type SlackTriggerMessage = NativeRecord <"SlackTriggerMessage">;export type SlackOutputPlan = {connectionId : string ;send : MessagingSlackSend } |{error : string } ;
