import { nativeInlineAdapter } from "./native-request";

const { runIdOriginsNative } = nativeInlineAdapter("message-run-ids", "openbot_native_message_run_ids_v1").required;

export const runIdOrigins = (id: string): string[] => runIdOriginsNative(id);
