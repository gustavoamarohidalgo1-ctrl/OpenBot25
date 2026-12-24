import type { ConversationMessage } from "@openbot/contracts/ipc";
import { nativeInlineAdapter, requireNative } from "../native-request";

const { api } = nativeInlineAdapter("database/conversation-writer-keys", "openbot_native_conversation_writer_keys_v1");

export const withoutQueuePositions = (message: ConversationMessage): ConversationMessage =>
  requireNative(api.withoutQueuePositionsNative.document<ConversationMessage>("object", message));

export const isTurnEndEvent = (eventType: string): boolean => requireNative(api.isTurnEndEventNative(eventType));
