// biome-ignore-all format assist/source/organizeImports: compact token layout
import {decodeProcessReply } from "../native-process-reply";export type MessagingResponse = Extract <Parameters <typeof decodeProcessReply >[0] , `messaging${string }`>;
