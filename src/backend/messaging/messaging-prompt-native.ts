import { nativeTranslation } from "../native-translation";
import { messagingTranslationsNative } from "./messaging-catalog";
import type * as prompt from "./messaging-prompt";
import { decodeNameField, decodeTextField, nativeField } from "./translation-replies";

const { callNativeOnly } = nativeTranslation("messaging-prompt", "messaging prompt", "builds the prompt");
const translate = messagingTranslationsNative(callNativeOnly);
const promptText =
  <Input>(method: string) =>
  (input: Input) =>
    callNativeOnly(method, input, decodeTextField);

export const messagingPromptTextNative = promptText<prompt.MessagingPromptInput>("promptText");
export const messagingRefusalNative = promptText<prompt.MessagingRefusalSnapshot>("refusalText");
export const messagingTelegramNotReadyNative =
  promptText<prompt.MessagingTelegramNotReadySnapshot>("telegramNotReadyText");
export const messagingStoppedTextNative = translate("prompt.stoppedText", decodeTextField);
export const messagingTooLargeNative = translate("prompt.tooLarge", nativeField("messagingFieldTooLarge", "tooLarge"));
export const messagingRoleNameNative = translate("prompt.roleName", decodeNameField);
export const messagingQuietAnswerNative = translate("prompt.quietAnswer", nativeField("messagingFieldQuiet", "quiet"));
export const messagingIntegrationsSectionIndexNative = translate(
  "prompt.integrationsSectionIndex",
  nativeField("messagingFieldIndex", "index"),
);
export const messagingUnconfirmedNoteNative = translate("prompt.unconfirmedNote", decodeTextField);
