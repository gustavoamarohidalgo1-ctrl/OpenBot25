import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "messaging-driver-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `messagingDriverLogic.${op}`, ...fields }))),
  );
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = false;
  try {
    run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const rules = {
  ownNumber: true,
  contacts: ["111"],
  groups: ["1203@g.us"],
  readOnly: ["1204@g.us"],
  everyMessage: ["1203@g.us"],
};

check("whatsapp-sent-at-and-time", () => {
  assert.equal(call<number | null>("waSentAt", { seconds: 1735689600 }), 1735689600000);
  assert.equal(call<number | null>("waSentAt", { seconds: null }), null);
  assert.equal(call<string>("waIsoTime", { ms: 1735689600000 }), "2025-01-01T00:00:00.000Z");
});

check("whatsapp-fresh-upsert", () => {
  assert.equal(call<boolean>("waFreshUpsert", { type: "notify", sentMs: 0, openedAt: 1, synced: false, now: 2 }), true);
  assert.equal(
    call<boolean>("waFreshUpsert", {
      type: "append",
      sentMs: 940000,
      openedAt: 1000000,
      synced: false,
      now: 2000000,
    }),
    true,
  );
  assert.equal(
    call<boolean>("waFreshUpsert", {
      type: "append",
      sentMs: 939999,
      openedAt: 1000000,
      synced: false,
      now: 2000000,
    }),
    false,
  );
});

check("whatsapp-context-helpers", () => {
  const content = {
    conversation: "hello",
    imageMessage: { caption: "a photo", contextInfo: { stanzaId: "s1" } },
    contactMessage: { displayName: "Ada", vcard: "BEGIN:VCARD" },
  };
  assert.deepEqual(call("waContextFlags", { content }), {
    extendedText: false,
    image: true,
    video: false,
    document: false,
    audio: false,
    contact: false,
    contactsArray: false,
  });
  assert.deepEqual(call("waContextInfoOfKind", { content, kind: "image" }), { stanzaId: "s1" });
  assert.equal(call("waContextInfoOfKind", { content, kind: null }), null);
  assert.deepEqual(call("waMessageTextFields", { content, contacts: "Ada: +1" }), {
    conversation: "hello",
    extendedText: null,
    imageCaption: "a photo",
    videoCaption: null,
    documentCaption: null,
    contactsText: "Ada: +1",
  });
  assert.deepEqual(call("waContactInputs", { content }), [{ displayName: "Ada", vcard: "BEGIN:VCARD" }]);
});

check("whatsapp-ids-and-copy-levels", () => {
  assert.equal(call<string>("waUserJid", { number: "111" }), "111@s.whatsapp.net");
  assert.equal(call<string | null>("waUserOf", { jid: "111:7@s.whatsapp.net" }), "111");
  assert.equal(call<string | null>("waUserOf", { jid: null }), null);
  assert.equal(call<string>("waNormalizedUser", { jid: "111:7@s.whatsapp.net" }), "111");
  assert.equal(call<string>("waNormalizedUser", { jid: "1234:9@lid" }), "1234");
  const message = {
    messageContextInfo: {
      messageAssociation: { associationType: 10, parentMessageKey: { id: "parent-1" } },
    },
    ephemeralMessage: { message: { conversation: "inner" } },
  };
  assert.deepEqual(call("waFirstCopyLevels", { message }), [
    { secondUpload: true, parentId: "parent-1" },
    { secondUpload: false, parentId: null },
  ]);
});

check("whatsapp-inbound-private-message", () => {
  const base = {
    message: {
      key: { remoteJid: "111@s.whatsapp.net", fromMe: false, id: "m1" },
      message: { conversation: "hello" },
      pushName: "Ann",
      messageTimestamp: 1735689600,
    },
    me: { number: "999", lid: null },
    openedAt: 1735689600000,
    now: 1735689601000,
    rules,
    historyOnly: false,
    sentAtMs: 1735689600000,
    menus: [],
  };
  const need = call<{ need: DynamicRecord }>("waInbound", { ...base, resolved: {} });
  assert.deepEqual(need.need, { text: "hello" });
  const done = call<{ event: DynamicRecord | null; mutations: DynamicRecord[] }>("waInbound", {
    ...base,
    resolved: { otherOpenBotPost: false },
  });
  assert.deepEqual(done.mutations, [
    { kind: "rememberName", userId: "111", name: "Ann" },
    {
      kind: "rememberKey",
      id: "m1",
      facts: { fromMe: false, participant: null, text: "hello" },
    },
    {
      kind: "rememberMessage",
      message: {
        id: "m1",
        chatJid: "111@s.whatsapp.net",
        threadKey: "dm",
        authorId: "111",
        authorName: "Ann",
        text: "hello",
        sentAt: "2025-01-01T00:00:00.000Z",
      },
    },
  ]);
  assert.deepEqual(done.event, {
    type: "message",
    message: {
      dedupKey: "111@s.whatsapp.net:m1",
      platformChannelId: "111@s.whatsapp.net",
      threadKey: "dm",
      target: { platformChannelId: "111@s.whatsapp.net", replyThreadId: null },
      platformMessageId: "m1",
      isDirect: true,
      requiresLink: false,
      authorId: "111",
      text: "hello",
      mentionedUserIds: [],
      files: [],
    },
    chatJid: "111@s.whatsapp.net",
    isGroup: false,
  });
});

check("whatsapp-transport-decisions", () => {
  assert.equal(call<string | null>("waDedupKey", { chat: "111:7@s.whatsapp.net", id: "m1" }), "111@s.whatsapp.net:m1");
  assert.equal(call<string | null>("waDedupKey", { chat: null, id: "m1" }), null);
  assert.deepEqual(call("waTransportState", { state: "open", sinkPresent: true }), {
    forward: true,
    state: "connected",
  });
  assert.deepEqual(call("waTransportState", { state: "stopped", sinkPresent: true }), {
    forward: true,
    state: null,
  });
  assert.equal(call<string>("waTransportInitial", { sessionOpen: true }), "connected");
  assert.equal(call<string>("waTransportInitial", { sessionOpen: false }), "connecting");
  assert.equal(
    call<string>("waTransportUpsert", {
      type: "append",
      sentMs: 800000,
      openedAt: 1000000,
      synced: true,
      now: 2000000,
    }),
    "fresh",
  );
  assert.equal(
    call<string>("waTransportUpsert", {
      type: "append",
      sentMs: 100,
      openedAt: 1000000,
      synced: false,
      now: 2000000,
    }),
    "append",
  );
  assert.equal(
    call<string>("waTransportUpsert", {
      type: "notify",
      sentMs: 100,
      openedAt: 1000000,
      synced: false,
      now: 2000000,
    }),
    "fresh",
  );
});

check("whatsapp-self-chat-limit", () => {
  const allow = call<{ action: string; spans: number[]; pausedUntil: number }>("waSelfChatLimit", {
    at: 1_000_000,
    isCancel: false,
    spans: [],
    pausedUntil: 0,
  });
  assert.equal(allow.action, "allow");
  assert.deepEqual(allow.spans, [100]);
  const cancel = call<{ action: string; spans: number[]; pausedUntil: number }>("waSelfChatLimit", {
    at: 1_000_000,
    isCancel: true,
    spans: [10],
    pausedUntil: 5,
  });
  assert.deepEqual(cancel, { action: "allow", spans: [10], pausedUntil: 5 });
});

check("whatsapp-queue-merge", () => {
  const incoming = {
    text: "world",
    files: [],
    mentionedUserIds: ["b"],
    requiresLink: true,
    platformMessageId: "m2",
    target: { platformChannelId: "c", replyThreadId: null },
  };
  assert.deepEqual(
    call("waQueueStep", {
      pending: {
        text: "hello",
        files: [],
        mentionedUserIds: ["a"],
        requiresLink: false,
        platformMessageId: "m1",
        target: { platformChannelId: "c", replyThreadId: null },
      },
      incoming,
    }),
    {
      action: "merge",
      message: {
        text: "hello\nworld",
        files: [],
        mentionedUserIds: ["a", "b"],
        requiresLink: false,
        platformMessageId: "m2",
        target: { platformChannelId: "c", replyThreadId: null },
      },
    },
  );
  assert.deepEqual(call("waQueueStep", { pending: null, incoming: { ...incoming, files: [{}] } }), {
    action: "direct",
  });
  assert.deepEqual(call("waQueueStep", { pending: { text: "p" }, incoming: { ...incoming, files: [{}] } }), {
    action: "flushDirect",
  });
});

check("whatsapp-connect-helpers", () => {
  assert.deepEqual(
    call("waSenderPolicy", {
      senders: [
        { id: "111", kind: "contact", name: " Ann ", readOnly: true },
        { id: "222", kind: "contact", name: "12345" },
        { id: "g1", kind: "group", everyMessage: true },
        { id: "g2", kind: "group", everyMessage: true, readOnly: true },
      ],
    }),
    {
      names: [
        ["111", "Ann"],
        ["222", ""],
      ],
      groups: ["g1", "g2"],
      readOnly: ["111", "g2"],
      everyMessage: ["g1"],
    },
  );
  assert.deepEqual(call("waNumberForms", { number: "5531988887777" }), ["5531988887777", "553188887777"]);
  assert.deepEqual(call("waNumberForms", { number: "525512345678" }), ["525512345678", "5215512345678"]);
  assert.equal(
    call<string | null>("waContactSenderId", {
      forms: ["111", "alternate"],
      registered: ["alternate@s.whatsapp.net"],
      existing: "111",
      force: false,
    }),
    "alternate",
  );
  assert.equal(
    call<string | null>("waContactSenderId", {
      forms: ["111"],
      registered: [],
      existing: "111",
      force: true,
    }),
    null,
  );
  assert.deepEqual(
    call("waGroupList", {
      groups: [
        { id: "g1", subject: " Alpha " },
        { id: "g2", subject: "" },
        { id: "g3", subject: "\u00a0Año😀" },
      ],
      nameLimit: 4,
    }),
    [
      { id: "g1", name: "Alph" },
      { id: "g2", name: "g2" },
      { id: "g3", name: "Año" },
    ],
  );
  assert.equal(call<string | null>("waFinishDetails", { meId: null, meName: null }), null);
  assert.deepEqual(call("waFinishDetails", { meId: "111:7@s.whatsapp.net", meName: " Ann " }), {
    number: "111",
    workspaceName: "Ann (111)",
  });
});

check("telegram-plans", () => {
  assert.deepEqual(call("tgPlacement", { replyThreadId: "t12:345" }), {
    message_thread_id: 12,
    reply_parameters: { message_id: 345, allow_sending_without_reply: true },
  });
  assert.deepEqual(call("tgPlacement", { replyThreadId: "777" }), {
    reply_parameters: { message_id: 777, allow_sending_without_reply: true },
  });
  assert.equal(call<string>("tgThreadKey", { replyThreadId: null }), "dm");
  assert.equal(call<string>("tgThreadKey", { replyThreadId: "t12:345" }), "t12");
  assert.equal(
    call<string>("tgReplyThreadKey", {
      threadKey: "t12",
      answeredId: 12,
      rememberedThreadKey: "old",
    }),
    "old",
  );
  assert.deepEqual(call("tgMentionIds", { text: "hi \uE000@111\uE000 \uE000@111\uE000" }), ["111"]);
  assert.deepEqual(
    call("tgContentPlan", {
      rendered: "hi \uE000@111\uE000",
      names: [["111", "Ann"]],
      buttons: [{ label: "Yes", action: "accept", token: "tok" }],
    }),
    {
      text: 'hi <a href="tg://user?id=111">Ann</a>',
      replyMarkup: { inline_keyboard: [[{ text: "Yes", callback_data: "a:tok" }]] },
    },
  );
  assert.deepEqual(call("tgReactPlan", { chatId: 1, messageId: 2, reaction: "done", on: true }), {
    method: "setMessageReaction",
    params: { chat_id: 1, message_id: 2, reaction: [{ type: "emoji", emoji: "👌" }] },
  });
  assert.deepEqual(call("tgAddEmojiPlan", { chatId: 1, messageId: 2, emoji: "🌟" }), {
    method: "setMessageReaction",
    params: { chat_id: 1, message_id: 2, reaction: [{ type: "emoji", emoji: "🌟" }] },
  });
  assert.equal(call<boolean>("tgUploadGate", { size: 0, limit: 100 }), true);
  assert.equal(call<boolean>("tgUploadGate", { size: 50, limit: 100 }), false);
  assert.deepEqual(call("tgDownloadGate", { hasFileToken: false, fileSize: 0, maxBytes: 10 }), {
    action: "fail",
    code: "no_file_token",
  });
  assert.deepEqual(call("tgDownloadGate", { hasFileToken: true, fileSize: 11, maxBytes: 10 }), {
    action: "fail",
    code: "file_too_large",
  });
  assert.equal(call<string>("tgAnswerMode", { byteLength: 101, limit: 100 }), "plain");
  assert.equal(
    call<boolean>("tgErrorMatch", {
      phase: "notModified",
      isCallError: true,
      errorCode: 400,
      message: "Bad Request: message is not modified",
    }),
    true,
  );
  assert.deepEqual(
    call("tgRateLimitStep", {
      isCallError: true,
      errorCode: 429,
      retryAfter: 2,
      attempt: 0,
      retries: 3,
      waitLimitS: 60,
      noticeS: 5,
    }),
    { action: "retry", waitS: 2, notice: false },
  );
});

check("slack-helpers", () => {
  assert.deepEqual(call("slackLookupFailure", { kind: "api", code: "ratelimited" }), {
    kind: "api",
    code: "ratelimited",
  });
  assert.deepEqual(call("slackResponseMessages", { response: { messages: [{ ts: "1" }, 4] } }), [{ ts: "1" }]);
  assert.equal(call<string | null>("slackReactionName", { reaction: "done" }), "white_check_mark");
  assert.equal(call<string | null>("slackReactionName", { reaction: "other" }), null);
  assert.equal(call<boolean>("slackIsUserId", { id: "U123" }), true);
  assert.equal(call<boolean>("slackIsUserId", { id: "C123" }), false);
  assert.equal(call<string>("slackMention", { userId: "U123" }), "\uE000@U123\uE000");
  assert.equal(call<boolean>("slackTemporaryLookup", { kind: "connection", code: null }), false);
  assert.equal(call<boolean>("slackTemporaryLookup", { kind: "api", code: "http_500" }), true);
  assert.equal(
    call<string | null>("slackAuthorLabel", {
      message: { user: "UBOT" },
      botUserId: "UBOT",
    }),
    "OpenBot",
  );
  assert.equal(
    call<string | null>("slackAuthorLabel", {
      message: { bot_id: "B1", username: "helper" },
      botUserId: "UBOT",
    }),
    "helper (bot)",
  );
  assert.equal(
    call<string>("slackAuthorName", {
      userId: "U1",
      payload: { user: { profile: { display_name: " Ann " } } },
    }),
    "Ann",
  );
  assert.equal(
    call<string>("slackPlaceName", {
      channelId: "C1",
      payload: { channel: { name: "general" } },
    }),
    "#general",
  );
});

check("slack-native-and-fallback-requests", () => {
  const target = { platformChannelId: "C1", replyThreadId: "123.45" };
  assert.deepEqual(
    call("slackNativeRequest", {
      kind: "post",
      token: "tok",
      origin: "https://slack.com",
      target,
      body: { text: "hello", buttons: [{ action: "accept", label: "Yes", token: "t" }] },
    }),
    {
      token: "tok",
      origin: "https://slack.com",
      channelId: "C1",
      threadId: "123.45",
      text: "hello",
      buttons: [{ action: "accept", label: "Yes", token: "t" }],
      actionIds: { accept: "openbot_accept", decline: "openbot_decline", stop: "openbot_stop" },
    },
  );
  assert.deepEqual(call("slackFallback", { kind: "post", target }), {
    method: "chat.postMessage",
    params: { channel: "C1", thread_ts: "123.45", unfurl_links: false, unfurl_media: false },
  });
  assert.deepEqual(call("slackFallback", { kind: "react", target, messageId: "m1", reaction: "done", on: true }), {
    method: "reactions.add",
    params: { channel: "C1", timestamp: "m1", name: "white_check_mark" },
  });
  assert.deepEqual(
    call("slackFallback", {
      kind: "history",
      channelId: "C1",
      threadKey: "123.45",
      beforeId: "200",
      afterId: "100",
    }),
    {
      method: "conversations.replies",
      params: {
        channel: "C1",
        ts: "123.45",
        latest: "200",
        oldest: "100",
        inclusive: false,
        limit: 100,
      },
    },
  );
});

check("discord-plans-and-chunks", () => {
  assert.deepEqual(
    call("discordPlan", {
      kind: "post",
      guildId: "G1",
      channelId: "C1",
      threadId: "T1",
      text: "hello",
      buttons: [{ action: "accept", label: "Yes", token: "t", style: "primary" }],
      embeds: [{ title: "x" }],
    }),
    {
      op: "createMessage",
      guildId: "G1",
      channelId: "C1",
      content: "hello",
      replyTo: "T1",
      buttons: [{ customId: "openbot:accept:t", label: "Yes", style: "primary" }],
      embeds: [{ title: "x" }],
    },
  );
  assert.deepEqual(
    call("discordPlan", {
      kind: "statusReact",
      guildId: "G1",
      channelId: "C1",
      messageId: "M1",
      reaction: "done",
      on: true,
    }),
    {
      op: "react",
      guildId: "G1",
      channelId: "C1",
      messageId: "M1",
      emoji: "✅",
      on: true,
    },
  );
  assert.equal(
    call("discordPlan", {
      kind: "uploadText",
      guildId: "G1",
      channelId: "C1",
      threadId: null,
      filename: "a.txt",
      markdown: "   ",
    }),
    null,
  );
  assert.deepEqual(
    call("discordPlan", {
      kind: "uploadText",
      guildId: "G1",
      channelId: "C1",
      threadId: "T1",
      filename: "a.txt",
      markdown: "hello",
    }),
    {
      op: "upload",
      guildId: "G1",
      channelId: "C1",
      replyTo: "T1",
      filename: "a.txt",
      content: "hello",
    },
  );
  assert.deepEqual(call<string[]>("discordChunks", { text: "x".repeat(2_000) }), ["x".repeat(1_952), "x".repeat(48)]);
});

const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) process.exit(1);
