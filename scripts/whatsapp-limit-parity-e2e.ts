import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { WAMessage } from "@openbot/whatsapp/baileys";
import type { Effect } from "effect";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { WhatsAppChatState } from "../src/backend/messaging/whatsapp/whatsapp-chats";
import { whatsAppInbound } from "../src/backend/messaging/whatsapp/whatsapp-events";
import {
  whatsAppMentionNumbersNative,
  whatsAppSavedNamePartNative,
  whatsAppTextNative,
} from "../src/backend/messaging/whatsapp/whatsapp-native";
import {
  answersEveryMessage,
  isReadOnlyChat,
  whatsAppNumberForms,
  type WhatsAppSenderRules,
} from "../src/backend/messaging/whatsapp/whatsapp-senders";
import { nativeLibrary, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

type Content = NonNullable<WAMessage["message"]>;
type ContextInfo = NonNullable<NonNullable<Content["extendedTextMessage"]>["contextInfo"]>;
type Contact = NonNullable<Content["contactMessage"]>;

interface Case {
  name: string;
  run: () => unknown;
  expected: unknown;
}

interface Delivery {
  content: Content;
  key?: Partial<WAMessage["key"]>;
  rules?: WhatsAppSenderRules;
  ownNumber?: string;
  knownIds?: string[];
  chats?: WhatsAppChatState;
}

const SECONDS = 10_000_000 * 10;
const AT = SECONDS * 1000;
const SPAN = 10_000_000;
const OWN_NUMBER = "5521900000001";
const CONTACT = "5511987654321";
const CONTACT_JID = `${CONTACT}@s.whatsapp.net`;
const MESSAGE_ID = "M1";

const cases: Case[] = [];
const add = (name: string, run: () => unknown, expected: unknown): void => {
  cases.push({ name, run, expected });
};
const native = <T>(operation: Effect.Effect<T, { readonly cause: unknown }>): (() => Promise<T>) => {
  return () => runCauseEffect(operation);
};

const makeRules = (overrides: Partial<WhatsAppSenderRules> = {}): WhatsAppSenderRules => ({
  ownNumber: false,
  contacts: new Map([[CONTACT, "Ann"]]),
  groups: new Set(["g1@g.us"]),
  readOnly: new Set(["ro@g.us"]),
  everyMessage: new Set(["em@g.us", "ro@g.us"]),
  ...overrides,
});

async function deliver(delivery: Delivery) {
  const chats = delivery.chats ?? new WhatsAppChatState();
  for (const id of delivery.knownIds ?? []) chats.rememberKey(id, { fromMe: false, participant: null, text: "" });
  const event = await whatsAppInbound(
    {
      key: { remoteJid: CONTACT_JID, id: MESSAGE_ID, fromMe: false, ...delivery.key },
      message: delivery.content,
      messageTimestamp: SECONDS,
      pushName: "Ann",
    },
    {
      me: { number: delivery.ownNumber ?? OWN_NUMBER, lid: null },
      openedAt: AT,
      now: AT,
      rules: delivery.rules ?? makeRules(),
      chats,
      isOwnPost: () => false,
      threadOf: () => null,
      numberForLid: async () => null,
    },
  );
  return { event, chats };
}

async function receivedMessage(delivery: Delivery) {
  const { event } = await deliver(delivery);
  assert.ok(event?.type === "message", "The message did not arrive.");
  return event.message;
}

async function savedText(content: Content): Promise<string | undefined> {
  const { chats } = await deliver({ content });
  return chats.recent(CONTACT_JID, null, 10)[0]?.text;
}

const limit = (overrides: { isCancel?: boolean; spans?: number[]; pausedUntil?: number }) => () =>
  bridgeValue({
    op: "messagingDriverLogic.waSelfChatLimit",
    at: AT,
    isCancel: false,
    spans: [],
    pausedUntil: 0,
    ...overrides,
  });
const spansBefore = (count: number): number[] => Array.from({ length: count }, (_, index) => SPAN - count + index);

add("limit-cancel", limit({ isCancel: true, spans: [SPAN - 1], pausedUntil: AT + 60_000 }), {
  action: "allow",
  spans: [9_999_999],
  pausedUntil: 100_000_060_000,
});
add("limit-paused", limit({ spans: [SPAN], pausedUntil: AT + 1 }), {
  action: "paused",
  spans: [10_000_000],
  pausedUntil: 100_000_000_001,
});
add("limit-prune-allow", limit({ spans: [SPAN - 2160, SPAN - 2159, SPAN - 1] }), {
  action: "allow",
  spans: [9_997_841, 9_999_999, 10_000_000],
  pausedUntil: 0,
});
add("limit-dedup-current-span", limit({ spans: [SPAN, SPAN - 1] }), {
  action: "allow",
  spans: [10_000_000, 9_999_999],
  pausedUntil: 0,
});
add("limit-at-limit-allow", limit({ spans: spansBefore(29) }), {
  action: "allow",
  spans: Array.from({ length: 30 }, (_, index) => 9_999_971 + index),
  pausedUntil: 0,
});
add("limit-over-limit-pause", limit({ spans: spansBefore(30) }), {
  action: "pause",
  spans: [],
  pausedUntil: 100_000_600_000,
});
add("limit-window-boundary", limit({ spans: [SPAN - 60, ...spansBefore(29)] }), {
  action: "allow",
  spans: [9_999_940, ...Array.from({ length: 30 }, (_, index) => 9_999_971 + index)],
  pausedUntil: 0,
});
add("limit-pause-expiry", limit({ pausedUntil: AT }), {
  action: "allow",
  spans: [10_000_000],
  pausedUntil: 100_000_000_000,
});

const texts: [string, string, string][] = [
  ["text-plain", "hello world", "hello world"],
  ["text-headings", "# Title\n## Subtitle", "*Title*\n*Subtitle*"],
  ["text-deep-heading", "####### seven", "####### seven"],
  ["text-heading-bullet", "# * item", "*• item*"],
  ["text-bullets", "* one\n+ two\n  * three", "• one\n• two\n  • three"],
  [
    "text-bold-italic-strike",
    "**bold** and *ital* and ~~gone~~ and __strong__",
    "*bold* and _ital_ and ~gone~ and *strong*",
  ],
  [
    "text-links",
    "[label](https://x.dev/a) and [https://x.dev/a](https://x.dev/a) and ![alt](https://x.dev/i.png)",
    "label (https://x.dev/a) and https://x.dev/a and alt (https://x.dev/i.png)",
  ],
  ["text-code-span", "use `a *b* [x](y)` raw", "use `a *b* [x](y)` raw"],
  [
    "text-fence-info",
    "```ts\nconst x = **raw**;\n```\nafter **bold**",
    "```\nconst x = **raw**;\n```\nafter *bold*",
  ],
  ["text-italic-boundaries", "a*b* c *d* e * f *g*2 h", "a*b* c _d_ e * f *g*2 h"],
  ["text-incomplete-placeholder", "mark \uE00Fhere\uE00F end", "mark *here* end"],
  ["text-unicode", "héllo 🌍 **café**", "héllo 🌍 *café*"],
  ["text-bold-unclosed", "**open and *semi", "**open and *semi"],
  ["text-empty-link", "[a]() and [](https://x.dev)", "[a]() and [](https://x.dev)"],
  ["text-heading-seven-hashes", "####### Not a heading", "####### Not a heading"],
  ["text-heading-indented", "   # Inside\n    # Outside", "*Inside*\n    # Outside"],
  ["text-heading-inline-bold", "# Title **bold** end", "*Title *bold* end*"],
  ["text-bullets-variants", "- one\n* two\n+ three\n1. numbered", "- one\n• two\n• three\n1. numbered"],
  [
    "text-bold-italic-strike-under",
    "**bold** and *it* and ~~gone~~ and __b2__ and _under_",
    "*bold* and _it_ and ~gone~ and *b2* and _under_",
  ],
  ["text-multiple-bold", "**a** mid **b**", "*a* mid *b*"],
  [
    "text-links-hosts",
    "[label](https://example.com) ![alt](https://i.example/x.png) [https://same.example](https://same.example)",
    "label (https://example.com) alt (https://i.example/x.png) https://same.example",
  ],
  ["text-link-with-title", '[x](https://e.example "title")', '[x](https://e.example "title")'],
  ["text-code-span-bold", "`code **raw**` plain **bold**", "`code **raw**` plain *bold*"],
  ["text-code-span-link", "`[x](https://e.example)`", "`[x](https://e.example)`"],
  ["text-fence-info-string", '```ts\nconst x = "**raw**";\n```\nafter', '```\nconst x = "**raw**";\n```\nafter'],
  ["text-fence-unclosed", "before\n```\n**raw**", "before\n```\n**raw**"],
  ["text-italic-boundaries-spaced", "a *it* b word*no* end * spaced *", "a _it_ b word*no* end * spaced *"],
  ["text-italic-before-word", "*it*word", "*it*word"],
  ["text-incomplete-bold", "**open and ~~open", "**open and ~~open"],
  ["text-placeholder-char", "a\uE00Fb and **c**", "a*b and *c*"],
  ["text-unicode-astral", "héllo 😀 **café** \\nplain", "héllo 😀 *café* \\nplain"],
];
for (const [name, markdown, expected] of texts) add(name, native(whatsAppTextNative(markdown)), expected);

const mentions: [string, string, string[]][] = [
  ["mention-plain", "hi @12345 there", ["12345"]],
  ["mention-dedup-order", "@12345 @67890 @12345", ["12345", "67890"]],
  ["mention-too-short", "@1234", []],
  ["mention-twenty-digits", "@12345678901234567890 done", ["12345678901234567890"]],
  ["mention-twenty-one-digits", "@123456789012345678901 done", []],
  ["mention-letter-after", "@12345a", []],
  ["mention-underscore-after", "@12345_", []],
  ["mention-underscore-before", "_@12345", []],
  ["mention-email-like", "a@12345.com", []],
  ["mention-double-at", "@@12345", []],
  ["mention-paren-before", "(@12345)", ["12345"]],
  ["mention-in-fence", "```\n@12345\n``` @67890", ["67890"]],
  ["mention-unclosed-fence", "``` @12345", []],
  ["mention-in-code-span", "`@12345` @67890", ["67890"]],
  ["mention-code-join", "@12`x`34567", ["1234567"]],
  ["mention-fence-join", "@12```x```34567", ["1234567"]],
  ["mention-code-span-newline", "`@12345\nmore` @67890", ["12345", "67890"]],
  ["mention-unicode-before", "é@12345 😀@67890", ["12345", "67890"]],
];
for (const [name, text, expected] of mentions) add(name, native(whatsAppMentionNumbersNative(text)), expected);

const senderDecision = (key: Partial<WAMessage["key"]>, rules: Partial<WhatsAppSenderRules> = {}) => async () => {
  const chatJid = key.remoteJid ?? CONTACT_JID;
  const { event, chats } = await deliver({
    content: { extendedTextMessage: { text: "hi", contextInfo: { mentionedJid: [`${OWN_NUMBER}@s.whatsapp.net`] } } },
    key,
    rules: makeRules(rules),
  });
  if (event?.type === "message") return "allow";
  if (event?.type === "pairing") return "pair";
  return chats.recent(chatJid, null, 10).length > 0 ? "save" : "ignore";
};
const groupKey = { remoteJid: "g1@g.us", participant: "999@s.whatsapp.net" };
const otherGroupKey = { remoteJid: "other@g.us", participant: "999@s.whatsapp.net" };
const shortContactKey = { remoteJid: "551187654321@s.whatsapp.net" };
const unknownKey = { remoteJid: "9999999@s.whatsapp.net" };
const hiddenNumberKey = { remoteJid: "777@lid" };
add("sender-self-chat", senderDecision({ remoteJid: `${OWN_NUMBER}@s.whatsapp.net`, fromMe: true }), "allow");
add("sender-group-allowed", senderDecision(groupKey), "allow");
add("sender-group-readonly", senderDecision(groupKey, { readOnly: new Set(["g1@g.us"]) }), "save");
add("sender-group-not-allowed", senderDecision(otherGroupKey), "ignore");
add("sender-fromme-group-save", senderDecision({ remoteJid: "g1@g.us", fromMe: true }), "save");
add("sender-fromme-group-ignore", senderDecision({ remoteJid: "other@g.us", fromMe: true }), "ignore");
add("sender-fromme-contact-save", senderDecision({ ...shortContactKey, fromMe: true }), "save");
add("sender-fromme-contact-ignore", senderDecision({ remoteJid: "999@s.whatsapp.net", fromMe: true }), "ignore");
add("sender-contact-allow", senderDecision({}), "allow");
add("sender-contact-readonly-save", senderDecision(shortContactKey, { readOnly: new Set([CONTACT]) }), "save");
add("sender-unknown-pair", senderDecision(unknownKey), "pair");
add("sender-unknown-own-ignore", senderDecision(unknownKey, { ownNumber: true }), "ignore");
add("sender-no-author-ignore", senderDecision(hiddenNumberKey), "ignore");
add("sender-no-author-own-ignore", senderDecision(hiddenNumberKey, { ownNumber: true }), "ignore");

const numberForms: [string, string[]][] = [
  ["number-forms-brazil-nine", ["5511987654321", "551187654321"]],
  ["number-forms-brazil-no-nine", ["551187654321", "5511987654321"]],
  ["number-forms-mexico-one", ["5215551234567", "525551234567"]],
  ["number-forms-mexico-no-one", ["525551234567", "5215551234567"]],
  ["number-forms-other", ["14155552671"]],
  ["number-forms-brazil-short", ["5512345678"]],
  ["number-forms-brazil-bad-area", ["5501987654321"]],
];
for (const [name, expected] of numberForms) add(name, () => whatsAppNumberForms(expected[0] ?? ""), expected);

add("every-message-yes", () => answersEveryMessage(makeRules(), "em@g.us"), true);
add("every-message-readonly", () => answersEveryMessage(makeRules(), "ro@g.us"), false);
add("every-message-no", () => answersEveryMessage(makeRules(), "other@g.us"), false);

const readOnlyContact = makeRules({ readOnly: new Set([CONTACT]) });
add("readonly-group", () => isReadOnlyChat(makeRules(), "ro@g.us"), true);
add("readonly-group-no", () => isReadOnlyChat(makeRules(), "g1@g.us"), false);
add("readonly-contact-form", () => isReadOnlyChat(readOnlyContact, "551187654321@s.whatsapp.net"), true);
add("readonly-device-suffix", () => isReadOnlyChat(readOnlyContact, "5511987654321:5@s.whatsapp.net"), true);
add("readonly-unknown", () => isReadOnlyChat(makeRules(), "999@s.whatsapp.net"), false);

const messageTexts: [string, Content, string][] = [
  ["message-text-conversation-wins", { conversation: " hi ", extendedTextMessage: { text: "ext" } }, "hi"],
  ["message-text-empty-conversation-wins", { conversation: "", extendedTextMessage: { text: "ext" } }, ""],
  ["message-text-extended-fallback", { extendedTextMessage: { text: " ext " } }, "ext"],
  ["message-text-image-caption", { imageMessage: { caption: " cap " } }, "cap"],
  [
    "message-text-video-before-document",
    { videoMessage: { caption: "vid" }, documentMessage: { caption: "doc" } },
    "vid",
  ],
  ["message-text-contacts-fallback", { contactMessage: { displayName: "Ann" } }, "[Contact: Ann]"],
  ["message-text-unicode-trim", { conversation: "\u00A0hi\u2003" }, "hi"],
];
for (const [name, content, expected] of messageTexts) add(name, () => savedText(content), expected);

const mentionOf = (user: string): ContextInfo => ({ mentionedJid: [`${user}@s.whatsapp.net`] });
const mentionedUsers = (content: Content) => async () => (await receivedMessage({ content })).mentionedUserIds;
add("context-kind-none", mentionedUsers({ conversation: "hi" }), []);
add(
  "context-kind-extended-wins",
  mentionedUsers({
    extendedTextMessage: { text: "hi", contextInfo: mentionOf("101") },
    imageMessage: { contextInfo: mentionOf("102") },
  }),
  ["101"],
);
add(
  "context-kind-image-fallthrough",
  mentionedUsers({
    imageMessage: { contextInfo: mentionOf("102") },
    contactMessage: { contextInfo: mentionOf("106") },
  }),
  ["102"],
);
add(
  "context-kind-contacts-array",
  mentionedUsers({ contactsArrayMessage: { contacts: [], contextInfo: mentionOf("107") } }),
  ["107"],
);

const withMentions = (text: string, ownNumber: string, mentionedJid: string[]) => async () => {
  const content = { extendedTextMessage: { text, contextInfo: { mentionedJid } } };
  return (await receivedMessage({ content, ownNumber })).text;
};
add("with-mentions-own-removed", withMentions("hi @123 there", "123", ["123@s.whatsapp.net"]), "hi there");
add("with-mentions-other-kept", withMentions("hi @123 there", "777", ["123@s.whatsapp.net"]), "hi @123 there");
add("with-mentions-null-user", withMentions("hi @123", "777", [""]), "hi @123");
add("with-mentions-multiple", withMentions("@1 @1 @2", "1", ["1@s.whatsapp.net", "2@s.whatsapp.net"]), "@2");
add("with-mentions-whitespace", withMentions("a  b\n\nc\nd", "777", []), "a b c\nd");
add("with-mentions-trim", withMentions("  hi  ", "777", []), "hi");

const dedupKey = (chat: string | null, id: string | null) => () =>
  bridgeValue({ op: "messagingDriverLogic.waDedupKey", chat, id });
add("dedup-key-join", dedupKey("5511@s.whatsapp.net", "ID1"), "5511@s.whatsapp.net:ID1");
add("dedup-key-no-chat", dedupKey(null, "ID1"), null);
add("dedup-key-no-id", dedupKey("5511@s.whatsapp.net", null), null);
add("dedup-key-empty-chat", dedupKey("", "ID1"), null);
add("dedup-key-empty-id", dedupKey("5511@s.whatsapp.net", ""), null);

const contactLists: [string, Contact[], string][] = [
  ["contacts-empty", [], ""],
  ["contacts-display-name", [{ displayName: " Ann Lee " }], "[Contact: Ann Lee]"],
  ["contacts-fn", [{ vcard: "BEGIN:VCARD\nFN:Jane Doe\nEND:VCARD" }], "[Contact: Jane Doe]"],
  ["contacts-display-wins", [{ displayName: "Display", vcard: "FN:Card Name" }], "[Contact: Display]"],
  ["contacts-structured-n", [{ vcard: "N:Doe;Jane;;;" }], "[Contact: Doe Jane]"],
  [
    "contacts-phones",
    [{ vcard: "FN:Jane\nTEL;TYPE=CELL:tel:+1 555 0100\nTEL:222" }],
    "[Contact: Jane +1 555 0100, 222]",
  ],
  ["contacts-phone-limit", [{ vcard: "FN:J\nTEL:1\nTEL:2\nTEL:3\nTEL:4\nTEL:5\nTEL:6" }], "[Contact: J 1, 2, 3, 4, 5]"],
  ["contacts-folded", [{ vcard: "FN:Jane\n Doe" }], "[Contact: JaneDoe]"],
  ["contacts-escapes", [{ vcard: "FN:Doe\\, Jane\\; Sr." }], "[Contact: Doe, Jane; Sr.]"],
  ["contacts-literal-newline", [{ displayName: "Ann\\nLee" }], "[Contact: Ann Lee]"],
  ["contacts-field-slice", [{ displayName: "a".repeat(140) }], `[Contact: ${"a".repeat(128)}]`],
  ["contacts-group-key", [{ vcard: "item1.TEL;TYPE=CELL:+1 555" }], "[Contact: +1 555]"],
  ["contacts-empty-details", [{ displayName: "  ", vcard: "FN:\nTEL:tel:" }], "[Contact]"],
  ["contacts-lowercase-key", [{ vcard: "fn:low" }], "[Contact: low]"],
  ["contacts-crlf", [{ vcard: "FN:Jane\r\nTEL:111\r\n" }], "[Contact: Jane 111]"],
  [
    "contacts-limit",
    Array.from({ length: 21 }, (_, index) => ({ displayName: `N${index}` })),
    Array.from({ length: 20 }, (_, index) => `[Contact: N${index}]`).join("\n"),
  ],
  [
    "contacts-multiple",
    [{ displayName: "Ann" }, { vcard: "FN:Bob\nTEL:999" }],
    "[Contact: Ann]\n[Contact: Bob 999]",
  ],
];
for (const [name, contacts, expected] of contactLists)
  add(name, () => savedText({ contactsArrayMessage: { contacts } }), expected);

const fileName = (content: Content) => async () => (await receivedMessage({ content })).files[0]?.name;
const imageNames: [string, string | null, string][] = [
  ["ext-jpeg-rename", "image/jpeg", "image-M1.jpg"],
  ["ext-png", "image/png", "image-M1.png"],
  ["ext-null-mime", null, "image-M1.jpg"],
];
for (const [name, mimetype, expected] of imageNames) add(name, fileName({ imageMessage: { mimetype } }), expected);
const videoNames: [string, string, string][] = [
  ["ext-with-params", "image/jpeg; charset=utf-8", "video-M1.jpg"],
  ["ext-uppercase", "IMAGE/JPEG", "video-M1.mp4"],
  ["ext-jpeg-inside", "image/x-jpeg", "video-M1.x-jpg"],
  ["ext-jpeg2000", "image/jpeg2000", "video-M1.jpg2000"],
  ["ext-plus", "image/svg+xml", "video-M1.svg+xml"],
  ["ext-dot", "image/x.icon", "video-M1.x.icon"],
  ["ext-too-long", "image/verylongsubtype", "video-M1.mp4"],
  ["ext-empty-subtype", "image/", "video-M1.mp4"],
  ["ext-no-slash", "jpeg", "video-M1.mp4"],
  ["ext-extra-slash", "a/b/c", "video-M1.b"],
  ["ext-trimmed", "image/ png ", "video-M1.png"],
  ["ext-trailing-semicolon", "image/png;", "video-M1.png"],
  ["ext-inner-space", "image/p ng", "video-M1.mp4"],
];
for (const [name, mimetype, expected] of videoNames) add(name, fileName({ videoMessage: { mimetype } }), expected);

const savedNames: [string, string, string][] = [
  ["saved-name-plain", "report.pdf", "report.pdf"],
  ["saved-name-collapse-runs", "my file (final)!.pdf", "my_file_final_.pdf"],
  ["saved-name-leading-strip", "...__..hidden", "hidden"],
  ["saved-name-leading-spaces", "  hello world", "hello_world"],
  ["saved-name-hyphens-kept", "a--b---c.txt", "a--b---c.txt"],
  ["saved-name-empty", "", ""],
  ["saved-name-only-punct", "!!!", ""],
  ["saved-name-long-ascii", "a".repeat(150), "a".repeat(100)],
  ["saved-name-unicode-letters", "café ☕.png", "café_.png"],
  ["saved-name-combining-mark", "e\u0301.txt", "e_.txt"],
  [
    "saved-name-astral-slice",
    `${"a".repeat(50)}😀${"b".repeat(60)}`,
    `${"a".repeat(39)}_${"b".repeat(60)}`,
  ],
];
for (const [name, input, expected] of savedNames) add(name, native(whatsAppSavedNamePartNative(input)), expected);

const association = (associationType: number, parentId: string | null): Content => ({
  messageContextInfo: {
    messageAssociation: { associationType, parentMessageKey: parentId === null ? null : { id: parentId } },
  },
});
const SECOND_UPLOAD = 10;
const OTHER_ASSOCIATION = 1;
const isSecondCopy = (content: Content, knownIds: string[]) => async () => {
  const { event } = await deliver({ content, knownIds });
  return event === null;
};
const text = { conversation: "hi" };
add("first-copy-level-zero", isSecondCopy({ ...text, ...association(SECOND_UPLOAD, "P0") }, ["P0"]), true);
add(
  "first-copy-level-zero-other-known",
  isSecondCopy({ ...text, ...association(SECOND_UPLOAD, "P0") }, ["P1"]),
  false,
);
add(
  "first-copy-deeper",
  isSecondCopy({ ephemeralMessage: { message: { ...text, ...association(SECOND_UPLOAD, "P1") } } }, ["P1"]),
  true,
);
add("first-copy-no-parent", isSecondCopy({ ...text, ...association(SECOND_UPLOAD, null) }, ["P0"]), false);
add("first-copy-no-hit", isSecondCopy({ ...text, ...association(OTHER_ASSOCIATION, "PX") }, ["PX"]), false);
add("first-copy-empty", isSecondCopy(text, ["P0"]), false);

const REVOKE = 0;
const MESSAGE_EDIT = 14;
const savedAfterChange = (type: number | null) => async () => {
  const chats = new WhatsAppChatState();
  await deliver({ content: { conversation: "old" }, chats });
  await deliver({
    content: { protocolMessage: { key: { id: MESSAGE_ID }, type, editedMessage: { conversation: "new" } } },
    key: { id: "M2" },
    chats,
  });
  return chats.recent(CONTACT_JID, null, 10).map((entry) => entry.text);
};
add("saved-change-revoke", savedAfterChange(REVOKE), []);
add("saved-change-edit", savedAfterChange(MESSAGE_EDIT), ["new"]);
add("saved-change-other", savedAfterChange(3), ["old"]);
add("saved-change-null", savedAfterChange(null), ["old"]);

const driver = nativeLibrary("messaging/whatsapp/whatsapp-driver");
const threadKeys: [string, string | null, string][] = [
  ["thread-key-null", null, "dm"],
  ["thread-key-with-reply", "abc:123", "abc"],
  ["thread-key-only", "abc", "abc"],
  ["thread-key-empty", "", ""],
  ["thread-key-leading-colon", ":x", ""],
];
for (const [name, replyThreadId, expected] of threadKeys)
  add(name, () => requireNative(driver.select("text", { op: "threadKey", replyThreadId })), expected);
const quoteIds: [string, string | null, string | null][] = [
  ["quote-id-null-thread", null, null],
  ["quote-id-dm-thread", "dm:123", "123"],
  ["quote-id-plain-thread", "abc", "abc"],
  ["quote-id-trailing-colon", "abc:", "abc"],
  ["quote-id-empty", "", null],
  ["quote-id-leading-colon", ":123", "123"],
  ["quote-id-three-parts", "a:b:c", "b"],
  ["quote-id-bare-dm", "dm", null],
];
for (const [name, replyThreadId, expected] of quoteIds)
  add(name, () => requireNative(driver.select("nullableText", { op: "quoteId", replyThreadId })), expected);

const recentMessages = (platformChannelId: string, ownNumber: string | null, authorIds: string[]) => () =>
  requireNative(
    driver({
      op: "recent",
      platformChannelId,
      ownNumber,
      limit: 0,
      saved: authorIds.map((authorId) => ({ authorId })),
    }),
  );
add("directions-own-chat", recentMessages("111@s.whatsapp.net", "111", ["111", "222", ""]), { messages: [{}, {}, {}] });
add("directions-null-own", recentMessages("111@s.whatsapp.net", null, ["111"]), { messages: [{}] });
add("directions-outgoing-incoming", recentMessages("g1@g.us", "111", ["111", "222", "333"]), {
  messages: [{ direction: "outgoing" }, { direction: "incoming" }, { direction: "incoming" }],
});
add("directions-empty-author", recentMessages("g1@g.us", "111", [""]), { messages: [{}] });
add("directions-empty-list", recentMessages("g1@g.us", "111", []), { messages: [] });

const maskedNumbers: [string, string, string][] = [
  ["masked-short", "123", "123"],
  ["masked-exactly-four", "1234", "1234"],
  ["masked-five", "12345", "+•2345"],
  ["masked-long", "5511987654321", "+•••••••••4321"],
  ["masked-empty", "", ""],
];
for (const [name, number, expected] of maskedNumbers)
  add(name, () => requireNative(driver.select("text", { op: "maskedNumber", number })), expected);

assert.ok(cases.length > 0, "This script has no cases.");
const results: Array<{ name: string; pass: boolean; actual?: unknown; expected?: unknown }> = [];
for (const { name, run, expected } of cases) {
  const actual = await run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "whatsapp-limit-parity");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, cases: results.filter((entry) => !entry.pass) })}\n`);
assert.equal(failed, 0, `${failed} whatsapp-limit-parity case(s) differ. See ${join(directory, "report.json")}`);
