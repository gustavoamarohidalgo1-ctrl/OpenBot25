import { nativeInlineAdapter, requireNative } from "../native-request";
import type { ThreadParamValue } from "./thread-lifecycle-types";

const callNative = nativeInlineAdapter("agent/thread-lifecycle-params", "openbot_native_thread_lifecycle_params_v1");

export const threadParamsDecision = <T = ThreadParamValue>(field: string, input: object): T =>
  requireNative(callNative<{ value: T }>({ op: "threadParamAll", field, input })).value;
