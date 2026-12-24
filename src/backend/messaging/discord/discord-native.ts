import {
  DISCORD_CUSTOM_ID_PREFIX,
  type DiscordHistoryMessage,
  type DiscordRoleSummary,
} from "@openbot/contracts/signal-protocol/discord-api";
import { nativeTranslation, type TranslationDecoder } from "../../native-translation";
import { messagingTranslationsNative } from "../messaging-catalog";
import { decodeNameField, nativeField, replyAs } from "../translation-replies";

const { callNativeOnly } = nativeTranslation("discord", "Discord translation", "runs the translation", "Discord");
const translate = messagingTranslationsNative(callNativeOnly, { prefix: DISCORD_CUSTOM_ID_PREFIX });
const payloadDecoder =
  <Reply>(method: string, decode: TranslationDecoder<Reply>) =>
  (payload: unknown) =>
    callNativeOnly(method, { payload }, decode);

export const discordReplyNative = <Reply>(method: string, request: unknown) =>
  callNativeOnly(method, request, replyAs<Reply>);

export const discordInboundMessageNative = translate(
  "discord.inboundMessage",
  nativeField("messagingDiscordInbound", "message"),
);
export const discordInboundActionNative = translate(
  "discord.inboundAction",
  nativeField("messagingDiscordAction", "action"),
);
export const discordRouteNative = translate("discord.discordRoute", nativeField("messagingDiscordRoute", "route"));
export const discordHistoryDecodeNative = payloadDecoder<DiscordHistoryMessage[]>(
  "historyDecode",
  nativeField("messagingDiscordHistory", "messages"),
);
export const discordRolesDecodeNative = payloadDecoder<DiscordRoleSummary[]>(
  "rolesDecode",
  nativeField("messagingDiscordRoles", "roles"),
);
export const discordMessageIdDecodeNative = payloadDecoder(
  "messageIdDecode",
  nativeField("messagingFieldMessageId", "messageId"),
);
export const discordNameDecodeNative = payloadDecoder("nameDecode", decodeNameField);
