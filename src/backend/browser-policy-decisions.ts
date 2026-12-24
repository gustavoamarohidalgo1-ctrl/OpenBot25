import { isPersistableBrowserUrl } from "./browser-state";
import { nativeAdapter } from "./native-request";

const native = nativeAdapter("browser-policy-url").required;

export const isAllowedMainUrl = (value: string) =>
  native.isAllowedMainUrlNative(value, isPersistableBrowserUrl(value));

export const logUrlHost = (value: string) => URL.parse(value)?.hostname;
