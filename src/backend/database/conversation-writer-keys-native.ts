import type { NativeRecord } from "../native-protocol-types";import { nativeInlineAdapter } from "../native-request";
export const callNative = nativeInlineAdapter(
  "database/conversation-writer-keys",
  "openbot_native_conversation_writer_keys_v1",
);
export const operations = callNative.api;
export const supersedeStreamedNative = (fields: NativeRecord<"SupersedeStreamedInput">) =>
  callNative.api.supersedeStreamed(
    fields.previousSequence !== null ? { sequence: fields.previousSequence } : null,
    fields.previousSequence,
    fields.previousCommandId,
  );
