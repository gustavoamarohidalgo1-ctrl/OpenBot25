import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { nativeInlineAdapter, requireNative } from "../native-request";

const callNative = nativeInlineAdapter("agent/tool-call-idempotency", "openbot_native_tool_call_idempotency_v1");

export const toolCallIdempotencyKey = (call: { threadId: string; turnId: string; callId: string }): string => {
  const { threadId, turnId, callId } = call;
  const request = { op: "toolCallIdempotencyKey", threadId, turnId, callId, limit: INPUT_LIMITS.identifier };
  return requireNative(callNative.select("text", request, "key"));
};
