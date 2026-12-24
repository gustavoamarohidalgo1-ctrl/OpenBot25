import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type ConversationMessage, isConversationMessage, isConversationTurnTrace } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { isPlainJsonValue } from "../native-guards";
import { nativeLibrary, requireTruthyNative } from "../native-request";

const { read } = nativeLibrary("database/legacy-conversation-message");

export function currentConversationMessage(value: unknown): ConversationMessage | null {
  if (value === undefined) return null;
  if (isDynamicRecord(value) && value.senderBotId === undefined && isConversationMessage(value)) return value;
  requireTruthyNative(isPlainJsonValue(value));
  const { value: message } = read<{ value: { trace?: unknown } | null }>({
    op: "toCurrentMessage",
    value,
    routineNameLimit: INPUT_LIMITS.routineName,
  });
  if (message?.trace !== undefined && !isConversationTurnTrace(message.trace)) delete message.trace;
  return isConversationMessage(message) ? message : null;
}
