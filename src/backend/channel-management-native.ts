import { nativeInlineAdapter } from "./native-request";

export const callNative = nativeInlineAdapter("channel-management", "openbot_native_channel_management_v1");
export const operations = callNative.required;
