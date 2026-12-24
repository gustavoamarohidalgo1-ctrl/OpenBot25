import * as n0 from "@openbot/contracts/ipc";
import { createNativeRequest, requireNative } from "../native-request";
import { chatTranscript, promptJson } from "./side-question";


type Messages = readonly n0.ConversationMessage[];

const REVIEWED_CHAT_CHARACTERS = 24_000;
const callNative = createNativeRequest("openbot_skill_suggestion", "utf8_growing");
const operations = callNative.operations("agent/skill-suggestion", true);

export function pendingSkillSuggestionNote(
  delivery: Pick<n0.QueueDelivery, "id" | "sender">,
  messages: Messages,
  agentName: string,
): string | null {
  if (delivery.sender.kind !== "user") return null;
  const entries = messages.map((message, index) => ({
    present: true,
    id: message.id,
    authorUser: message.author === "user",
    authorSystem: message.author === "system",
    isReset: n0.isContextResetMarker(message),
    hasTarget: n0.skillSuggestionTarget(message) !== null,
    saved: requireNative(
      callNative.select("boolean", { op: "suggestionSavedFromMessages", messages, index }, "saved"),
    ),
  }));
  const { kind, index, clearedAt } = requireNative(
    callNative.decode("pendingSuggestionScanNative", { op: "pendingSuggestionScan", entries, deliveryId: delivery.id }),
  );
  const suggestion = kind === "found" && messages[index ?? -1];
  const target = suggestion && n0.skillSuggestionTarget(suggestion);
  if (!target) return null;
  const reset = clearedAt ?? operations.clearBeforeIndexNative(entries, index ?? 0);
  return operations.skillSuggestionNoteTextNative.from(
    target.action,
    target.action === "update" ? target.skillId : null,
    suggestion.text,
    reset === null ? [] : clearedChat(agentName, messages, entries, reset),
  );
}

function clearedChat(name: string, messages: Messages, entries: { isReset: boolean }[], reset: number): string[] {
  const { start, end } = operations.clearedChatBounds(
    entries.map((entry) => entry.isReset),
    reset,
  );
  const chat = messages.slice(start, end);
  const transcript = chatTranscript({ name }, chat, REVIEWED_CHAT_CHARACTERS);
  if (!transcript.length) return [];
  const steps = requireNative(callNative.decode("workStepsNative", { op: "workStepsFromMessages", messages: chat }));
  return operations.clearedChatBlocksNative({
    transcript: promptJson(transcript),
    hasSteps: steps.length > 0,
    stepsJson: promptJson(steps),
  });
}
