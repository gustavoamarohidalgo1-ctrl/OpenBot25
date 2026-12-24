import { nativeInlineAdapter, requireNative } from "../native-request";

const native = nativeInlineAdapter("messaging/messaging-chunks", "openbot_native_messaging_chunks_v1");

export const chunkMarkdown = (text: string, limit: number): string[] =>
  requireNative(native.decode("chunkMarkdownNative", { op: "chunkMarkdown", text, limit }));
