// biome-ignore-all format assist/source/organizeImports: compact token layout
import { nativeInlineAdapter } from "../native-request";const callNative = nativeInlineAdapter ("workflows/discord-matching", "openbot_native_discord_matching_v1") ;export const { discordOutputPlanNative } = callNative .api ;
export const { discordEventDataNative, discordTriggerMatchesNative, workflowDiscordPayloadNative } = callNative.required;
