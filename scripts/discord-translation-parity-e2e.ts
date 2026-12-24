import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  DISCORD_CUSTOM_ID_PREFIX,
  type DiscordChannelList,
  type DiscordInboundAttachment,
  type DiscordInboundMessage,
  decodeDiscordChannels,
  decodeDiscordHistory,
  decodeDiscordMessageId,
  decodeDiscordName,
  decodeDiscordRoles,
} from "@openbot/contracts/signal-protocol/discord-api";

import { runCauseEffect } from "../src/backend/effect-boundary";
import {
  discordHistoryDecodeNative,
  discordInboundActionNative,
  discordInboundMessageNative,
  discordMessageIdDecodeNative,
  discordNameDecodeNative,
  discordRolesDecodeNative,
  discordRouteNative,
} from "../src/backend/messaging/discord/discord-native";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";
import { decodeIds, decodeTextField, matchingStrings, nativeField, nativeResult } from "../src/backend/messaging/translation-replies";
import type { NativeRecord } from "../src/backend/native-protocol-types";

import { nativeTranslation } from "../src/backend/native-translation";

type DiscordContextItem = NativeRecord<"DiscordContextItem", [
  DiscordInboundAttachment
]>;

type DiscordPlaceInput = NativeRecord<"DiscordPlaceInput">;

type DiscordPlacesMap = NativeRecord<"DiscordPlacesMap">;

const { callNativeOnly } = nativeTranslation("discord", "Discord translation", "runs the translation", "Discord");

const payloadDecoder = <T>(method: string, decode: (value: unknown) => T | undefined) => (payload: unknown) => callNativeOnly<T>(method, { payload }, decode);

const discordChannelsDecodeNative = payloadDecoder<DiscordChannelList>("channelsDecode", nativeResult("messagingDiscordChannels"));

const decodeReply = <T>(value: unknown): T | undefined => {
  if (value === undefined)
    return undefined;
  const text = JSON.stringify(value);
  if (text === undefined)
    return undefined;
  const decoded: T = JSON.parse(text);
  return decoded;
};

const discordChunksNative = (text: string, limit?: number) => callNativeOnly<string[]>("chunks", limit === undefined ? { text } : { text, limit }, (value) => decodeReply<{
  readonly chunks: string[];
}>(value)?.chunks);

const discordContextTextNative = (text: string, attachments: readonly DiscordInboundAttachment[], embeds: readonly string[], forwarded: boolean) => callNativeOnly("contextText", { text, attachments, embeds, forwarded }, decodeTextField);

const discordContextTextsNative = (items: readonly DiscordContextItem[]) => callNativeOnly("contextTexts", { items }, nativeField("messagingFieldTexts", "texts"));

const translate = messagingTranslationsNative(callNativeOnly, { prefix: DISCORD_CUSTOM_ID_PREFIX });

const discordInboundFileNative = translate("discord.inboundFile", nativeField("messagingDiscordFile", "file"));

const discordInboundFilesBatchNative = (lists: readonly (readonly DiscordInboundAttachment[])[]) => callNativeOnly("inboundFilesBatch", { lists }, nativeField("messagingDiscordFileLists", "files"));

const discordLeftOutNoteNative = translate("discord.leftOutNote", nativeField("messagingFieldNote", "note"));

const discordMentionIdsBatchNative = (texts: readonly string[]) => callNativeOnly("mentionIdsBatch", { texts: [...texts] }, decodeIds);

const discordMentionIdsNative = translate("discord.mentionIds", decodeIds);

const discordPlacesMapNative = translate("discord.placesMap", nativeResult("messagingDiscordPlacesMap"));

const discordPlainTextNative = translate("discord.plainText", decodeTextField);

const discordPostAnswerEditNative = translate("discord.postAnswerEdit", nativeField("messagingDiscordAnswerEdit", "action"));

const discordPostAnswerStartNative = translate("discord.postAnswerStart", nativeField("messagingDiscordAnswerStart", "action"));

const discordRefusedNative = (isApiError: boolean, code: string | null, possiblyPostedCodes?: readonly string[], httpPrefix?: string) => callNativeOnly<boolean>("refusedStep", { isApiError, code, ...(possiblyPostedCodes === undefined ? {} : { possiblyPostedCodes: [...possiblyPostedCodes] }), ...(httpPrefix === undefined ? {} : { httpPrefix }) }, nativeField("messagingFieldRefused", "refused"));

const discordSortedIdsNative = (ids: readonly string[]) => callNativeOnly("sortedIds", { ids: [...ids] }, matchingStrings("ids", ids));

const { resolveBinary: resolveDiscordBinary } = nativeTranslation("discord", "Discord translation", "runs the translation", "Discord");

export function discordOmittedPlacesText(count: number): string {
  return `This server has ${count} more places that this list leaves out: the oldest threads first. messaging_post also takes the id of a place that is not listed, such as the last number of its Discord link. messaging_history reads only listed places.`;
}

export function discordPostAnswerStartDecision(hasReplace: boolean): "edit" | "post" {
  return hasReplace ? "edit" : "post";
}

export function discordPostAnswerEditDecision(success: boolean): "keep" | "deleteAndPost" {
  return success ? "keep" : "deleteAndPost";
}

export function discordRefusedDecision(
  isApiError: boolean,
  code: string | null,
  possiblyPostedCodes: readonly string[],
  httpPrefix: string,
): boolean {
  return isApiError && code !== null && !possiblyPostedCodes.includes(code) && !code.startsWith(httpPrefix);
}

export function discordPlacesMap(channels: readonly DiscordPlaceInput[], omitted: number): DiscordPlacesMap {
  return {
    places: channels.map((channel) => ({
      id: channel.id,
      name: channel.kind === "channel" ? `#${channel.name}` : channel.name,
      kind: channel.kind,
    })),
    note: omitted > 0 ? discordOmittedPlacesText(omitted) : null,
  };
}

export function discordLeftOutNote(count: number): string {
  const messages =
    count === 1
      ? "1 message of this channel has no text or files that OpenBot can read, so it is left out."
      : `${count} messages of this channel have no text or files that OpenBot can read, so they are left out.`;
  return `${messages} Possible causes: Discord gives OpenBot the text of a message only when the message mentions OpenBot, or the message is a system message, such as a member join. A person can mention OpenBot in a message so that OpenBot can read it.`;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/discord-translation-parity-e2e");

const attachmentA: DiscordInboundAttachment = {
  id: "F1",
  filename: "a.png",
  contentType: "image/png",
  size: 42,
  url: "https://cdn/a",
};
const attachmentB: DiscordInboundAttachment = {
  id: "F2",
  filename: "b.txt",
  contentType: null,
  size: 7,
  url: "https://cdn/b",
};

const plainMessage: DiscordInboundMessage = {
  id: "100",
  channelId: "C1",
  authorId: "U1",
  authorName: "Ann",
  authorRoleIds: ["R1", "R2"],
  content: "hi <@U2> and <@&R9> <#C9> <a:wave:123>",
  replyTo: null,
  attachments: [attachmentA, attachmentB],
  sentAt: "2026-01-01T00:00:00.000Z",
};

const replyMessage: DiscordInboundMessage = {
  ...plainMessage,
  id: "101",
  content: "reply here",
  replyTo: {
    messageId: "90",
    authorIsBot: true,
    rootId: "80",
    quote: {
      authorId: "U5",
      authorName: "Bob",
      content: "see <@U7>",
      sentAt: "2026-01-01T00:00:00.000Z",
      attachments: [attachmentB],
      embeds: ["embed text <@U8>"],
      forwarded: true,
    },
  },
};

const replyHumanMessage: DiscordInboundMessage = {
  ...replyMessage,
  id: "102",
  replyTo: {
    messageId: "90",
    authorIsBot: false,
    rootId: "80",
    quote: null,
  },
};

const EXPECTED: Readonly<Record<string, unknown>> = {
  "inbound-plain": {
    "dedupKey": "C1:100",
    "platformChannelId": "C1",
    "threadKey": "100",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "100"
    },
    "platformMessageId": "100",
    "isDirect": false,
    "requiresLink": false,
    "authorId": "U1",
    "text": "hi <@U2> and <@&R9> <#C9> :wave:",
    "mentionedUserIds": [],
    "files": [
      {
        "id": "F1",
        "name": "a.png",
        "mimeType": "image/png",
        "size": 42,
        "url": "https://cdn/a"
      },
      {
        "id": "F2",
        "name": "b.txt",
        "mimeType": "application/octet-stream",
        "size": 7,
        "url": "https://cdn/b"
      }
    ],
    "authorRoleIds": [
      "R1",
      "R2"
    ],
    "replyTo": null
  },
  "inbound-reply-bot-quote": {
    "dedupKey": "C1:101",
    "platformChannelId": "C1",
    "threadKey": "80",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "80"
    },
    "platformMessageId": "101",
    "isDirect": false,
    "requiresLink": false,
    "authorId": "U1",
    "text": "reply here",
    "mentionedUserIds": [],
    "files": [
      {
        "id": "F1",
        "name": "a.png",
        "mimeType": "image/png",
        "size": 42,
        "url": "https://cdn/a"
      },
      {
        "id": "F2",
        "name": "b.txt",
        "mimeType": "application/octet-stream",
        "size": 7,
        "url": "https://cdn/b"
      },
      {
        "id": "F2",
        "name": "b.txt",
        "mimeType": "application/octet-stream",
        "size": 7,
        "url": "https://cdn/b"
      }
    ],
    "authorRoleIds": [
      "R1",
      "R2"
    ],
    "replyTo": {
      "authorName": "Bob",
      "text": "(Forwarded message)\nsee <@U7>\n(Attached files: b.txt)\n(Embed)\nembed text <@U8>",
      "mentionedUserIds": [],
      "sentAt": "2026-01-01T00:00:00.000Z"
    }
  },
  "inbound-reply-human": {
    "dedupKey": "C1:102",
    "platformChannelId": "C1",
    "threadKey": "102",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "102"
    },
    "platformMessageId": "102",
    "isDirect": false,
    "requiresLink": false,
    "authorId": "U1",
    "text": "reply here",
    "mentionedUserIds": [],
    "files": [
      {
        "id": "F1",
        "name": "a.png",
        "mimeType": "image/png",
        "size": 42,
        "url": "https://cdn/a"
      },
      {
        "id": "F2",
        "name": "b.txt",
        "mimeType": "application/octet-stream",
        "size": 7,
        "url": "https://cdn/b"
      }
    ],
    "authorRoleIds": [
      "R1",
      "R2"
    ],
    "replyTo": null
  },
  "action-accept": {
    "type": "approval",
    "decision": "accept",
    "token": "tok1",
    "actorId": "U9",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "90"
    },
    "platformMessageId": "100",
    "replyHandle": "I1"
  },
  "action-decline": {
    "type": "approval",
    "decision": "decline",
    "token": "tok1",
    "actorId": "U9",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "90"
    },
    "platformMessageId": "100",
    "replyHandle": "I1"
  },
  "action-stop": {
    "type": "stop",
    "token": "tok1",
    "actorId": "U9",
    "target": {
      "platformChannelId": "C1",
      "replyThreadId": "90"
    },
    "platformMessageId": "100",
    "replyHandle": "I1"
  },
  "action-bad-prefix-null": null,
  "action-extra-part-null": null,
  "action-empty-token-null": null,
  "mention-ids": [],
  "mention-ids-batch": [],
  "plain-text": "<@U1> <@!U2> <@&R3> <#C4> :wave: <em:smile:999>  spaced",
  "context-text": "(Forwarded message)\nhello\n(Attached files: a.png)\n(Embed)\nembed <@U5>",
  "context-text-forwarded-empty": "(Forwarded message: Discord did not give its text or files)",
  "context-texts-batch": [
    "hi <@U1>\n(Attached files: a.png)",
    "(Forwarded message: Discord did not give its text or files)"
  ],
  "inbound-file": {
    "id": "F2",
    "name": "b.txt",
    "mimeType": "application/octet-stream",
    "size": 7,
    "url": "https://cdn/b"
  },
  "inbound-files-batch": [
    [
      {
        "id": "F1",
        "name": "a.png",
        "mimeType": "image/png",
        "size": 42,
        "url": "https://cdn/a"
      }
    ],
    [
      {
        "id": "F2",
        "name": "b.txt",
        "mimeType": "application/octet-stream",
        "size": 7,
        "url": "https://cdn/b"
      },
      {
        "id": "F1",
        "name": "a.png",
        "mimeType": "image/png",
        "size": 42,
        "url": "https://cdn/a"
      }
    ]
  ],
  "chunks-long-line": [
    "x".repeat(1952),
    "x".repeat(1952),
    "x".repeat(1096)
  ],
  "chunks-fence-small-limit": [
    "```\ncode line\n```",
    "```\n```\nafter"
  ],
  "chunks-whitespace-current": [
    "   \n   \n   \n   \n   \nxxxxxxxxxxxx"
  ],
  "chunks-feff-whitespace-current": [
    "﻿\n﻿\n﻿\n﻿\n﻿\nxxxxxxxxxxxx"
  ],
  "chunks-surrogate-split": [
    "xxxxxxxxxxx",
    "😀yyyyyyyyyy",
    "yyyyyyyyyy"
  ],
  "route-removed-false": "invalidToken",
  "route-removed-true": "invalidToken",
  "route-interaction-false": "parseInteraction",
  "route-interaction-true": "skip",
  "route-message-false": "parseMessage",
  "route-message-true": "skip",
  "route-other-false": "parseMessage",
  "route-other-true": "skip",
  "sorted-ids-empty": [],
  "sorted-ids-single": [
    "42"
  ],
  "sorted-ids-already": [
    "1",
    "2",
    "30"
  ],
  "sorted-ids-reversed": [
    "1",
    "2",
    "30"
  ],
  "sorted-ids-numeric-not-lexicographic": [
    "2",
    "9",
    "10",
    "100"
  ],
  "sorted-ids-large": [
    "18446744073709551615",
    "18446744073709551616",
    "9999999999999999999999"
  ],
  "sorted-ids-duplicates": [
    "3",
    "3",
    "5",
    "5"
  ]
};

function recorded(label: string): unknown {
  assert.ok(label in EXPECTED, `${label} has no recorded result`);
  return EXPECTED[label];
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const binary = resolveDiscordBinary();
  assert.ok(binary, "openbot-discord binary not found. Run cargo build for the crate first.");
  const cases: string[] = [];
  const check = async (label: string, actual: Promise<unknown>, expected: unknown) => {
    assert.deepEqual(await actual, expected, `${label} differs`);
    cases.push(label);
  };
  const nullWhenRefused = (actual: Promise<unknown>) => actual.catch(() => null);

  await check(
    "inbound-plain",
    runCauseEffect(discordInboundMessageNative(plainMessage)),
    recorded("inbound-plain"),
  );
  await check(
    "inbound-reply-bot-quote",
    runCauseEffect(discordInboundMessageNative(replyMessage)),
    recorded("inbound-reply-bot-quote"),
  );
  await check(
    "inbound-reply-human",
    runCauseEffect(discordInboundMessageNative(replyHumanMessage)),
    recorded("inbound-reply-human"),
  );

  const interaction = (customId: string) => ({
    id: "I1",
    channelId: "C1",
    messageId: "100",
    replyToId: "90",
    userId: "U9",
    customId,
  });
  for (const [label, customId] of [
    ["action-accept", "openbot:accept:tok1"],
    ["action-decline", "openbot:decline:tok1"],
    ["action-stop", "openbot:stop:tok1"],
    ["action-bad-prefix-null", "other:accept:tok1"],
    ["action-extra-part-null", "openbot:accept:tok1:extra"],
    ["action-empty-token-null", "openbot:accept:"],
  ] as const) {
    await check(
      label,
      runCauseEffect(discordInboundActionNative(interaction(customId))),
      recorded(label),
    );
  }

  const mentionText = "<@U1> <@!U2> <@U1> plain <@U3>";
  await check("mention-ids", runCauseEffect(discordMentionIdsNative(mentionText)), recorded("mention-ids"));
  const batchTexts = ["<@U1> <@U2>", "<@U2> <@U3>"];
  await check(
    "mention-ids-batch",
    runCauseEffect(discordMentionIdsBatchNative(batchTexts)),
    recorded("mention-ids-batch"),
  );
  const plainInput = "<@U1> <@!U2> <@&R3> <#C4> <a:wave:123> <em:smile:999>  spaced  ";
  await check("plain-text", runCauseEffect(discordPlainTextNative(plainInput)), recorded("plain-text"));
  await check(
    "context-text",
    runCauseEffect(discordContextTextNative("hello", [attachmentA], ["embed <@U5>"], true)),
    recorded("context-text"),
  );
  await check(
    "context-text-forwarded-empty",
    runCauseEffect(discordContextTextNative("", [], [], true)),
    recorded("context-text-forwarded-empty"),
  );
  const contextItems: DiscordContextItem[] = [
    { content: "hi <@U1>", attachments: [attachmentA], embeds: [], forwarded: false },
    { content: "", attachments: [], embeds: [], forwarded: true },
  ];
  await check(
    "context-texts-batch",
    runCauseEffect(discordContextTextsNative(contextItems)),
    recorded("context-texts-batch"),
  );
  await check("inbound-file", runCauseEffect(discordInboundFileNative(attachmentB)), recorded("inbound-file"));
  const fileLists = [[attachmentA], [attachmentB, attachmentA]];
  await check(
    "inbound-files-batch",
    runCauseEffect(discordInboundFilesBatchNative(fileLists)),
    recorded("inbound-files-batch"),
  );

  const checkChunks = async (label: string, text: string, limit: number) => {
    await check(label, runCauseEffect(discordChunksNative(text, limit)), label in EXPECTED ? recorded(label) : chunkMarkdown(text, limit));
  };
  await checkChunks("chunks-empty", "", 20);
  await checkChunks("chunks-short", "short text", 20);
  await checkChunks("chunks-long-line", "x".repeat(5_000), 1_960);
  await checkChunks("chunks-fenced", `intro\n\`\`\`\n${"y".repeat(5_000)}\n\`\`\`\noutro`, 1_960);
  await checkChunks("chunks-fence-small-limit", "```\ncode line\n```\nafter", 20);
  await checkChunks("chunks-whitespace-current", ["   ", "   ", "   ", "   ", "   ", "xxxxxxxxxxxx"].join("\n"), 20);
  await checkChunks(
    "chunks-feff-whitespace-current",
    ["\uFEFF", "\uFEFF", "\uFEFF", "\uFEFF", "\uFEFF", "xxxxxxxxxxxx"].join("\n"),
    20,
  );
  await checkChunks("chunks-surrogate-split", `${"x".repeat(11)}😀${"y".repeat(20)}`, 20);

  const tsNameDecode = (payload: unknown): string | null => {
    try {
      return decodeDiscordName(payload);
    } catch {
      return null;
    }
  };
  for (const [label, payload] of [
    ["name-decode-ok", { name: "Ann" }],
    ["name-decode-empty", { name: "" }],
    ["name-decode-spaces", { name: "  spaces  " }],
    ["name-decode-missing", {}],
    ["name-decode-nonstring", { name: 123 }],
    ["name-decode-string-payload", "Ann"],
    ["name-decode-null", null],
  ] as const) {
    await check(label, nullWhenRefused(runCauseEffect(discordNameDecodeNative(payload))), tsNameDecode(payload));
  }
  for (const kind of ["removed", "interaction", "message", "other"]) {
    for (const duplicate of [false, true]) {
      await check(
        `route-${kind}-${duplicate}`,
        runCauseEffect(discordRouteNative(kind, duplicate)),
        recorded(`route-${kind}-${duplicate}`),
      );
    }
  }
  await check(
    "post-answer-start-edit",
    runCauseEffect(discordPostAnswerStartNative(true)),
    discordPostAnswerStartDecision(true),
  );
  await check(
    "post-answer-start-post",
    runCauseEffect(discordPostAnswerStartNative(false)),
    discordPostAnswerStartDecision(false),
  );
  await check(
    "post-answer-edit-keep",
    runCauseEffect(discordPostAnswerEditNative(true)),
    discordPostAnswerEditDecision(true),
  );
  await check(
    "post-answer-edit-failure",
    runCauseEffect(discordPostAnswerEditNative(false)),
    discordPostAnswerEditDecision(false),
  );
  const refusedCodes = ["unreachable", "invalid_answer", "discord_failed"];
  await check(
    "refused-unknown-code",
    runCauseEffect(discordRefusedNative(true, "channel_not_found", refusedCodes, "http_5")),
    discordRefusedDecision(true, "channel_not_found", refusedCodes, "http_5"),
  );
  await check(
    "refused-possibly-posted",
    runCauseEffect(discordRefusedNative(true, "discord_failed", refusedCodes, "http_5")),
    discordRefusedDecision(true, "discord_failed", refusedCodes, "http_5"),
  );
  await check(
    "refused-unreachable-code",
    runCauseEffect(discordRefusedNative(true, "unreachable", refusedCodes, "http_5")),
    discordRefusedDecision(true, "unreachable", refusedCodes, "http_5"),
  );
  await check(
    "refused-http-5",
    runCauseEffect(discordRefusedNative(true, "http_500", refusedCodes, "http_5")),
    discordRefusedDecision(true, "http_500", refusedCodes, "http_5"),
  );
  await check(
    "refused-not-api-error",
    runCauseEffect(discordRefusedNative(false, null, refusedCodes, "http_5")),
    discordRefusedDecision(false, null, refusedCodes, "http_5"),
  );

  const placeChannels: DiscordPlaceInput[] = [
    { id: "1", name: "general", kind: "channel" },
    { id: "2", name: "thread x", kind: "thread" },
  ];
  await check(
    "places-map-omitted",
    runCauseEffect(discordPlacesMapNative(placeChannels, 2)),
    discordPlacesMap(placeChannels, 2),
  );
  await check(
    "places-map-clean",
    runCauseEffect(discordPlacesMapNative(placeChannels, 0)),
    discordPlacesMap(placeChannels, 0),
  );
  await check(
    "places-map-one-omitted",
    runCauseEffect(discordPlacesMapNative(placeChannels, 1)),
    discordPlacesMap(placeChannels, 1),
  );
  await check("left-out-note-one", runCauseEffect(discordLeftOutNoteNative(1)), discordLeftOutNote(1));
  await check("left-out-note-many", runCauseEffect(discordLeftOutNoteNative(7)), discordLeftOutNote(7));
  const checkSortedIds = async (label: string, ids: string[]) => {
    await check(label, runCauseEffect(discordSortedIdsNative(ids)), recorded(label));
  };
  await checkSortedIds("sorted-ids-empty", []);
  await checkSortedIds("sorted-ids-single", ["42"]);
  await checkSortedIds("sorted-ids-already", ["1", "2", "30"]);
  await checkSortedIds("sorted-ids-reversed", ["30", "2", "1"]);
  await checkSortedIds("sorted-ids-numeric-not-lexicographic", ["100", "9", "10", "2"]);
  await checkSortedIds("sorted-ids-large", ["18446744073709551616", "18446744073709551615", "9999999999999999999999"]);
  await checkSortedIds("sorted-ids-duplicates", ["5", "3", "5", "3"]);
  const tsHistoryDecode = (payload: unknown) => {
    try {
      return decodeDiscordHistory(payload);
    } catch {
      return null;
    }
  };
  const checkHistoryDecode = async (label: string, payload: unknown) => {
    await check(label, nullWhenRefused(runCauseEffect(discordHistoryDecodeNative(payload))), tsHistoryDecode(payload));
  };
  const validHistoryMessage = {
    id: "123456789012345678",
    authorId: "987654321",
    authorName: "Ann",
    authorIsBot: false,
    content: "hello",
    replyToId: "111",
    sentAt: "2026-01-01T00:00:00.000Z",
    attachments: [
      { id: "1", filename: "a.png", contentType: null, size: 42, url: "https://cdn.example/a.png" },
      { id: "2", filename: "b.pdf", contentType: "application/pdf", size: 7, url: "https://cdn.example/b.pdf" },
    ],
    embeds: ["embed one"],
    forwarded: true,
  };
  await checkHistoryDecode("history-decode-valid", { messages: [validHistoryMessage] });
  await checkHistoryDecode("history-decode-minimal", {
    messages: [
      { id: "1", authorId: "2", authorName: "A", authorIsBot: true, content: "", replyToId: null, sentAt: "t" },
    ],
  });
  await checkHistoryDecode("history-decode-too-many", {
    messages: Array.from({ length: 101 }, () => validHistoryMessage),
  });
  await checkHistoryDecode("history-decode-missing-bot-flag", {
    messages: [{ ...validHistoryMessage, authorIsBot: undefined }],
  });
  await checkHistoryDecode("history-decode-bad-id", { messages: [{ ...validHistoryMessage, id: "12a3" }] });
  await checkHistoryDecode("history-decode-long-id", { messages: [{ ...validHistoryMessage, id: "1".repeat(25) }] });
  await checkHistoryDecode("history-decode-attachment-negative-size", {
    messages: [{ ...validHistoryMessage, attachments: [{ ...validHistoryMessage.attachments[0], size: -1 }] }],
  });
  await checkHistoryDecode("history-decode-attachment-fractional-size", {
    messages: [{ ...validHistoryMessage, attachments: [{ ...validHistoryMessage.attachments[0], size: 1.5 }] }],
  });
  await checkHistoryDecode("history-decode-attachment-http-url", {
    messages: [
      {
        ...validHistoryMessage,
        attachments: [{ ...validHistoryMessage.attachments[0], url: "http://cdn.example/a.png" }],
      },
    ],
  });
  await checkHistoryDecode("history-decode-attachment-bad-url", {
    messages: [{ ...validHistoryMessage, attachments: [{ ...validHistoryMessage.attachments[0], url: "not a url" }] }],
  });
  await checkHistoryDecode("history-decode-attachment-missing-content-type", {
    messages: [
      {
        ...validHistoryMessage,
        attachments: [{ id: "1", filename: "a.png", size: 42, url: "https://cdn.example/a.png" }],
      },
    ],
  });
  await checkHistoryDecode("history-decode-attachments-over-limit", {
    messages: [
      { ...validHistoryMessage, attachments: Array.from({ length: 11 }, () => validHistoryMessage.attachments[0]) },
    ],
  });
  await checkHistoryDecode("history-decode-embeds-over-limit", {
    messages: [{ ...validHistoryMessage, embeds: Array.from({ length: 11 }, () => "e") }],
  });
  await checkHistoryDecode("history-decode-embed-too-long", {
    messages: [{ ...validHistoryMessage, embeds: ["e".repeat(16_001)] }],
  });
  await checkHistoryDecode("history-decode-forwarded-nonbool", {
    messages: [{ ...validHistoryMessage, forwarded: "yes" }],
  });
  await checkHistoryDecode("history-decode-missing-messages", {});
  await checkHistoryDecode("history-decode-array-payload", []);
  const tsTry =
    <T>(decode: (value: unknown) => T) =>
    (payload: unknown): T | null => {
      try {
        return decode(payload);
      } catch {
        return null;
      }
    };
  const checkChannelsDecode = async (label: string, payload: unknown) => {
    await check(label, nullWhenRefused(runCauseEffect(discordChannelsDecodeNative(payload))), tsTry(decodeDiscordChannels)(payload));
  };
  await checkChannelsDecode("channels-decode-valid", {
    channels: [
      { id: "1", name: "general", kind: "channel" },
      { id: "2", name: "thread x", kind: "thread" },
    ],
    omitted: 3,
  });
  await checkChannelsDecode("channels-decode-omitted-default", { channels: [] });
  await checkChannelsDecode("channels-decode-omitted-null", { channels: [], omitted: null });
  await checkChannelsDecode("channels-decode-omitted-fractional", { channels: [], omitted: 1.5 });
  await checkChannelsDecode("channels-decode-omitted-negative", { channels: [], omitted: -1 });
  await checkChannelsDecode("channels-decode-bad-kind", { channels: [{ id: "1", name: "v", kind: "voice" }] });
  await checkChannelsDecode("channels-decode-bad-id", { channels: [{ id: "x1", name: "g", kind: "channel" }] });
  await checkChannelsDecode("channels-decode-over-limit", {
    channels: Array.from({ length: 501 }, () => ({ id: "1", name: "g", kind: "channel" })),
  });
  await checkChannelsDecode("channels-decode-missing", {});
  const checkRolesDecode = async (label: string, payload: unknown) => {
    await check(label, nullWhenRefused(runCauseEffect(discordRolesDecodeNative(payload))), tsTry(decodeDiscordRoles)(payload));
  };
  await checkRolesDecode("roles-decode-valid", { roles: [{ id: "1", name: "admin" }] });
  await checkRolesDecode("roles-decode-empty", { roles: [] });
  await checkRolesDecode("roles-decode-over-limit", {
    roles: Array.from({ length: 251 }, () => ({ id: "1", name: "r" })),
  });
  await checkRolesDecode("roles-decode-missing-name", { roles: [{ id: "1" }] });
  await checkRolesDecode("roles-decode-missing", {});
  const checkMessageIdDecode = async (label: string, payload: unknown) => {
    await check(label, nullWhenRefused(runCauseEffect(discordMessageIdDecodeNative(payload))), tsTry(decodeDiscordMessageId)(payload));
  };
  await checkMessageIdDecode("message-id-decode-valid", { messageId: "123" });
  await checkMessageIdDecode("message-id-decode-missing", {});
  await checkMessageIdDecode("message-id-decode-nondigit", { messageId: "12a3" });
  await checkMessageIdDecode("message-id-decode-long", { messageId: "1".repeat(25) });
  await checkMessageIdDecode("message-id-decode-null-payload", null);

  const report = { ok: true, binary, cases, scenariosEqual: true };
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
