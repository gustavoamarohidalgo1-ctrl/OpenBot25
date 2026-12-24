import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { TELEGRAM_LINK_CODE_PATTERN } from "@openbot/contracts/signal-protocol/telegram-route";

import { runCauseEffect } from "../src/backend/effect-boundary";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";
import { type ThreadedEntry } from "../src/backend/messaging/messaging-history-store";
import type { InboundMessage, MessageTarget } from "../src/backend/messaging/messaging-types";
import { TelegramChatState } from "../src/backend/messaging/telegram/telegram-chats";
import {
  hasTelegramMentionNative,
  telegramChunksNative,
  telegramHistoryNative,
  telegramHtmlNative,
  telegramLinkNative,
  telegramMigrationNative,
  telegramParseUpdateNative,
  telegramPlainTextNative,
  telegramRecentNative,
  telegramRemovalNative,
  telegramRouteNative,
  telegramUpdateEventNative,
} from "../src/backend/messaging/telegram/telegram-native";
import type { TelegramReactPlan } from "../src/backend/messaging/telegram/telegram-native-types";
import { type TelegramUpdateEvent, parseTelegramUpdate } from "../src/backend/messaging/telegram/telegram-updates";
import { decodeIds, nativeField, nativeResult } from "../src/backend/messaging/translation-replies";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import { nativeTranslation } from "../src/backend/native-translation";

const { callNativeOnly } = nativeTranslation("telegram", "Telegram translation", "runs the translation", "Telegram");

const telegramNativeTranslate = messagingTranslationsNative(callNativeOnly, { linkPattern: TELEGRAM_LINK_CODE_PATTERN.source, });

const { resolveBinary: resolveTelegramBinary } = nativeTranslation("telegram", "Telegram translation", "runs the translation", "Telegram");

type TelegramDownloadGate = NativeRecord<"TelegramDownloadGate">;

type TelegramRateLimitInput = NativeRecord<"TelegramRateLimitInput">;

type TelegramRateLimitStep = NativeRecord<"TelegramRateLimitStep">;

type TelegramUploadGate = NativeRecord<"TelegramUploadGate">;

const decodeReactPlan = nativeResult("messagingTelegramReactPlan");

const telegramAddEmojiPlanNative = telegramNativeTranslate("telegram.addEmojiPlan", decodeReactPlan);

const telegramAnswerErrorNative = telegramNativeTranslate("telegram.answerError", nativeField("messagingTelegramAnswerError", "action"));

const telegramAnswerModeNative = telegramNativeTranslate("telegram.answerMode", nativeField("messagingTelegramAnswerMode", "mode"));

const telegramContentNative = telegramNativeTranslate("telegram.contentPlan", nativeResult("messagingTelegramContentPlan"));

const telegramDownloadGateNative = telegramNativeTranslate("telegram.downloadGate", nativeResult("messagingTelegramDownloadGate"));

const telegramMentionIdsNative = telegramNativeTranslate("telegram.mentionIds", decodeIds);

const decodeErrorClassifier = nativeField("messagingFieldMatch", "match");

const telegramNotModifiedNative = telegramNativeTranslate("telegram.notModified", decodeErrorClassifier);

const telegramPlacementNative = telegramNativeTranslate("telegram.placement", nativeResult("messagingTelegramPlacement", (result) => result.placement));

const telegramRateLimitStepNative = (input: TelegramRateLimitInput) => callNativeOnly("rateLimitStep", input, nativeResult("messagingTelegramRateLimitStep"));

const telegramReactPlanNative = telegramNativeTranslate("telegram.reactPlan", decodeReactPlan);


const telegramUnparsableNative = telegramNativeTranslate("telegram.unparsable", decodeErrorClassifier);

const telegramUploadGateNative = telegramNativeTranslate("telegram.uploadGate", nativeResult("messagingTelegramUploadGate"));

const telegramUpdatesNativeCallNative = nativeAdapter("messaging/telegram/telegram-updates");

const threadKeyNative = (target: MessageTarget) => telegramUpdatesNativeCallNative.select("text", { op: "threadKey", replyThreadId: target.replyThreadId ?? null });

const TELEGRAM_DIRECT_THREAD = "dm";

const telegramThreadKey = (target: MessageTarget): string => threadKeyNative(target) || ((target.replyThreadId ?? TELEGRAM_DIRECT_THREAD).split(":")[0] ?? TELEGRAM_DIRECT_THREAD);

const translate = telegramNativeTranslate;


const TELEGRAM_REACTIONS: Record<string, string> = {
  received: "👀",
  done: "👌",
  failed: "💔",
  stopped: "🫡",
};

function telegramReactPlan(chatId: number, messageId: number, reaction: string, on: boolean) {
  return {
    method: "setMessageReaction",
    params: {
      chat_id: chatId,
      message_id: messageId,
      reaction: on ? [{ type: "emoji", emoji: TELEGRAM_REACTIONS[reaction] }] : [],
    },
  };
}

const TELEGRAM_CHUNK_CHARACTERS = 3_800;
export function telegramChunks(markdown: string): string[] {
  return slackChunks(markdown, TELEGRAM_CHUNK_CHARACTERS);
}

const telegramThreadKeyNative = translate("telegram.threadKey", nativeField("messagingFieldThreadKey", "threadKey"));

const SLACK_CHUNK_CHARACTERS = 3_900;

function slackChunks(text: string, limit = SLACK_CHUNK_CHARACTERS): string[] {
  return chunkMarkdown(text, limit);
}

export function telegramRateLimitDecision(input: TelegramRateLimitInput): TelegramRateLimitStep {
  if (!input.isCallError || input.errorCode !== 429 || input.attempt >= input.retries)
    return { action: "fail", waitS: 0, notice: false };
  const waitS = Math.min(Math.max(input.retryAfter ?? 1, 1), input.waitLimitS);
  return { action: "retry", waitS, notice: waitS > input.noticeS };
}

export function telegramAddEmojiPlan(chatId: number, messageId: number, emoji: string): TelegramReactPlan {
  return {
    method: "setMessageReaction",
    params: {
      chat_id: chatId,
      message_id: messageId,
      reaction: [{ type: "emoji", emoji }],
    },
  };
}

export function telegramUploadGateDecision(size: number, limit: number): TelegramUploadGate {
  return { skip: size === 0 || size > limit };
}

export function telegramDownloadGateDecision(
  hasFileToken: boolean,
  fileSize: number | null,
  maxBytes: number,
): TelegramDownloadGate {
  if (!hasFileToken) return { action: "fail", code: "no_file_token" };
  if ((fileSize ?? 0) > maxBytes) return { action: "fail", code: "file_too_large" };
  return { action: "download", code: null };
}

export function telegramAnswerModeDecision(byteLength: number, limit: number): "html" | "plain" {
  return byteLength > limit ? "plain" : "html";
}

export function telegramAnswerErrorDecision(isUnparsable: boolean): "plain" | "fail" {
  return isUnparsable ? "plain" : "fail";
}

export function telegramNotModifiedDecision(isCallError: boolean, errorCode: number | null, message: string): boolean {
  return isCallError && errorCode === 400 && /not modified/iu.test(message);
}

export function telegramUnparsableDecision(isCallError: boolean, errorCode: number | null, message: string): boolean {
  return isCallError && errorCode === 400 && /parse entities/iu.test(message);
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/telegram-translation-parity-e2e");

const CODE = "Ab1_-xYz0123456789Ab1_-xYz0123456789Ab1_";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "link-group": {
    "title": "My Group",
    "isDirect": false
  },
  "link-private": {
    "title": "Ada Lovelace",
    "isDirect": true
  },
  "link-bad-code": null,
  "link-not-start": null,
  "removal-kicked": true,
  "removal-other-user": false,
  "removal-migrated": true,
  "migration-number": "-100999",
  "migration-wrong-chat": null,
  "placement-topic-reply": {
    "message_thread_id": 12,
    "reply_parameters": {
      "message_id": 345,
      "allow_sending_without_reply": true
    }
  },
  "placement-dm": {},
  "placement-null-thread": {},
  "placement-numeric-thread": {
    "reply_parameters": {
      "message_id": 777,
      "allow_sending_without_reply": true
    }
  },
  "html-rich-mentions": "<b>Title</b>\n<b>bold</b> and <i>it</i> and <i>under</i> and <s>gone</s> <a href=\"https://x.y\">link</a> <code>code **raw**</code>\n<blockquote>quoted <b>b</b></blockquote>\n• item one\n<pre><code class=\"language-ts\">const x = \"&lt;tag&gt;\";</code></pre>\nafter &lt;<a href=\"tg://user?id=12345\">User12345</a>&gt; mention",
  "html-rich-inert": "<b>Title</b>\n<b>bold</b> and <i>it</i> and <i>under</i> and <s>gone</s> <a href=\"https://x.y\">link</a> <code>code **raw**</code>\n<blockquote>quoted <b>b</b></blockquote>\n• item one\n<pre><code class=\"language-ts\">const x = \"&lt;tag&gt;\";</code></pre>\nafter &lt;@⁠12345&gt; mention",
  "html-nested-styles": "<b>bold <i>it</i> end</b> plain",
  "html-unclosed-fence": "<pre>open code</pre>",
  "plain-text-inert": "mail a@⁠b.com and @⁠user_name done",
  "has-mention-plain": true,
  "has-mention-code": false,
  "has-mention-fence": false,
  "has-mention-username": true,
  "has-mention-short": false,
  "update-private-direct": {
    "event": {
      "type": "message",
      "message": {
        "dedupKey": "55:10",
        "platformChannelId": "55",
        "threadKey": "dm",
        "target": {
          "platformChannelId": "55",
          "replyThreadId": "dm:10"
        },
        "platformMessageId": "10",
        "isDirect": true,
        "requiresLink": false,
        "authorId": "111",
        "text": "hello there",
        "mentionedUserIds": [],
        "files": [],
        "replyTo": null
      }
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          "Ada"
        ],
        [
          "222",
          null
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          "dm"
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": [
        {
          "id": "10",
          "threadKey": "dm",
          "authorName": "Ada",
          "text": "hello there",
          "sentAt": "2025-01-01T00:00:00.000Z"
        }
      ]
    }
  },
  "update-group-filtered": {
    "event": null,
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          "Bob Ray"
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          "20"
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": [
        {
          "id": "20",
          "threadKey": "20",
          "authorName": "Bob Ray",
          "text": "random chatter",
          "sentAt": "2025-01-01T00:00:00.000Z"
        }
      ]
    }
  },
  "update-group-mention": {
    "event": {
      "type": "message",
      "message": {
        "dedupKey": "-100123:21",
        "platformChannelId": "-100123",
        "threadKey": "21",
        "target": {
          "platformChannelId": "-100123",
          "replyThreadId": "21:21"
        },
        "platformMessageId": "21",
        "isDirect": false,
        "requiresLink": false,
        "authorId": "222",
        "text": "hi",
        "mentionedUserIds": [],
        "files": [],
        "replyTo": null
      }
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          "Bob"
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          "21"
        ],
        [
          30,
          null
        ]
      ],
      "recent": [
        {
          "id": "21",
          "threadKey": "21",
          "authorName": "Bob",
          "text": "hi",
          "sentAt": "2025-01-01T00:00:00.000Z"
        }
      ]
    }
  },
  "update-reply-to-bot": {
    "event": {
      "type": "message",
      "message": {
        "dedupKey": "-100123:21",
        "platformChannelId": "-100123",
        "threadKey": "15",
        "target": {
          "platformChannelId": "-100123",
          "replyThreadId": "15:21"
        },
        "platformMessageId": "21",
        "isDirect": false,
        "requiresLink": false,
        "authorId": "222",
        "text": "thanks bot",
        "mentionedUserIds": [],
        "files": [],
        "replyTo": {
          "authorName": "OpenBot",
          "text": "bot said",
          "mentionedUserIds": [],
          "sentAt": "2024-12-31T23:58:20.000Z"
        }
      }
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          "Bob"
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          "15"
        ],
        [
          30,
          null
        ]
      ],
      "recent": [
        {
          "id": "21",
          "threadKey": "15",
          "authorName": "Bob",
          "text": "thanks bot",
          "sentAt": "2025-01-01T00:00:00.000Z"
        }
      ]
    }
  },
  "update-reply-to-human-quote": {
    "event": {
      "type": "message",
      "message": {
        "dedupKey": "-100123:21",
        "platformChannelId": "-100123",
        "threadKey": "15",
        "target": {
          "platformChannelId": "-100123",
          "replyThreadId": "15:21"
        },
        "platformMessageId": "21",
        "isDirect": false,
        "requiresLink": true,
        "authorId": "111",
        "text": "my reply",
        "mentionedUserIds": [],
        "files": [],
        "replyTo": {
          "authorName": "Bob Ray",
          "text": "quoted words",
          "mentionedUserIds": [],
          "sentAt": "2024-12-31T23:58:20.000Z"
        }
      }
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          "Ada"
        ],
        [
          "222",
          "Bob Ray"
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          "15"
        ],
        [
          30,
          null
        ]
      ],
      "recent": [
        {
          "id": "15",
          "threadKey": "15",
          "authorName": "Bob Ray",
          "text": "earlier words",
          "sentAt": "2024-12-31T23:58:20.000Z"
        },
        {
          "id": "21",
          "threadKey": "15",
          "authorName": "Ada",
          "text": "my reply",
          "sentAt": "2025-01-01T00:00:00.000Z"
        }
      ]
    }
  },
  "update-callback-accept": {
    "event": {
      "type": "action",
      "callbackQueryId": "cb1",
      "action": {
        "type": "approval",
        "decision": "accept",
        "token": "tok123",
        "actorId": "222",
        "target": {
          "platformChannelId": "-100123",
          "replyThreadId": "30:30"
        },
        "platformMessageId": "30"
      }
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          "Eve"
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": []
    }
  },
  "update-renamed": {
    "event": {
      "type": "renamed",
      "title": "New Name"
    },
    "state": {
      "title": "New Name",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          null
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": []
    }
  },
  "update-start-command": {
    "event": null,
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          "Ada"
        ],
        [
          "222",
          null
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": []
    }
  },
  "update-bot-sender-null": {
    "event": null,
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          null
        ],
        [
          "999",
          "OpenBot"
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": []
    }
  },
  "update-removed": {
    "event": {
      "type": "removed",
      "migratedTo": null
    },
    "state": {
      "title": "Old Title",
      "botUsername": "MyBot",
      "names": [
        [
          "111",
          null
        ],
        [
          "222",
          null
        ],
        [
          "999",
          null
        ]
      ],
      "threads": [
        [
          10,
          null
        ],
        [
          15,
          null
        ],
        [
          20,
          null
        ],
        [
          21,
          null
        ],
        [
          30,
          null
        ]
      ],
      "recent": []
    }
  },
  "history-thread": [
    {
      "id": "1",
      "authorName": "Ann",
      "text": "Hello world",
      "sentAt": "2026-01-01T00:00:00.000Z"
    },
    {
      "id": "2",
      "authorName": "Ann",
      "text": "text 2",
      "sentAt": "2026-01-01T00:05:00.000Z"
    },
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    }
  ],
  "history-after": [
    {
      "id": "2",
      "authorName": "Ann",
      "text": "text 2",
      "sentAt": "2026-01-01T00:05:00.000Z"
    },
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    }
  ],
  "history-preceding": [
    {
      "id": "10",
      "authorName": "Ann",
      "text": "text 10",
      "sentAt": "2026-01-01T00:49:00.000Z"
    },
    {
      "id": "11",
      "authorName": "Ann",
      "text": "text 11",
      "sentAt": "2026-01-01T00:50:00.000Z"
    },
    {
      "id": "12",
      "authorName": "Ann",
      "text": "text 12",
      "sentAt": "2026-01-01T00:51:00.000Z"
    },
    {
      "id": "13",
      "authorName": "Ann",
      "text": "text 13",
      "sentAt": "2026-01-01T00:52:00.000Z"
    },
    {
      "id": "14",
      "authorName": "Ann",
      "text": "text 14",
      "sentAt": "2026-01-01T00:53:00.000Z"
    },
    {
      "id": "15",
      "authorName": "Ann",
      "text": "text 15",
      "sentAt": "2026-01-01T00:54:00.000Z"
    },
    {
      "id": "16",
      "authorName": "Ann",
      "text": "text 16",
      "sentAt": "2026-01-01T00:55:00.000Z"
    },
    {
      "id": "17",
      "authorName": "Ann",
      "text": "text 17",
      "sentAt": "2026-01-01T00:56:00.000Z"
    },
    {
      "id": "18",
      "authorName": "Ann",
      "text": "text 18",
      "sentAt": "2026-01-01T00:57:00.000Z"
    },
    {
      "id": "19",
      "authorName": "Ann",
      "text": "text 19",
      "sentAt": "2026-01-01T00:58:00.000Z"
    }
  ],
  "history-preceding-missing-first": [
    {
      "id": "10",
      "authorName": "Ann",
      "text": "text 10",
      "sentAt": "2026-01-01T00:49:00.000Z"
    },
    {
      "id": "11",
      "authorName": "Ann",
      "text": "text 11",
      "sentAt": "2026-01-01T00:50:00.000Z"
    },
    {
      "id": "12",
      "authorName": "Ann",
      "text": "text 12",
      "sentAt": "2026-01-01T00:51:00.000Z"
    },
    {
      "id": "13",
      "authorName": "Ann",
      "text": "text 13",
      "sentAt": "2026-01-01T00:52:00.000Z"
    },
    {
      "id": "14",
      "authorName": "Ann",
      "text": "text 14",
      "sentAt": "2026-01-01T00:53:00.000Z"
    },
    {
      "id": "15",
      "authorName": "Ann",
      "text": "text 15",
      "sentAt": "2026-01-01T00:54:00.000Z"
    },
    {
      "id": "16",
      "authorName": "Ann",
      "text": "text 16",
      "sentAt": "2026-01-01T00:55:00.000Z"
    },
    {
      "id": "17",
      "authorName": "Ann",
      "text": "text 17",
      "sentAt": "2026-01-01T00:56:00.000Z"
    },
    {
      "id": "18",
      "authorName": "Ann",
      "text": "text 18",
      "sentAt": "2026-01-01T00:57:00.000Z"
    },
    {
      "id": "19",
      "authorName": "Ann",
      "text": "text 19",
      "sentAt": "2026-01-01T00:58:00.000Z"
    }
  ],
  "recent-all-limit": [
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    },
    {
      "id": "6",
      "authorName": "Bob",
      "text": "world peace",
      "sentAt": "2026-01-01T00:20:00.000Z",
      "files": [
        {
          "id": "F1",
          "name": "a.png",
          "mimeType": "image/png",
          "size": 42,
          "url": "https://cdn/a",
          "path": "/tmp/a.png"
        }
      ]
    }
  ],
  "recent-thread": [
    {
      "id": "1",
      "authorName": "Ann",
      "text": "Hello world",
      "sentAt": "2026-01-01T00:00:00.000Z"
    },
    {
      "id": "2",
      "authorName": "Ann",
      "text": "text 2",
      "sentAt": "2026-01-01T00:05:00.000Z"
    },
    {
      "id": "abc",
      "authorName": "Ann",
      "text": "text abc",
      "sentAt": "2026-01-01T00:12:00.000Z"
    },
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    }
  ],
  "recent-query-words": [
    {
      "id": "1",
      "authorName": "Ann",
      "text": "Hello world",
      "sentAt": "2026-01-01T00:00:00.000Z"
    }
  ],
  "recent-query-eight-word-cap": [
    {
      "id": "9",
      "authorName": "Ann",
      "text": "w1 w2 w3 w4 w5 w6 w7 w8",
      "sentAt": "2026-01-01T01:00:00.000Z"
    }
  ],
  "recent-before": [
    {
      "id": "1",
      "authorName": "Ann",
      "text": "Hello world",
      "sentAt": "2026-01-01T00:00:00.000Z"
    },
    {
      "id": "2",
      "authorName": "Ann",
      "text": "text 2",
      "sentAt": "2026-01-01T00:05:00.000Z"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    }
  ],
  "recent-limit-zero": [
    {
      "id": "1",
      "authorName": "Ann",
      "text": "Hello world",
      "sentAt": "2026-01-01T00:00:00.000Z"
    },
    {
      "id": "2",
      "authorName": "Ann",
      "text": "text 2",
      "sentAt": "2026-01-01T00:05:00.000Z"
    },
    {
      "id": "3",
      "authorName": "Ann",
      "text": "text 3",
      "sentAt": "2026-01-01T00:10:00.000Z"
    },
    {
      "id": "abc",
      "authorName": "Ann",
      "text": "text abc",
      "sentAt": "2026-01-01T00:12:00.000Z"
    },
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    },
    {
      "id": "6",
      "authorName": "Bob",
      "text": "world peace",
      "sentAt": "2026-01-01T00:20:00.000Z",
      "files": [
        {
          "id": "F1",
          "name": "a.png",
          "mimeType": "image/png",
          "size": 42,
          "url": "https://cdn/a",
          "path": "/tmp/a.png"
        }
      ]
    }
  ],
  "recent-limit-negative": [
    {
      "id": "3",
      "authorName": "Ann",
      "text": "text 3",
      "sentAt": "2026-01-01T00:10:00.000Z"
    },
    {
      "id": "abc",
      "authorName": "Ann",
      "text": "text abc",
      "sentAt": "2026-01-01T00:12:00.000Z"
    },
    {
      "id": "4",
      "authorName": "Ann",
      "text": "text 4",
      "sentAt": "not-a-date"
    },
    {
      "id": "5",
      "authorName": "Hello",
      "text": "other words",
      "sentAt": "2026-01-01"
    },
    {
      "id": "6",
      "authorName": "Bob",
      "text": "world peace",
      "sentAt": "2026-01-01T00:20:00.000Z",
      "files": [
        {
          "id": "F1",
          "name": "a.png",
          "mimeType": "image/png",
          "size": 42,
          "url": "https://cdn/a",
          "path": "/tmp/a.png"
        }
      ]
    }
  ],
  "recent-files-preserved": [
    {
      "id": "3",
      "authorName": "Ann",
      "text": "text 3",
      "sentAt": "2026-01-01T00:10:00.000Z"
    },
    {
      "id": "6",
      "authorName": "Bob",
      "text": "world peace",
      "sentAt": "2026-01-01T00:20:00.000Z",
      "files": [
        {
          "id": "F1",
          "name": "a.png",
          "mimeType": "image/png",
          "size": 42,
          "url": "https://cdn/a",
          "path": "/tmp/a.png"
        }
      ]
    }
  ],
  "route-none": {
    "route": "none"
  },
  "route-message": {
    "route": "message",
    "message": {
      "dedupKey": "-100123:21",
      "platformChannelId": "-100123",
      "threadKey": "t1",
      "target": {
        "platformChannelId": "-100123",
        "replyThreadId": "t1:21"
      },
      "platformMessageId": "21",
      "isDirect": false,
      "requiresLink": true,
      "authorId": "222",
      "text": "hello",
      "mentionedUserIds": [],
      "files": [],
      "replyTo": null
    }
  },
  "route-removed-migrated": {
    "route": "removed",
    "migratedTo": "-100999"
  },
  "route-removed-null": {
    "route": "removed",
    "migratedTo": null
  },
  "route-renamed": {
    "route": "renamed",
    "title": "New Name"
  },
  "route-action-approval": {
    "route": "answerCallback",
    "callbackQueryId": "cb1",
    "action": {
      "type": "approval",
      "decision": "accept",
      "token": "tok1",
      "actorId": "222",
      "target": {
        "platformChannelId": "-100123",
        "replyThreadId": "t1:21"
      },
      "platformMessageId": "21"
    }
  },
  "route-action-null": {
    "route": "answerCallback",
    "callbackQueryId": "cb9",
    "action": null
  },
  "mention-ids-plain": [],
  "mention-ids-one": [
    "12345"
  ],
  "mention-ids-word-joiner": [
    "12345"
  ],
  "mention-ids-dedup-order": [
    "222",
    "111"
  ],
  "mention-ids-no-closing": [],
  "mention-ids-no-digits": [],
  "mention-ids-plain-at": [],
  "mention-ids-adjacent": [
    "1",
    "22"
  ],
  "content-no-buttons": {
    "text": "hi <a href=\"tg://user?id=123\">Ann &lt;x&gt; &amp; \"q\"</a>",
    "replyMarkup": null
  },
  "content-buttons": {
    "text": "pick one",
    "replyMarkup": {
      "inline_keyboard": [
        [
          {
            "text": "OK",
            "callback_data": "a:tok1"
          },
          {
            "text": "Stop",
            "callback_data": "s:tok2"
          }
        ]
      ]
    }
  },
  "content-unknown-name": {
    "text": "hey <a href=\"tg://user?id=999\">999</a>",
    "replyMarkup": null
  },
  "content-multiple-mentions": {
    "text": "<a href=\"tg://user?id=123\">Ann</a> and <a href=\"tg://user?id=456\">Bob</a> and <a href=\"tg://user?id=123\">Ann</a>",
    "replyMarkup": null
  },
  "content-no-mention": {
    "text": "plain <b>text</b>",
    "replyMarkup": {
      "inline_keyboard": [
        [
          {
            "text": "No",
            "callback_data": "d:tok3"
          }
        ]
      ]
    }
  },
  "content-incomplete-placeholder": {
    "text": "open @123 tail",
    "replyMarkup": null
  }
};

function recorded(label: string): unknown {
  assert.ok(label in EXPECTED, `${label} has no recorded result`);
  return EXPECTED[label];
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const binary = resolveTelegramBinary();
  assert.ok(binary, "openbot-telegram binary not found. Run cargo build for the crate first.");
  const cases: string[] = [];
  const check = async (label: string, actual: Promise<unknown>, expected: unknown) => {
    assert.deepEqual(await actual, expected, `${label} differs`);
    cases.push(label);
  };
  const nullWhenRefused = (actual: Promise<unknown>) => actual.catch(() => null);

  const linkGroup = {
    message: {
      text: `/start ${CODE}`,
      chat: { id: -100123, type: "group", title: " My Group " },
    },
  };
  await check("link-group", runCauseEffect(telegramLinkNative(linkGroup)), recorded("link-group"));
  const linkPrivate = {
    message: {
      text: `/start@${"BotName"} ${CODE}`,
      chat: { id: 55, type: "private", first_name: "Ada", last_name: "Lovelace" },
    },
  };
  await check("link-private", runCauseEffect(telegramLinkNative(linkPrivate)), recorded("link-private"));
  const linkBad = { message: { text: "/start short", chat: { id: 55, type: "private" } } };
  await check("link-bad-code", runCauseEffect(telegramLinkNative(linkBad)), recorded("link-bad-code"));
  const linkPlain = { message: { text: "hello", chat: { id: 55, type: "private" } } };
  await check("link-not-start", runCauseEffect(telegramLinkNative(linkPlain)), recorded("link-not-start"));

  const kicked = {
    my_chat_member: { new_chat_member: { user: { id: 999 }, status: "kicked" } },
  };
  await check(
    "removal-kicked",
    runCauseEffect(telegramRemovalNative(kicked, "999", "-100123")),
    recorded("removal-kicked"),
  );
  const leftOther = {
    my_chat_member: { new_chat_member: { user: { id: 111 }, status: "left" } },
  };
  await check(
    "removal-other-user",
    runCauseEffect(telegramRemovalNative(leftOther, "999", "-100123")),
    recorded("removal-other-user"),
  );
  const migrated = { message: { chat: { id: -100123 }, migrate_to_chat_id: -100999 } };
  await check(
    "removal-migrated",
    runCauseEffect(telegramRemovalNative(migrated, "999", "-100123")),
    recorded("removal-migrated"),
  );
  await check(
    "migration-number",
    runCauseEffect(telegramMigrationNative(migrated, "-100123")),
    recorded("migration-number"),
  );
  await check(
    "migration-wrong-chat",
    runCauseEffect(telegramMigrationNative(migrated, "-100111")),
    recorded("migration-wrong-chat"),
  );

  await check(
    "placement-topic-reply",
    runCauseEffect(telegramPlacementNative({ platformChannelId: "C1", replyThreadId: "t12:345" })),
    recorded("placement-topic-reply"),
  );
  await check(
    "placement-dm",
    runCauseEffect(telegramPlacementNative({ platformChannelId: "C1", replyThreadId: "dm" })),
    recorded("placement-dm"),
  );
  await check(
    "placement-null-thread",
    runCauseEffect(telegramPlacementNative({ platformChannelId: "C1", replyThreadId: null })),
    recorded("placement-null-thread"),
  );
  await check(
    "placement-numeric-thread",
    runCauseEffect(telegramPlacementNative({ platformChannelId: "C1", replyThreadId: "777" })),
    recorded("placement-numeric-thread"),
  );
  await check(
    "thread-key-topic",
    runCauseEffect(telegramThreadKeyNative({ platformChannelId: "C1", replyThreadId: "t12:345" })),
    telegramThreadKey({ platformChannelId: "C1", replyThreadId: "t12:345" }),
  );
  await check(
    "thread-key-null",
    runCauseEffect(telegramThreadKeyNative({ platformChannelId: "C1", replyThreadId: null })),
    telegramThreadKey({ platformChannelId: "C1", replyThreadId: null }),
  );

  const richMarkdown =
    '# Title\n**bold** and *it* and _under_ and ~~gone~~ [link](https://x.y) `code **raw**`\n> quoted **b**\n- item one\n```ts\nconst x = "<tag>";\n```\nafter <@12345> mention';
  const mentionName = (userId: string) => `User${userId}`;
  await check(
    "html-rich-mentions",
    runCauseEffect(telegramHtmlNative(richMarkdown, mentionName)),
    recorded("html-rich-mentions"),
  );
  await check("html-rich-inert", runCauseEffect(telegramHtmlNative(richMarkdown)), recorded("html-rich-inert"));
  await check(
    "html-nested-styles",
    runCauseEffect(telegramHtmlNative("**bold *it* end** plain")),
    recorded("html-nested-styles"),
  );
  await check(
    "html-unclosed-fence",
    runCauseEffect(telegramHtmlNative("```\nopen code")),
    recorded("html-unclosed-fence"),
  );
  await check(
    "plain-text-inert",
    runCauseEffect(telegramPlainTextNative("mail a@b.com and @user_name done")),
    recorded("plain-text-inert"),
  );
  await check(
    "has-mention-plain",
    runCauseEffect(hasTelegramMentionNative("hi @12345")),
    recorded("has-mention-plain"),
  );
  await check("has-mention-code", runCauseEffect(hasTelegramMentionNative("`@12345`")), recorded("has-mention-code"));
  await check(
    "has-mention-fence",
    runCauseEffect(hasTelegramMentionNative("```\n@12345\n```")),
    recorded("has-mention-fence"),
  );
  await check(
    "has-mention-username",
    runCauseEffect(hasTelegramMentionNative("hi @abcde there")),
    recorded("has-mention-username"),
  );
  await check(
    "has-mention-short",
    runCauseEffect(hasTelegramMentionNative("hi @ab there")),
    recorded("has-mention-short"),
  );

  const longText = "word ".repeat(1_200);
  await check("chunks-long", runCauseEffect(telegramChunksNative(longText)), telegramChunks(longText));

  const probeState = (state: TelegramChatState) => ({
    title: state.title,
    botUsername: state.botUsername,
    names: ["111", "222", "999"].map((id) => [id, state.name(id)]),
    threads: [10, 15, 20, 21, 30].map((id) => [id, state.threadOf(id)]),
    recent: state.recentEntries(),
  });
  const compareUpdateEvent = async (label: string, update: DynamicRecord, botId: string, chatId: string) => {
    const stateNative = new TelegramChatState("Old Title", "MyBot");
    const actual = await runCauseEffect(telegramUpdateEventNative(update, botId, chatId, stateNative));
    await check(label, Promise.resolve({ event: actual, state: probeState(stateNative) }), recorded(label));
  };

  await compareUpdateEvent(
    "update-private-direct",
    {
      message: {
        message_id: 10,
        from: { id: 111, first_name: "Ada" },
        chat: { id: 55, type: "private" },
        text: "hello there",
        date: 1735689600,
      },
    },
    "999",
    "55",
  );
  await compareUpdateEvent(
    "update-group-filtered",
    {
      message: {
        message_id: 20,
        from: { id: 222, first_name: "Bob", last_name: "Ray" },
        chat: { id: -100123, type: "group" },
        text: "random chatter",
        date: 1735689600,
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-group-mention",
    {
      message: {
        message_id: 21,
        from: { id: 222, first_name: "Bob" },
        chat: { id: -100123, type: "group" },
        text: "@MyBot hi",
        entities: [{ type: "mention", offset: 0, length: 6 }],
        date: 1735689600,
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-reply-to-bot",
    {
      message: {
        message_id: 21,
        from: { id: 222, first_name: "Bob" },
        chat: { id: -100123, type: "group" },
        text: "thanks bot",
        date: 1735689600,
        reply_to_message: {
          message_id: 15,
          from: { id: 999, is_bot: true, first_name: "OpenBot" },
          text: "bot said",
          date: 1735689500,
        },
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-reply-to-human-quote",
    {
      message: {
        message_id: 21,
        from: { id: 111, first_name: "Ada" },
        chat: { id: -100123, type: "group" },
        text: "my reply",
        date: 1735689600,
        reply_to_message: {
          message_id: 15,
          from: { id: 222, first_name: "Bob", last_name: "Ray" },
          text: "earlier words",
          date: 1735689500,
        },
        quote: { text: "quoted words" },
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-callback-accept",
    {
      callback_query: {
        id: "cb1",
        from: { id: 222, first_name: "Eve" },
        message: { message_id: 30, chat: { id: -100123 }, date: 1735689600 },
        data: "a:tok123",
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-renamed",
    {
      message: {
        message_id: 40,
        from: { id: 222, first_name: "Bob" },
        chat: { id: -100123, type: "group" },
        new_chat_title: " New Name ",
        date: 1735689600,
      },
    },
    "999",
    "-100123",
  );
  await compareUpdateEvent(
    "update-start-command",
    {
      message: {
        message_id: 50,
        from: { id: 111, first_name: "Ada" },
        chat: { id: 55, type: "private" },
        text: `/start ${CODE}`,
        date: 1735689600,
      },
    },
    "999",
    "55",
  );
  await compareUpdateEvent(
    "update-bot-sender-null",
    {
      message: {
        message_id: 60,
        from: { id: 999, is_bot: true, first_name: "OpenBot" },
        chat: { id: 55, type: "private" },
        text: "bot says",
        date: 1735689600,
      },
    },
    "999",
    "55",
  );
  await compareUpdateEvent(
    "update-removed",
    { my_chat_member: { new_chat_member: { user: { id: 999 }, status: "kicked" } } },
    "999",
    "-100123",
  );

  const histEntry = (
    id: string,
    threadKey: string,
    sentAt: string,
    extra: Partial<ThreadedEntry> = {},
  ): ThreadedEntry => ({
    id,
    threadKey,
    authorName: "Ann",
    text: `text ${id}`,
    sentAt,
    ...extra,
  });
  const mixedRecent: ThreadedEntry[] = [
    histEntry("1", "t1", "2026-01-01T00:00:00.000Z", { text: "Hello world" }),
    histEntry("2", "t1", "2026-01-01T00:05:00.000Z"),
    histEntry("3", "dm", "2026-01-01T00:10:00.000Z"),
    histEntry("abc", "t1", "2026-01-01T00:12:00.000Z"),
    histEntry("4", "t1", "not-a-date"),
    histEntry("5", "t1", "2026-01-01", { authorName: "Hello", text: "other words" }),
    histEntry("6", "dm", "2026-01-01T00:20:00.000Z", {
      authorName: "Bob",
      text: "world peace",
      files: [{ id: "F1", name: "a.png", mimeType: "image/png", size: 42, url: "https://cdn/a", path: "/tmp/a.png" }],
    }),
  ];
  const checkHistory = async (
    label: string,
    recent: ThreadedEntry[],
    threadKey: string,
    afterId: string | null,
    beforeId: string,
    nowIso: string,
  ) => {
    await check(
      label,
      runCauseEffect(telegramHistoryNative(recent, threadKey, afterId, beforeId, nowIso)),
      recorded(label),
    );
  };
  const checkRecent = async (
    label: string,
    recent: ThreadedEntry[],
    threadKey: string | null,
    limit: number,
    filter: { query?: string; before?: string },
  ) => {
    await check(
      label,
      runCauseEffect(telegramRecentNative(recent, threadKey, limit, filter)),
      recorded(label),
    );
  };
  await checkHistory("history-thread", mixedRecent, "t1", null, "10", "2026-01-01T02:00:00.000Z");
  await checkHistory("history-after", mixedRecent, "t1", "1", "10", "2026-01-01T02:00:00.000Z");
  const precedingRecent: ThreadedEntry[] = [
    histEntry("5", "x", "2026-01-01T00:44:00.000Z"),
    histEntry("6", "x", "2026-01-01T06:15:00+05:30"),
    histEntry("7", "x", "bad"),
  ];
  for (let id = 8; id <= 19; id++) {
    precedingRecent.push(histEntry(String(id), "x", `2026-01-01T00:${45 + (id - 6)}:00.000Z`));
  }
  precedingRecent.push(histEntry("20", "x", "2026-01-01T01:00:00.000Z"));
  await checkHistory("history-preceding", precedingRecent, "20", null, "20", "2026-01-01T02:00:00.000Z");
  await checkHistory(
    "history-preceding-missing-first",
    precedingRecent.slice(0, -1),
    "99",
    null,
    "99",
    "2026-01-01T01:00:00.000Z",
  );
  await checkRecent("recent-all-limit", mixedRecent, null, 3, {});
  await checkRecent("recent-thread", mixedRecent, "t1", 10, {});
  await checkRecent("recent-query-words", mixedRecent, null, 10, { query: "HELLO world" });
  const manyWords = histEntry("9", "t1", "2026-01-01T01:00:00.000Z", {
    text: "w1 w2 w3 w4 w5 w6 w7 w8",
  });
  await checkRecent("recent-query-eight-word-cap", [...mixedRecent, manyWords], null, 10, {
    query: "w1 w2 w3 w4 w5 w6 w7 w8 w9 w10",
  });
  await checkRecent("recent-before", mixedRecent, null, 10, { before: "2026-01-01T00:10:00.000Z" });
  await checkRecent("recent-limit-zero", mixedRecent, null, 0, {});
  await checkRecent("recent-limit-negative", mixedRecent, null, -2, {});
  await checkRecent("recent-files-preserved", mixedRecent, "dm", 10, {});

  const rateLimit = async (label: string, input: Parameters<typeof telegramRateLimitStepNative>[0]) => {
    await check(label, runCauseEffect(telegramRateLimitStepNative(input)), telegramRateLimitDecision(input));
  };
  await rateLimit("rate-limit-clamp-low", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 0,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-clamp-high", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 120,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-missing-after", {
    isCallError: true,
    errorCode: 429,
    retryAfter: null,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-notice-boundary", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 5,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-notice-over", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 6,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-fail-not-429", {
    isCallError: true,
    errorCode: 500,
    retryAfter: 2,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-fail-not-call-error", {
    isCallError: false,
    errorCode: 429,
    retryAfter: 2,
    attempt: 0,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-fail-exhausted", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 2,
    attempt: 3,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });
  await rateLimit("rate-limit-retry-last-attempt", {
    isCallError: true,
    errorCode: 429,
    retryAfter: 2.5,
    attempt: 2,
    retries: 3,
    waitLimitS: 60,
    noticeS: 5,
  });

  const content = async (
    label: string,
    rendered: string,
    names: readonly (readonly [string, string])[],
    buttons: readonly { label: string; action: string; token: string }[],
  ) => {
    const prefixes = { accept: "a:", decline: "d:", stop: "s:" };
    await check(label, runCauseEffect(telegramContentNative(rendered, names, buttons, prefixes)), recorded(label));
  };
  await content("content-no-buttons", "hi @123", [["123", 'Ann <x> & "q"']], []);
  await content(
    "content-buttons",
    "pick one",
    [],
    [
      { label: "OK", action: "accept", token: "tok1" },
      { label: "Stop", action: "stop", token: "tok2" },
    ],
  );
  await content("content-unknown-name", "hey @999", [], []);
  await content(
    "content-multiple-mentions",
    "@123 and @⁠456 and @123",
    [
      ["123", "Ann"],
      ["456", "Bob"],
    ],
    [],
  );
  await content("content-no-mention", "plain <b>text</b>", [], [{ label: "No", action: "decline", token: "tok3" }]);
  await content("content-incomplete-placeholder", "open @123 tail", [["123", "Ann"]], []);

  const checkReactPlan = async (
    label: string,
    chatId: number,
    messageId: number,
    reaction: Parameters<typeof telegramReactPlan>[2],
    on: boolean,
  ) => {
    await check(
      label,
      runCauseEffect(telegramReactPlanNative(chatId, messageId, reaction, on)),
      telegramReactPlan(chatId, messageId, reaction, on),
    );
  };
  await checkReactPlan("react-received-on", -1001234567890, 42, "received", true);
  await checkReactPlan("react-done-on", -1001234567890, 42, "done", true);
  await checkReactPlan("react-failed-on", -1001234567890, 42, "failed", true);
  await checkReactPlan("react-stopped-on", -1001234567890, 42, "stopped", true);
  await checkReactPlan("react-received-off", -1001234567890, 42, "received", false);
  await checkReactPlan("react-done-off-dm", 55, 7, "done", false);
  await checkReactPlan("react-stopped-on-dm", 55, 7, "stopped", true);
  await check(
    "add-emoji-custom",
    runCauseEffect(telegramAddEmojiPlanNative(-1001234567890, 42, "🔥")),
    telegramAddEmojiPlan(-1001234567890, 42, "🔥"),
  );
  await check(
    "add-emoji-dm",
    runCauseEffect(telegramAddEmojiPlanNative(55, 7, "👀")),
    telegramAddEmojiPlan(55, 7, "👀"),
  );

  const routeMessage: InboundMessage = {
    dedupKey: "-100123:21",
    platformChannelId: "-100123",
    threadKey: "t1",
    target: { platformChannelId: "-100123", replyThreadId: "t1:21" },
    platformMessageId: "21",
    isDirect: false,
    requiresLink: true,
    authorId: "222",
    text: "hello",
    mentionedUserIds: [],
    files: [],
    replyTo: null,
  };
  const checkRouteEvent = async (label: string, event: TelegramUpdateEvent | null) => {
    await check(label, runCauseEffect(telegramRouteNative(event)), recorded(label));
  };
  await checkRouteEvent("route-none", null);
  await checkRouteEvent("route-message", { type: "message", message: routeMessage });
  await checkRouteEvent("route-removed-migrated", { type: "removed", migratedTo: "-100999" });
  await checkRouteEvent("route-removed-null", { type: "removed", migratedTo: null });
  await checkRouteEvent("route-renamed", { type: "renamed", title: "New Name" });
  await checkRouteEvent("route-action-approval", {
    type: "action",
    callbackQueryId: "cb1",
    action: {
      type: "approval",
      decision: "accept",
      token: "tok1",
      actorId: "222",
      target: { platformChannelId: "-100123", replyThreadId: "t1:21" },
      platformMessageId: "21",
    },
  });
  await checkRouteEvent("route-action-null", { type: "action", callbackQueryId: "cb9", action: null });
  const checkMentionIds = async (label: string, rendered: string) => {
    await check(label, runCauseEffect(telegramMentionIdsNative(rendered)), recorded(label));
  };
  await checkMentionIds("mention-ids-plain", "no placeholders here");
  await checkMentionIds("mention-ids-one", "a \uE000@12345\uE000 b");
  await checkMentionIds("mention-ids-word-joiner", "a \uE000@\u206012345\uE000 b");
  await checkMentionIds("mention-ids-dedup-order", "\uE000@222\uE000 x \uE000@111\uE000 y \uE000@222\uE000");
  await checkMentionIds("mention-ids-no-closing", "a \uE000@12345 b");
  await checkMentionIds("mention-ids-no-digits", "a \uE000@abc\uE000 b");
  await checkMentionIds("mention-ids-plain-at", "mail @12345 plain");
  await checkMentionIds("mention-ids-adjacent", "\uE000@1\uE000\uE000@22\uE000");
  const checkParseUpdate = async (label: string, text: string) => {
    const body = new TextEncoder().encode(text);
    await check(label, nullWhenRefused(runCauseEffect(telegramParseUpdateNative(text))), parseTelegramUpdate(body));
  };
  await checkParseUpdate("parse-update-valid", '{"update_id":1,"message":{"message_id":9,"text":"hi"}}');
  await checkParseUpdate("parse-update-empty", "");
  await checkParseUpdate("parse-update-invalid-json", "not json");
  await checkParseUpdate("parse-update-array", "[1,2,3]");
  await checkParseUpdate("parse-update-string", '"hello"');
  await checkParseUpdate("parse-update-number", "42");
  await checkParseUpdate("parse-update-null", "null");
  await checkParseUpdate("parse-update-lone-surrogate", '{"update_id":1,"message":{"text":"\\ud83d"}}');

  await check(
    "upload-gate-empty",
    runCauseEffect(telegramUploadGateNative(0, 100)),
    telegramUploadGateDecision(0, 100),
  );
  await check(
    "upload-gate-normal",
    runCauseEffect(telegramUploadGateNative(50, 100)),
    telegramUploadGateDecision(50, 100),
  );
  await check(
    "upload-gate-at-limit",
    runCauseEffect(telegramUploadGateNative(100, 100)),
    telegramUploadGateDecision(100, 100),
  );
  await check(
    "upload-gate-over-limit",
    runCauseEffect(telegramUploadGateNative(101, 100)),
    telegramUploadGateDecision(101, 100),
  );
  await check(
    "download-gate-no-token",
    runCauseEffect(telegramDownloadGateNative(false, 10, 100)),
    telegramDownloadGateDecision(false, 10, 100),
  );
  await check(
    "download-gate-no-token-precedence",
    runCauseEffect(telegramDownloadGateNative(false, 101, 100)),
    telegramDownloadGateDecision(false, 101, 100),
  );
  await check(
    "download-gate-too-large",
    runCauseEffect(telegramDownloadGateNative(true, 101, 100)),
    telegramDownloadGateDecision(true, 101, 100),
  );
  await check(
    "download-gate-at-limit",
    runCauseEffect(telegramDownloadGateNative(true, 100, 100)),
    telegramDownloadGateDecision(true, 100, 100),
  );
  await check(
    "download-gate-no-size",
    runCauseEffect(telegramDownloadGateNative(true, null, 100)),
    telegramDownloadGateDecision(true, null, 100),
  );

  await check(
    "answer-mode-at-limit",
    runCauseEffect(telegramAnswerModeNative(32_000, 32_000)),
    telegramAnswerModeDecision(32_000, 32_000),
  );
  await check(
    "answer-mode-over-limit",
    runCauseEffect(telegramAnswerModeNative(32_001, 32_000)),
    telegramAnswerModeDecision(32_001, 32_000),
  );
  await check(
    "answer-mode-empty",
    runCauseEffect(telegramAnswerModeNative(0, 32_000)),
    telegramAnswerModeDecision(0, 32_000),
  );
  await check(
    "answer-error-unparsable",
    runCauseEffect(telegramAnswerErrorNative(true)),
    telegramAnswerErrorDecision(true),
  );
  await check(
    "answer-error-other",
    runCauseEffect(telegramAnswerErrorNative(false)),
    telegramAnswerErrorDecision(false),
  );

  await check(
    "not-modified-match",
    runCauseEffect(telegramNotModifiedNative(true, 400, "Bad Request: message is not modified")),
    telegramNotModifiedDecision(true, 400, "Bad Request: message is not modified"),
  );
  await check(
    "not-modified-upper",
    runCauseEffect(telegramNotModifiedNative(true, 400, "MESSAGE IS NOT MODIFIED")),
    telegramNotModifiedDecision(true, 400, "MESSAGE IS NOT MODIFIED"),
  );
  await check(
    "not-modified-wrong-code",
    runCauseEffect(telegramNotModifiedNative(true, 403, "message is not modified")),
    telegramNotModifiedDecision(true, 403, "message is not modified"),
  );
  await check(
    "not-modified-not-call-error",
    runCauseEffect(telegramNotModifiedNative(false, null, "message is not modified")),
    telegramNotModifiedDecision(false, null, "message is not modified"),
  );
  await check(
    "not-modified-no-phrase",
    runCauseEffect(telegramNotModifiedNative(true, 400, "message changed")),
    telegramNotModifiedDecision(true, 400, "message changed"),
  );
  await check(
    "unparsable-match",
    runCauseEffect(telegramUnparsableNative(true, 400, "Bad Request: can't parse entities: Character '-' is reserved")),
    telegramUnparsableDecision(true, 400, "Bad Request: can't parse entities: Character '-' is reserved"),
  );
  await check(
    "unparsable-upper",
    runCauseEffect(telegramUnparsableNative(true, 400, "PARSE ENTITIES failed")),
    telegramUnparsableDecision(true, 400, "PARSE ENTITIES failed"),
  );
  await check(
    "unparsable-wrong-code",
    runCauseEffect(telegramUnparsableNative(true, 402, "can't parse entities")),
    telegramUnparsableDecision(true, 402, "can't parse entities"),
  );
  await check(
    "unparsable-not-call-error",
    runCauseEffect(telegramUnparsableNative(false, null, "can't parse entities")),
    telegramUnparsableDecision(false, null, "can't parse entities"),
  );
  await check(
    "unparsable-no-phrase",
    runCauseEffect(telegramUnparsableNative(true, 400, "entity parse failed")),
    telegramUnparsableDecision(true, 400, "entity parse failed"),
  );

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
