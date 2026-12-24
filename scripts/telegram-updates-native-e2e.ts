import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { TELEGRAM_LINK_CODE_PATTERN } from "@openbot/contracts/signal-protocol/telegram-route";
import { Effect } from "effect";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import type { InboundMessage, MessageTarget } from "../src/backend/messaging/messaging-types";
import { TelegramChatState } from "../src/backend/messaging/telegram/telegram-chats";
import {
  telegramLinkNative,
  telegramMigrationNative,
  telegramRemovalNative,
  telegramRouteNative,
  telegramUpdateEventNative,
} from "../src/backend/messaging/telegram/telegram-native";
import { type TelegramUpdateEvent, parseTelegramUpdate } from "../src/backend/messaging/telegram/telegram-updates";
import { nativeResult } from "../src/backend/messaging/translation-replies";
import { isPlainJsonValue } from "../src/backend/native-guards";

import { nativeAdapter } from "../src/backend/native-request";
import { nativeTranslation } from "../src/backend/native-translation";

const { callNativeOnly } = nativeTranslation("telegram", "Telegram translation", "runs the translation", "Telegram");

const translate = messagingTranslationsNative(callNativeOnly, { linkPattern: TELEGRAM_LINK_CODE_PATTERN.source, });

const telegramPlacementNative = translate("telegram.placement", nativeResult("messagingTelegramPlacement", (result) => result.placement));

const telegramUpdatesNativeCallNative = nativeAdapter("messaging/telegram/telegram-updates");

const threadKeyNative = (target: MessageTarget) => telegramUpdatesNativeCallNative.select("text", { op: "threadKey", replyThreadId: target.replyThreadId ?? null });

const TELEGRAM_DIRECT_THREAD = "dm";

const telegramThreadKey = (target: MessageTarget): string => threadKeyNative(target) || ((target.replyThreadId ?? TELEGRAM_DIRECT_THREAD).split(":")[0] ?? TELEGRAM_DIRECT_THREAD);

const sentAtNative = (date: unknown) => telegramUpdatesNativeCallNative.select("text", { op: "sentAt", date: isNumber(date) && Number.isFinite(date) ? date : null, nowSeconds: Date.now() / 1000 });

const callNative = nativeAdapter("messaging/telegram/telegram-updates");
function threadKeyOfNative(message: DynamicRecord, state: TelegramChatState): string | undefined {
  if (!isPlainJsonValue(message)) return undefined;
  const chat = isDynamicRecord(message.chat) ? message.chat : null;
  const reply = isDynamicRecord(message.reply_to_message) ? message.reply_to_message : null;
  const replyMessageId =
    reply !== null && typeof reply.message_id === "number" && Number.isFinite(reply.message_id)
      ? reply.message_id
      : null;
  if (typeof message.message_id !== "number" || !Number.isFinite(message.message_id)) return undefined;
  return callNative.select("text", {
    op: "threadKeyOf",
    chatType: chat && isString(chat.type) ? chat.type : null,
    isForum: chat?.is_forum === true,
    isTopicMessage: message.is_topic_message === true,
    messageThreadId:
      typeof message.message_thread_id === "number" && Number.isFinite(message.message_thread_id)
        ? message.message_thread_id
        : null,
    hasReply: replyMessageId !== null,
    replyMessageId,
    threadOfReply: replyMessageId !== null ? state.threadOf(replyMessageId) : null,
    ownMessageId: message.message_id,
  });
}

function withoutMentionNative(
  text: string,
  entities: readonly unknown[],
  botId: string,
  botUsername: string,
): { readonly text: string; readonly mentioned: boolean } | undefined {
  if (!entities.every((entity) => entity === undefined || isPlainJsonValue(entity))) return undefined;
  return callNative.shape(
    { op: "withoutMention", text, entities, botId, botUsername },
    { text: "text", mentioned: "boolean" },
    "",
  );
}

const telegramLink = (...args: Parameters<typeof telegramLinkNative>) => Effect.runSync(telegramLinkNative(...args));
const telegramMigration = (...args: Parameters<typeof telegramMigrationNative>) =>
  Effect.runSync(telegramMigrationNative(...args));
const telegramPlacement = (...args: Parameters<typeof telegramPlacementNative>) =>
  Effect.runSync(telegramPlacementNative(...args));
const telegramRemoval = (...args: Parameters<typeof telegramRemovalNative>) =>
  Effect.runSync(telegramRemovalNative(...args));
const telegramRouteFromEvent = (...args: Parameters<typeof telegramRouteNative>) =>
  Effect.runSync(telegramRouteNative(...args));
const telegramUpdateEvent = (...args: Parameters<typeof telegramUpdateEventNative>) =>
  Effect.runSync(telegramUpdateEventNative(...args));

const OUT = resolve(import.meta.dirname, "../.openbot-build/telegram-updates-native-e2e");

function libraryFile():
  | "openbot_telegram_updates.dll"
  | "libopenbot_telegram_updates.dylib"
  | "libopenbot_telegram_updates.so" {
  if (process.platform === "win32") return "openbot_telegram_updates.dll";
  if (process.platform === "darwin") return "libopenbot_telegram_updates.dylib";
  return "libopenbot_telegram_updates.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const LINK_CODE = "Ab3dEf6hIjKlMnOpQrStUvWxYz0123456789abcd";

function inboundMessage(): InboundMessage {
  return {
    dedupKey: "100:1",
    platformChannelId: "100",
    threadKey: "dm",
    target: { platformChannelId: "100", replyThreadId: "dm:1" },
    platformMessageId: "1",
    isDirect: true,
    requiresLink: false,
    authorId: "7",
    text: "hello",
    mentionedUserIds: [],
    files: [],
    replyTo: null,
  };
}

function updateEvent(update: DynamicRecord): Outcome {
  return outcome(() => telegramUpdateEvent(update, "999", "100", new TelegramChatState("Chat Title", "botuser")));
}

const CASES: readonly DecodeCase[] = [
  { name: "route-null", run: () => outcome(() => telegramRouteFromEvent(null)) },
  {
    name: "route-removed",
    run: () => outcome(() => telegramRouteFromEvent({ type: "removed", migratedTo: "-55" })),
  },
  {
    name: "route-renamed",
    run: () => outcome(() => telegramRouteFromEvent({ type: "renamed", title: "New Title" })),
  },
  {
    name: "route-message",
    run: () => outcome(() => telegramRouteFromEvent({ type: "message", message: inboundMessage() })),
  },
  {
    name: "route-action",
    run: () =>
      outcome(() =>
        telegramRouteFromEvent({
          type: "action",
          callbackQueryId: "cb1",
          action: {
            type: "approval",
            decision: "accept",
            token: "tok",
            actorId: "7",
            target: { platformChannelId: "100", replyThreadId: "dm:1" },
            platformMessageId: "1",
          },
        } satisfies TelegramUpdateEvent),
      ),
  },
  {
    name: "parse-valid",
    run: () =>
      outcome(() => parseTelegramUpdate(new TextEncoder().encode(JSON.stringify({ message: { text: "hi" } })))),
  },
  {
    name: "parse-array-null",
    run: () => outcome(() => parseTelegramUpdate(new TextEncoder().encode("[1,2]"))),
  },
  {
    name: "parse-invalid-null",
    run: () => outcome(() => parseTelegramUpdate(new TextEncoder().encode("{oops"))),
  },
  {
    name: "parse-bom",
    run: () =>
      outcome(() => parseTelegramUpdate(new Uint8Array([0xef, 0xbb, 0xbf, ...new TextEncoder().encode('{"a":1}')]))),
  },
  {
    name: "link-private-person",
    run: () =>
      outcome(() =>
        telegramLink({
          message: {
            text: `/start ${LINK_CODE}`,
            chat: { id: 55, type: "private", first_name: "Ann", last_name: "Lee" },
          },
        }),
      ),
  },
  {
    name: "link-group-title",
    run: () =>
      outcome(() =>
        telegramLink({
          message: {
            text: `/start@MyBot ${LINK_CODE}`,
            chat: { id: -100, type: "supergroup", title: "  Team Chat  " },
          },
        }),
      ),
  },
  {
    name: "link-bad-code",
    run: () =>
      outcome(() =>
        telegramLink({
          message: { text: "/start short", chat: { id: 5, type: "private", username: "ann" } },
        }),
      ),
  },
  {
    name: "link-username-fallback",
    run: () =>
      outcome(() =>
        telegramLink({
          message: {
            text: `/start ${LINK_CODE}`,
            chat: { id: 77, type: "private", username: "ann77" },
          },
        }),
      ),
  },
  {
    name: "removal-member-left",
    run: () =>
      outcome(() =>
        telegramRemoval({ my_chat_member: { new_chat_member: { user: { id: 999 }, status: "left" } } }, "999", "100"),
      ),
  },
  {
    name: "removal-member-other-user",
    run: () =>
      outcome(() =>
        telegramRemoval({ my_chat_member: { new_chat_member: { user: { id: 5 }, status: "kicked" } } }, "999", "100"),
      ),
  },
  {
    name: "removal-migrate",
    run: () =>
      outcome(() => telegramRemoval({ message: { chat: { id: 100 }, migrate_to_chat_id: -555 } }, "999", "100")),
  },
  {
    name: "migration-number",
    run: () => outcome(() => telegramMigration({ message: { chat: { id: 100 }, migrate_to_chat_id: -555 } }, "100")),
  },
  {
    name: "migration-wrong-chat",
    run: () => outcome(() => telegramMigration({ message: { chat: { id: 200 }, migrate_to_chat_id: -555 } }, "100")),
  },
  {
    name: "placement-topic-reply",
    run: () => outcome(() => telegramPlacement({ platformChannelId: "100", replyThreadId: "t42:100" })),
  },
  {
    name: "placement-dm-reply",
    run: () => outcome(() => telegramPlacement({ platformChannelId: "100", replyThreadId: "dm:100" })),
  },
  {
    name: "placement-none",
    run: () => outcome(() => telegramPlacement({ platformChannelId: "100", replyThreadId: "t0:0" })),
  },
  {
    name: "placement-thread-only",
    run: () => outcome(() => telegramPlacement({ platformChannelId: "100", replyThreadId: "t7" })),
  },
  {
    name: "thread-key-dm",
    run: () => outcome(() => telegramThreadKey({ platformChannelId: "100", replyThreadId: "dm:5" })),
  },
  {
    name: "thread-key-topic",
    run: () => outcome(() => telegramThreadKey({ platformChannelId: "100", replyThreadId: "t3:9" })),
  },
  {
    name: "thread-key-missing",
    run: () => outcome(() => telegramThreadKey({ platformChannelId: "100", replyThreadId: null })),
  },
  {
    name: "update-direct-message",
    run: () =>
      updateEvent({
        message: {
          message_id: 1,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "private" },
          text: "hello there",
          date: 1700000000,
        },
      }),
  },
  {
    name: "update-start-command-ignored",
    run: () =>
      updateEvent({
        message: {
          message_id: 2,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "private" },
          text: `/start ${LINK_CODE}`,
          date: 1700000000,
        },
      }),
  },
  {
    name: "update-group-mention",
    run: () =>
      updateEvent({
        message: {
          message_id: 3,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "group" },
          text: "hi @BotUser there",
          date: 1700000000,
          entities: [{ type: "mention", offset: 3, length: 8 }],
        },
      }),
  },
  {
    name: "update-group-no-mention",
    run: () =>
      updateEvent({
        message: {
          message_id: 4,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "group" },
          text: "just chatting",
          date: 1700000000,
        },
      }),
  },
  {
    name: "update-rename",
    run: () =>
      updateEvent({
        message: {
          message_id: 5,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "group" },
          new_chat_title: "  Fresh Title  ",
          date: 1700000000,
        },
      }),
  },
  {
    name: "update-removed-member",
    run: () =>
      updateEvent({
        my_chat_member: { new_chat_member: { user: { id: 999 }, status: "kicked" } },
      }),
  },
  {
    name: "update-callback-accept",
    run: () =>
      updateEvent({
        callback_query: {
          id: "cb9",
          from: { id: 7, first_name: "Ann" },
          message: { message_id: 8, chat: { id: 100, type: "private" }, date: 1700000000 },
          data: "a:token-123",
        },
      }),
  },
  {
    name: "update-callback-plain",
    run: () =>
      updateEvent({
        callback_query: {
          id: "cb10",
          from: { id: 7, first_name: "Ann" },
          message: { message_id: 8, chat: { id: 100, type: "private" }, date: 1700000000 },
          data: "something-else",
        },
      }),
  },
  {
    name: "update-photo-caption",
    run: () =>
      updateEvent({
        message: {
          message_id: 6,
          from: { id: 7, first_name: "Ann" },
          chat: { id: 100, type: "private" },
          caption: "look at this",
          date: 1700000000,
          photo: [
            { file_id: "small", file_size: 10 },
            { file_id: "large", file_size: 99 },
          ],
        },
      }),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "route-null": { error: "AsyncFiberError" },
  "route-removed": { error: "AsyncFiberError" },
  "route-renamed": { error: "AsyncFiberError" },
  "route-message": { error: "AsyncFiberError" },
  "route-action": { error: "AsyncFiberError" },
  "parse-valid": { value: { message: { text: "hi" } } },
  "parse-array-null": { value: null },
  "parse-invalid-null": { value: null },
  "parse-bom": { value: { a: 1 } },
  "link-private-person": { error: "AsyncFiberError" },
  "link-group-title": { error: "AsyncFiberError" },
  "link-bad-code": { error: "AsyncFiberError" },
  "link-username-fallback": { error: "AsyncFiberError" },
  "removal-member-left": { error: "AsyncFiberError" },
  "removal-member-other-user": { error: "AsyncFiberError" },
  "removal-migrate": { error: "AsyncFiberError" },
  "migration-number": { error: "AsyncFiberError" },
  "migration-wrong-chat": { error: "AsyncFiberError" },
  "placement-topic-reply": { error: "AsyncFiberError" },
  "placement-dm-reply": { error: "AsyncFiberError" },
  "placement-none": { error: "AsyncFiberError" },
  "placement-thread-only": { error: "AsyncFiberError" },
  "thread-key-dm": { value: "dm" },
  "thread-key-topic": { value: "t3" },
  "thread-key-missing": { value: "dm" },
  "update-direct-message": { error: "AsyncFiberError" },
  "update-start-command-ignored": { error: "AsyncFiberError" },
  "update-group-mention": { error: "AsyncFiberError" },
  "update-group-no-mention": { error: "AsyncFiberError" },
  "update-rename": { error: "AsyncFiberError" },
  "update-removed-member": { error: "AsyncFiberError" },
  "update-callback-accept": { error: "AsyncFiberError" },
  "update-callback-plain": { error: "AsyncFiberError" },
  "update-photo-caption": { error: "AsyncFiberError" },
};

function compare(entry: DecodeCase): void {
  const pass = entry.name in EXPECTED && JSON.stringify(entry.run()) === JSON.stringify(EXPECTED[entry.name]);
  results.push({ name: entry.name, pass });
}

function directChecks(): void {
  let pass = true;
  try {
    assert.strictEqual(sentAtNative(0), "1970-01-01T00:00:00.000Z");
    assert.strictEqual(sentAtNative(1700000000), "2023-11-14T22:13:20.000Z");
    assert.strictEqual(sentAtNative(1700000000.5), "2023-11-14T22:13:20.500Z");
    assert.strictEqual(sentAtNative(-1), "1969-12-31T23:59:59.000Z");

    assert.deepStrictEqual(
      withoutMentionNative("hey @MyBot yo", [{ type: "bot_command", offset: 4, length: 6 }], "999", "mybot"),
      { text: "hey  yo", mentioned: true },
    );
    assert.deepStrictEqual(
      withoutMentionNative("😀 @MyBot", [{ type: "mention", offset: 3, length: 6 }], "999", "MyBot"),
      { text: "😀", mentioned: true },
    );

    const state = new TelegramChatState("T", "botuser");
    state.rememberThread(41, "t7");
    assert.strictEqual(
      threadKeyOfNative(
        {
          message_id: 50,
          chat: { id: 100, type: "group" },
          reply_to_message: { message_id: 41 },
        },
        state,
      ),
      "t7",
    );
    assert.strictEqual(
      threadKeyOfNative(
        {
          message_id: 51,
          chat: { id: 100, type: "supergroup", is_forum: true },
          is_topic_message: true,
          message_thread_id: 12,
        },
        state,
      ),
      "t12",
    );
  } catch {
    pass = false;
  }
  results.push({ name: "direct-subfunction-checks", pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_TELEGRAM_UPDATES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `telegram updates library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  directChecks();
  results.push({
    name: "spanish-mention",
    pass:
      JSON.stringify(
        withoutMentionNative("¿Año 😀 “ñ” @ana_bot?", [{ type: "mention", offset: 12, length: 8 }], "1", "ana_bot"),
      ) === '{"text":"¿Año 😀 “ñ” ?","mentioned":true}' &&
      withoutMentionNative("Año 😀 ñ", [{ type: "bold", offset: 5, length: 3 }], "1", "ana_bot")?.mentioned === false,
  });
  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
