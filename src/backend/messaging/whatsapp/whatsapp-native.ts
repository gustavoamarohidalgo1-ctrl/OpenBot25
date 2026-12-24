import { nativeTranslation } from "../../native-translation";
import { messagingTranslationsNative } from "../messaging-catalog";
import { decodeNameField, decodeTextField, nativeField } from "../translation-replies";

const { callNativeOnly } = nativeTranslation("whatsapp", "WhatsApp limit", "runs the limit", "WhatsApp");
const translate = messagingTranslationsNative(callNativeOnly);

export const whatsAppTextNative = translate("whatsapp.whatsAppText", decodeTextField);
export const whatsAppMentionNumbersNative = translate(
  "whatsapp.mentionNumbers",
  nativeField("messagingFieldNumbers", "numbers"),
);
export const whatsAppSavedNamePartNative = translate("whatsapp.savedNamePart", decodeNameField);
