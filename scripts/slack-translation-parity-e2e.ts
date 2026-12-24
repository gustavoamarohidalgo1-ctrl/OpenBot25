import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { nativeTranslation } from "../src/backend/native-translation";
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";

import { slackChunksNative, slackPingedUsersNative, slackRouteNative } from "../src/backend/messaging/slack/slack-native";
import { decodeTextField, replyAs, nativeField, nativeResult, decodeNameField, decodeIds } from "../src/backend/messaging/translation-replies";

function omitFalseMention<T extends { mentioned?: boolean }>(message: T): Omit<T, "mentioned"> | T {
  if (message.mentioned !== false) return message;
  const { mentioned: _, ...rest } = message;
  return rest;
}

const { callNativeOnly } = nativeTranslation("slack", "Slack translation", "runs the translation", "Slack");
const translate = messagingTranslationsNative(callNativeOnly);
const plainTextNative = translate("slack.plainText", decodeTextField);
const slackApplyMentionNamesNative = (texts: readonly string[], names: ReadonlyMap<string, string>) =>
  callNativeOnly("applyMentionNames", { texts, names: [...names] }, (value) => replyAs<{ texts: string[] }>(value).texts);
const slackAttachedFilesTextsNative = (filesList: readonly unknown[]) =>
  callNativeOnly("attachedFilesTexts", { filesList }, (value) => replyAs<{ texts: string[] }>(value).texts);
const slackAuthorLabelNative = translate("slack.authorLabel", nativeField("messagingFieldLabel","label"));
const slackAuthorNameNative = translate("slack.authorNameFromProfile", decodeNameField);
const slackEntryTextsNative = (texts: readonly string[], botUserId: string) =>
  callNativeOnly("entryTexts", { texts, botUserId }, replyAs<{ plainTexts: string[]; mentionIds: string[][] }>);
const slackInboundMessageNative = translate(
  "slack.inboundMessage",
  nativeResult("messagingSlackInbound", ({ message }) => message && omitFalseMention(message)),
);
const slackInboundActionNative = translate("slack.inboundAction", nativeField("messagingSlackAction","action"));
const slackMentionIdsNative = translate("slack.mentionIds", decodeIds);
const slackMrkdwnNative = (markdown: string, userMentions = false) =>
  callNativeOnly("mrkdwn", { markdown, userMentions }, (value) => replyAs<{ text: string }>(value).text);
const slackPlaceNameNative = translate("slack.placeNameFromInfo", decodeNameField);
const slackTemporaryLookupNative = translate("slack.temporaryLookup", nativeField("messagingFieldTemporary","temporary"));

const SLACK_CHUNK_CHARACTERS = 3_900;

function slackChunks(text: string, limit = SLACK_CHUNK_CHARACTERS): string[] {
  return chunkMarkdown(text, limit);
}

const EXPECTED: Readonly<Record<string, unknown>> = {
  "inbound-app-mention": {"dedupKey":"C1:1.0","platformChannelId":"C1","threadKey":"1.0","target":{"platformChannelId":"C1","replyThreadId":"1.0"},"platformMessageId":"1.0","isDirect":false,"requiresLink":false,"mentioned":true,"authorId":"U2","text":"hello @U3 @eng #general Ex (https://example.com) <tag>","mentionedUserIds":["U3"],"files":[]},
  "inbound-im": {"dedupKey":"D1:2.0","platformChannelId":"D1","threadKey":"2.0","target":{"platformChannelId":"D1","replyThreadId":"2.0"},"platformMessageId":"2.0","isDirect":true,"requiresLink":false,"authorId":"U2","text":"hi there","mentionedUserIds":[],"files":[]},
  "inbound-thread-follow": {"dedupKey":"C1:2.0","platformChannelId":"C1","threadKey":"1.0","target":{"platformChannelId":"C1","replyThreadId":"1.0"},"platformMessageId":"2.0","isDirect":false,"requiresLink":true,"authorId":"U2","text":"reply text","mentionedUserIds":[],"files":[]},
  "inbound-thread-bot-mentioned-null": null,
  "inbound-thread-leading-other-null": null,
  "inbound-bot-sender-null": null,
  "inbound-self-null": null,
  "inbound-file-share": {"dedupKey":"C1:2.0","platformChannelId":"C1","threadKey":"1.0","target":{"platformChannelId":"C1","replyThreadId":"1.0"},"platformMessageId":"2.0","isDirect":false,"requiresLink":true,"authorId":"U2","text":"see file","mentionedUserIds":[],"files":[{"id":"F1","name":"a.txt","mimeType":"text/plain","size":42,"url":"https://files/a"},{"id":"F2","name":"F2","mimeType":"application/octet-stream","size":0,"url":"https://files/b"}]},
  "inbound-wrong-team-null": null,
  "inbound-subtype-null": null,
  "action-accept": {"type":"approval","decision":"accept","token":"tok1","actorId":"U9","target":{"platformChannelId":"C1","replyThreadId":"5.0"},"platformMessageId":"5.0"},
  "action-decline": {"type":"approval","decision":"decline","token":"tok1","actorId":"U9","target":{"platformChannelId":"C1","replyThreadId":"5.0"},"platformMessageId":"5.0"},
  "action-stop": {"type":"stop","token":"tok1","actorId":"U9","target":{"platformChannelId":"C1","replyThreadId":"5.0"},"platformMessageId":"5.0"},
  "action-unknown-null": null,
  "plain-text": "hi @U2 @group:S1 @here #gen a@b.c x@y.z Label (https://x.y) https://bare.z &lt;",
  "mention-ids": ["U1","U2"],
  "entry-texts-batch": {"plainTexts":["hello @U2","plain words","@U3 #gen @here",""],"mentionIds":[["U2"],[],["U3"],[]]},
  "entry-texts-empty": {"plainTexts":[],"mentionIds":[]},
  "apply-mention-names": ["hi @Ann and @Bob","@U9 unknown","no mentions","@Ann@Bob adjacent","@$&x dollar"],
  "apply-mention-names-empty-map": ["hi @U1 and @U2","@U9 unknown","no mentions","@U1@U2 adjacent","@U3 dollar"],
  "author-name-display": "Ada",
  "author-name-profile-real": "Ada L",
  "author-name-user-real": "User Real",
  "author-name-user-name": "handle",
  "author-name-nonstring-skip": "handle",
  "author-name-fallback-id": "U1",
  "author-name-user-not-record": "U1",
  "place-name-channel": "#general",
  "place-name-empty": "#",
  "place-name-nonstring": "C1",
  "place-name-missing": "C1",
  "author-label-self": "OpenBot",
  "author-label-bot-username": "Rob (bot)",
  "author-label-bot-profile": "Prof (bot)",
  "author-label-bot-null-id": "a bot (bot)",
  "author-label-no-user-username": "Anon (bot)",
  "author-label-nonstring-user": "a bot (bot)",
  "author-label-normal-user": null,
  "temporary-connection": false,
  "temporary-api-http": true,
  "temporary-api-http-429": true,
  "temporary-api-ratelimited": true,
  "temporary-api-internal_error": true,
  "temporary-api-fatal_error": true,
  "temporary-api-service_unavailable": true,
  "temporary-api-request_timeout": true,
  "temporary-api-permanent": false,
  "temporary-api-no-code": true,
  "temporary-other": true,
  "attached-files-batch": ["","","","(Attached files: report.pdf)","(Attached files: spaced name)","(Attached files: line1 line2 line3)","(Attached files: Title Wins)","(Attached files: F9)","(Attached files: F10)","","(Attached files: F11)","(Attached files: FEFF)"],
  "attached-files-empty": [],
  "mrkdwn-render": "*Title*\n*bold* and _it_ and ~gone~ <https://x.y|link> `code **not bold**`\n> quote\n• item one\n```\n**raw**\n```\nafter",
  "mrkdwn-mentions": "hi <@U123> and &lt;@U99|bob&gt; and *<@U123>*",
  "pinged-users": ["U123"],
  "chunks-short": ["short text"],
  "chunks-long-line": ["x".repeat(3_900), "x".repeat(1_100)],
  "chunks-fenced": ["intro\n```\n```", `\`\`\`\n${"y".repeat(3_892)}\n\`\`\``, `\`\`\`\n${"y".repeat(1_108)}\n\`\`\`\noutro`],
  "chunks-default-limit": ["x".repeat(3_900), "x".repeat(1_100)],
  "chunks-empty": [""],
  "chunks-whitespace-current": ["xxxxxxxxxxxx"],
  "chunks-feff-whitespace-current": ["\uFEFF\n\uFEFF\n\uFEFF\n\uFEFF\n\uFEFF", "xxxxxxxxxxxx"],
  "chunks-surrogate-split": ["xxxxxxxxxxx😀yyyyyyy","yyyyyyyyyyyyy"],
  "route-events-bad-json": {"status":400},
  "route-events-not-callback": {"status":200,"rememberEventId":null,"route":"none"},
  "route-events-wrong-app": {"status":404},
  "route-events-missing-app": {"status":404},
  "route-events-mention": {"status":200,"rememberEventId":"ev-2","route":"message","message":{"dedupKey":"C1:1.0","platformChannelId":"C1","threadKey":"1.0","target":{"platformChannelId":"C1","replyThreadId":"1.0"},"platformMessageId":"1.0","isDirect":false,"requiresLink":false,"mentioned":true,"authorId":"U2","text":"hello @U3","mentionedUserIds":["U3"],"files":[]}},
  "route-events-app-uninstalled": {"status":200,"rememberEventId":"ev-3","route":"invalidToken"},
  "route-events-tokens-revoked": {"status":200,"rememberEventId":"ev-4","route":"invalidToken"},
  "route-events-channel-created": {"status":200,"rememberEventId":"ev-5","route":"placeCreated","placeId":"C9"},
  "route-events-channel-created-no-id": {"status":200,"rememberEventId":"ev-6","route":"placeCreated","placeId":null},
  "route-events-bot-sender": {"status":200,"rememberEventId":"ev-7","route":"none"},
  "route-interactivity-missing-payload": {"status":400},
  "route-interactivity-bad-json": {"status":400},
  "route-interactivity-wrong-app": {"status":404},
  "route-interactivity-null-app": {"status":404},
  "route-interactivity-accept": {"status":200,"rememberEventId":null,"route":"action","action":{"type":"approval","decision":"accept","token":"tok1","actorId":"U9","target":{"platformChannelId":"C1","replyThreadId":"5.0"},"platformMessageId":"5.0"}},
  "route-interactivity-no-app-id": {"status":200,"rememberEventId":null,"route":"action","action":{"type":"approval","decision":"accept","token":"tok1","actorId":"U9","target":{"platformChannelId":"C1","replyThreadId":"5.0"},"platformMessageId":"5.0"}},
  "route-interactivity-unknown-action": {"status":200,"rememberEventId":null,"route":"none"},
};

const OUT = resolve(import.meta.dirname, "../.openbot-build/slack-translation-parity-e2e");

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });

  const cases: string[] = [];
  const check = async (label: string, actual: Promise<unknown>) => {
    assert.ok(Object.hasOwn(EXPECTED, label), `${label} has no expected value`);
    assert.deepEqual(await actual, EXPECTED[label], `${label} differs`);
    cases.push(label);
  };

  const mentionPayload = {
    team_id: "T1",
    event: {
      type: "app_mention",
      channel: "C1",
      ts: "1.0",
      user: "U2",
      text: "<@UBOT> hello <@U3|x> <!subteam^S1|@eng> <#C2|general> <https://example.com|Ex> &lt;tag&gt;",
      thread_ts: "1.0",
    },
  };

  const imPayload = {
    team_id: "T1",
    event: { type: "message", channel_type: "im", channel: "D1", ts: "2.0", user: "U2", text: "hi there" },
  };

  const threadPayload = {
    team_id: "T1",
    event: {
      type: "message",
      channel: "C1",
      ts: "2.0",
      thread_ts: "1.0",
      user: "U2",
      text: "reply text",
    },
  };

  const botMentionedPayload = {
    ...threadPayload,
    event: { ...threadPayload.event, text: "see <@UBOT> this" },
  };

  const leadingOtherPayload = {
    ...threadPayload,
    event: { ...threadPayload.event, text: "<@U9> hi" },
  };

  const botSenderPayload = {
    ...imPayload,
    event: { ...imPayload.event, bot_id: "B1" },
  };

  const selfPayload = {
    ...imPayload,
    event: { ...imPayload.event, user: "UBOT" },
  };

  const fileSharePayload = {
    team_id: "T1",
    event: {
      type: "message",
      subtype: "file_share",
      channel: "C1",
      ts: "2.0",
      thread_ts: "1.0",
      user: "U2",
      text: "see file",
      files: [
        { id: "F1", name: "a.txt", mimetype: "text/plain", size: 42, url_private_download: "https://files/a" },
        { id: "F2", url_private_download: "https://files/b" },
        { name: "no-id-or-url" },
      ],
    },
  };

  const changedPayload = {
    ...imPayload,
    event: { ...imPayload.event, subtype: "message_changed" },
  };

  await check("inbound-app-mention", runCauseEffect(slackInboundMessageNative(mentionPayload, "T1", "UBOT")));
  await check("inbound-im", runCauseEffect(slackInboundMessageNative(imPayload, "T1", "UBOT")));
  await check("inbound-thread-follow", runCauseEffect(slackInboundMessageNative(threadPayload, "T1", "UBOT")));
  await check("inbound-thread-bot-mentioned-null", runCauseEffect(slackInboundMessageNative(botMentionedPayload, "T1", "UBOT")));
  await check("inbound-thread-leading-other-null", runCauseEffect(slackInboundMessageNative(leadingOtherPayload, "T1", "UBOT")));
  await check("inbound-bot-sender-null", runCauseEffect(slackInboundMessageNative(botSenderPayload, "T1", "UBOT")));
  await check("inbound-self-null", runCauseEffect(slackInboundMessageNative(selfPayload, "T1", "UBOT")));
  await check("inbound-file-share", runCauseEffect(slackInboundMessageNative(fileSharePayload, "T1", "UBOT")));
  await check("inbound-wrong-team-null", runCauseEffect(slackInboundMessageNative(mentionPayload, "T-other", "UBOT")));
  await check("inbound-subtype-null", runCauseEffect(slackInboundMessageNative(changedPayload, "T1", "UBOT")));

  const actionPayload = (actionId: string) => ({
    type: "block_actions",
    team: { id: "T1" },
    user: { id: "U9" },
    channel: { id: "C1" },
    message: { ts: "5.0", thread_ts: "5.0" },
    actions: [{ action_id: actionId, value: "tok1" }],
  });
  for (const [label, actionId] of [
    ["action-accept", "openbot_accept"],
    ["action-decline", "openbot_decline"],
    ["action-stop", "openbot_stop"],
    ["action-unknown-null", "openbot_other"],
  ] as const) {
    await check(label, runCauseEffect(slackInboundActionNative(actionPayload(actionId), "T1")));
  }

  const plainInput =
    "<@UBOT> hi <@U2|bob> <!subteam^S1> <!here> <#C2|gen> <mailto:a@b.c|a@b.c> <mailto:x@y.z> <https://x.y|Label> <https://bare.z> &amp;lt;";
  await check("plain-text", runCauseEffect(plainTextNative(plainInput, "UBOT")));
  const mentionText = "<@U1> <@U2|x> <@U1> <@UBOT> plain";
  await check(
    "mention-ids",
    runCauseEffect(slackMentionIdsNative(mentionText, "UBOT")),
  );

  const entryTexts = ["<@UBOT> hello <@U2>", "plain words", "<@U3|x> <#C1|gen> <!here>", ""];
  await check("entry-texts-batch", runCauseEffect(slackEntryTextsNative(entryTexts, "UBOT")));
  await check("entry-texts-empty", runCauseEffect(slackEntryTextsNative([], "UBOT")));
  const namedTexts = ["hi @U1 and @U2", "@U9 unknown", "no mentions", "@U1@U2 adjacent", "@U3 dollar"];
  const mentionNameMap = new Map([
    ["U1", "Ann"],
    ["U2", "Bob"],
    ["U3", "$&x"],
  ]);
  await check("apply-mention-names", runCauseEffect(slackApplyMentionNamesNative(namedTexts, mentionNameMap)));
  await check("apply-mention-names-empty-map", runCauseEffect(slackApplyMentionNamesNative(namedTexts, new Map())));

  const checkAuthorName = async (label: string, payload: DynamicRecord, userId: string) => {
    await check(
      label,
      runCauseEffect(slackAuthorNameNative(payload, userId)),
    );
  };
  await checkAuthorName(
    "author-name-display",
    { user: { profile: { display_name: "  Ada  ", real_name: "Ada L" }, real_name: "X", name: "y" } },
    "U1",
  );
  await checkAuthorName(
    "author-name-profile-real",
    { user: { profile: { display_name: "   ", real_name: "  Ada L " }, real_name: "X" } },
    "U1",
  );
  await checkAuthorName("author-name-user-real", { user: { real_name: "User Real", name: "y" } }, "U1");
  await checkAuthorName("author-name-user-name", { user: { name: "handle" } }, "U1");
  await checkAuthorName(
    "author-name-nonstring-skip",
    { user: { profile: { display_name: 123 }, name: "handle" } },
    "U1",
  );
  await checkAuthorName("author-name-fallback-id", { user: { profile: {} } }, "U1");
  await checkAuthorName("author-name-user-not-record", { user: "nope" }, "U1");
  const checkPlaceName = async (label: string, payload: DynamicRecord, channelId: string) => {
    await check(
      label,
      runCauseEffect(slackPlaceNameNative(payload, channelId)),
    );
  };
  await checkPlaceName("place-name-channel", { channel: { name: "general" } }, "C1");
  await checkPlaceName("place-name-empty", { channel: { name: "" } }, "C1");
  await checkPlaceName("place-name-nonstring", { channel: { name: 5 } }, "C1");
  await checkPlaceName("place-name-missing", {}, "C1");
  const checkAuthorLabel = async (label: string, message: DynamicRecord) => {
    await check(label, runCauseEffect(slackAuthorLabelNative(message, "UBOT")));
  };
  await checkAuthorLabel("author-label-self", { user: "UBOT" });
  await checkAuthorLabel("author-label-bot-username", { user: "U1", bot_id: "B1", username: "Rob" });
  await checkAuthorLabel("author-label-bot-profile", { user: "U1", bot_id: "B1", bot_profile: { name: "Prof" } });
  await checkAuthorLabel("author-label-bot-null-id", { user: "U1", bot_id: null });
  await checkAuthorLabel("author-label-no-user-username", { username: "Anon" });
  await checkAuthorLabel("author-label-nonstring-user", { user: 123 });
  await checkAuthorLabel("author-label-normal-user", { user: "U2" });

  const checkTemporary = async (label: string, failure: { kind: string; code: string | null }) => {
    await check(label, runCauseEffect(slackTemporaryLookupNative(failure)));
  };
  await checkTemporary("temporary-connection", { kind: "connection", code: null });
  await checkTemporary("temporary-api-http", { kind: "api", code: "http_500" });
  await checkTemporary("temporary-api-http-429", { kind: "api", code: "http_429" });
  for (const code of ["ratelimited", "internal_error", "fatal_error", "service_unavailable", "request_timeout"]) {
    await checkTemporary(`temporary-api-${code}`, { kind: "api", code });
  }
  await checkTemporary("temporary-api-permanent", { kind: "api", code: "channel_not_found" });
  await checkTemporary("temporary-api-no-code", { kind: "api", code: null });
  await checkTemporary("temporary-other", { kind: "other", code: null });

  const attachedLists: unknown[] = [
    undefined,
    "not-an-array",
    [],
    [{ name: "report.pdf" }],
    [{ name: "  spaced name  " }],
    [{ name: "line1\r\nline2\nline3" }],
    [{ name: "", title: "Title Wins" }],
    [{ name: "   ", title: "  ", id: "F9" }],
    [{ name: 42, title: null, id: "F10" }],
    [{ other: "x" }],
    ["not-a-record", { id: "F11" }],
    [{ name: "\uFEFFFEFF" }],
  ];
  await check(
    "attached-files-batch",
    runCauseEffect(slackAttachedFilesTextsNative(attachedLists)),
  );
  await check("attached-files-empty", runCauseEffect(slackAttachedFilesTextsNative([])));

  const renderInput =
    "# Title\n**bold** and *it* and ~~gone~~ [link](https://x.y) `code **not bold**`\n> quote\n- item one\n```ts\n**raw**\n```\nafter";
  await check("mrkdwn-render", runCauseEffect(slackMrkdwnNative(renderInput)));
  const mentionRender = "hi <@U123> and <@U99|bob> and **<@U123>**";
  await check(
    "mrkdwn-mentions",
    runCauseEffect(slackMrkdwnNative(mentionRender, true)),
  );
  await check("pinged-users", runCauseEffect(slackPingedUsersNative(mentionRender)));

  const checkChunks = async (label: string, text: string, limit = SLACK_CHUNK_CHARACTERS) => {
    await check(label, runCauseEffect(slackChunksNative(text, limit)));
    assert.deepEqual(slackChunks(text, limit), EXPECTED[label], `${label} differs in the shared chunks`);
  };
  await checkChunks("chunks-short", "short text");
  await checkChunks("chunks-long-line", "x".repeat(5_000));
  await checkChunks("chunks-fenced", `intro\n\`\`\`\n${"y".repeat(5_000)}\n\`\`\`\noutro`);
  await checkChunks("chunks-empty", "");
  await checkChunks("chunks-whitespace-current", ["   ", "   ", "   ", "   ", "   ", "xxxxxxxxxxxx"].join("\n"), 20);
  await checkChunks(
    "chunks-feff-whitespace-current",
    ["\uFEFF", "\uFEFF", "\uFEFF", "\uFEFF", "\uFEFF", "xxxxxxxxxxxx"].join("\n"),
    20,
  );
  await checkChunks("chunks-surrogate-split", `${"x".repeat(11)}😀${"y".repeat(20)}`, 20);
  await check("chunks-default-limit", runCauseEffect(slackChunksNative("x".repeat(5_000))));

  const checkRoute = async (label: string, text: string, kind: "events" | "interactivity") => {
    await check(
      label,
      runCauseEffect(slackRouteNative(text, kind, "A1", "T1", "UBOT")),
    );
  };
  const routeBody = (body: unknown) => JSON.stringify(body);
  const mentionEvent = {
    type: "app_mention",
    channel: "C1",
    ts: "1.0",
    user: "U2",
    text: "<@UBOT> hello <@U3|x>",
  };
  await checkRoute("route-events-bad-json", "not json", "events");
  await checkRoute("route-events-not-callback", routeBody({ type: "url_verification", challenge: "x" }), "events");
  await checkRoute(
    "route-events-wrong-app",
    routeBody({ type: "event_callback", api_app_id: "A9", event_id: "ev-wrong", event: mentionEvent }),
    "events",
  );
  await checkRoute(
    "route-events-missing-app",
    routeBody({ type: "event_callback", event_id: "ev-missing", team_id: "T1", event: mentionEvent }),
    "events",
  );
  await checkRoute(
    "route-events-mention",
    routeBody({ type: "event_callback", api_app_id: "A1", event_id: "ev-2", team_id: "T1", event: mentionEvent }),
    "events",
  );
  await checkRoute(
    "route-events-app-uninstalled",
    routeBody({
      type: "event_callback",
      api_app_id: "A1",
      event_id: "ev-3",
      event: { type: "app_uninstalled" },
    }),
    "events",
  );
  await checkRoute(
    "route-events-tokens-revoked",
    routeBody({
      type: "event_callback",
      api_app_id: "A1",
      event_id: "ev-4",
      event: { type: "tokens_revoked" },
    }),
    "events",
  );
  await checkRoute(
    "route-events-channel-created",
    routeBody({
      type: "event_callback",
      api_app_id: "A1",
      event_id: "ev-5",
      event: { type: "channel_created", channel: { id: "C9" } },
    }),
    "events",
  );
  await checkRoute(
    "route-events-channel-created-no-id",
    routeBody({
      type: "event_callback",
      api_app_id: "A1",
      event_id: "ev-6",
      event: { type: "channel_created", channel: {} },
    }),
    "events",
  );
  await checkRoute(
    "route-events-bot-sender",
    routeBody({
      type: "event_callback",
      api_app_id: "A1",
      event_id: "ev-7",
      team_id: "T1",
      event: { ...mentionEvent, bot_id: "B1" },
    }),
    "events",
  );
  const routeActionPayload = (extra: { api_app_id?: string | null }) =>
    `payload=${encodeURIComponent(
      JSON.stringify({
        type: "block_actions",
        team: { id: "T1" },
        user: { id: "U9" },
        channel: { id: "C1" },
        message: { ts: "5.0", thread_ts: "5.0" },
        actions: [{ action_id: "openbot_accept", value: "tok1" }],
        ...extra,
      }),
    )}`;
  await checkRoute("route-interactivity-missing-payload", "foo=bar", "interactivity");
  await checkRoute("route-interactivity-bad-json", "payload=notjson", "interactivity");
  await checkRoute("route-interactivity-wrong-app", routeActionPayload({ api_app_id: "A9" }), "interactivity");
  await checkRoute("route-interactivity-null-app", routeActionPayload({ api_app_id: null }), "interactivity");
  await checkRoute("route-interactivity-accept", routeActionPayload({ api_app_id: "A1" }), "interactivity");
  await checkRoute("route-interactivity-no-app-id", routeActionPayload({}), "interactivity");
  await checkRoute(
    "route-interactivity-unknown-action",
    `payload=${encodeURIComponent(
      JSON.stringify({
        type: "block_actions",
        api_app_id: "A1",
        team: { id: "T1" },
        user: { id: "U9" },
        channel: { id: "C1" },
        message: { ts: "5.0" },
        actions: [{ action_id: "other_thing", value: "tok1" }],
      }),
    )}`,
    "interactivity",
  );

  const report = { ok: true, cases, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, scenariosEqual: true, cases })}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
