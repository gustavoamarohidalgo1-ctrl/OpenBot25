import { nativeAdapter } from "./native-request";
export const callNative = nativeAdapter("memory-store");
export const operations = callNative.api;
