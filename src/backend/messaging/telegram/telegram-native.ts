import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { TELEGRAM_LINK_CODE_PATTERN } from "@openbot/contracts/signal-protocol/telegram-route";
import { Effect } from "effect";
import type { NativeRecord } from "../../native-protocol-types";
import { nativeTranslation } from "../../native-translation";
import { isRecord } from "../../protocol";
import { messagingTranslationsNative } from "../messaging-catalog";
import type { InboundFile } from "../messaging-types";
import { slackChunksNative } from "../slack/slack-native";
import { decodeTextField, nativeField, nativeResult } from "../translation-replies";
import type { TelegramChatState } from "./telegram-chats";
import type { TelegramUpdateEvent } from "./telegram-updates";

const { callNativeOnly } = nativeTranslation("telegram", "Telegram translation", "runs the translation", "Telegram");
const translate = messagingTranslationsNative(callNativeOnly, { linkPattern: TELEGRAM_LINK_CODE_PATTERN.source });
const contextEntries = nativeField("messagingTelegramContext", "entries");
const CHUNK_CHARACTERS = 3_800;

export const telegramLinkNative = translate("telegram.link", nativeField("messagingTelegramLink", "link"));
export const telegramRemovalNative = translate("telegram.removal", nativeField("messagingFieldRemoved", "removed"));
export const telegramMigrationNative = translate(
  "telegram.migration",
  nativeField("messagingFieldMigratedTo", "migratedTo"),
);
export const telegramPlainTextNative = translate("telegram.plainText", decodeTextField);
export const hasTelegramMentionNative = translate("telegram.hasMention", nativeField("messagingFieldHas", "has"));
export const telegramHistoryNative = translate("telegram.history", contextEntries);
export const telegramRecentNative = translate("telegram.recent", contextEntries);
export const telegramRouteNative = translate("telegram.telegramRoute", nativeResult("messagingTelegramRoute"));
export const telegramChunksNative = (markdown: string) => slackChunksNative(markdown, CHUNK_CHARACTERS);
export const telegramParseUpdateNative = (text: string) =>
  callNativeOnly("parseUpdate", { text }, nativeField("messagingTelegramUpdate", "update"));

export function telegramHtmlNative(markdown: string, mentionName?: (userId: string) => string) {
  const userIds = mentionName ? markdown.match(/(?<![\w@])@([0-9]{5,20})\b/gu) : null;
  const mentions = mentionName
    ? Object.fromEntries((userIds ?? []).map((mention) => [mention.slice(1), mentionName(mention.slice(1))]))
    : null;
  return callNativeOnly("html", { markdown, mentions }, decodeTextField);
}

function stateSnapshot(state: TelegramChatState, update: DynamicRecord) {
  const record = (value: unknown): DynamicRecord => (isRecord(value) ? value : {});
  const nameOf = (author: DynamicRecord) => ("id" in author ? state.name(String(author.id)) : null);
  const message = isRecord(update.message) ? update.message : record(record(update.callback_query).message);
  const reply = record(message.reply_to_message);
  return {
    botUsername: state.botUsername,
    authorName: nameOf(record(message.from)),
    replyAuthorName: nameOf(record(reply.from)),
    threadOfReply: typeof reply.message_id === "number" ? state.threadOf(reply.message_id) : null,
    fallbackDateSeconds: Date.now() / 1000,
  };
}

export const telegramUpdateEventNative = Effect.fn("telegramNative.updateEvent")(function* (
  update: DynamicRecord,
  botId: string,
  chatId: string,
  state: TelegramChatState,
) {
  const { event, effects } = yield* callNativeOnly<{
    event: TelegramUpdateEvent | null;
    effects: NativeRecord<"TelegramStateEffect", [InboundFile]>[];
  }>(
    "updateEvent",
    () => ({ update, botId, chatId, ...stateSnapshot(state, update) }),
    nativeResult("messagingTelegramEvent"),
  );
  for (const effect of effects) {
    if (effect.kind === "rememberName") state.rememberName(effect.userId, effect.name);
    else if (effect.kind === "rememberThread") state.rememberThread(effect.messageId, effect.threadKey);
    else if (effect.kind === "rememberMessage") state.rememberMessage(effect.message);
    else state.title = effect.title;
  }
  return event;
});
