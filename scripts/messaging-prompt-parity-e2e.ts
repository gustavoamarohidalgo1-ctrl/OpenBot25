import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import type { MessagingPromptInput, MessagingRefusalSnapshot, MessagingTelegramNotReadySnapshot, MessagingTooLargeSnapshot } from "../src/backend/messaging/messaging-prompt";

import { messagingIntegrationsSectionIndexNative, messagingPromptTextNative, messagingQuietAnswerNative, messagingRefusalNative, messagingRoleNameNative, messagingStoppedTextNative, messagingTelegramNotReadyNative, messagingTooLargeNative, messagingUnconfirmedNoteNative } from "../src/backend/messaging/messaging-prompt-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/messaging-prompt-parity-e2e");

type StopReason =
  | { readonly kind: "keys" | "access" | "removed" }
  | { readonly kind: "moved"; readonly relinkedAs: string | null };

const EXPECTED: Readonly<Record<string, string>> = {
  "slack-mention-group": "sha256:13d451c8cfea537a759a7cd6bcdce66d018c80a24fd790b688d4b4f66e3001ba",
  "slack-direct-owner-posts": "sha256:8cfb01929fb874cdabed3706dfa0bb7edd6c9ae494f365c772dfb1e08c09d8f3",
  "slack-direct-plain": "sha256:b14cb389abf610426340f56e21519acdcfeeca5fd811a71b8296644d2d662321",
  "whatsapp-agent-owner": "sha256:e5d187892eaaf234a7748159864a576b49969ef700816021c0c74943216700dd",
  "telegram-owner-yourself": "sha256:e0b39297dd7a3ce90dd79b84d4a73e2bc39177fa25400a8670592251b2775272",
  "guidance-read": "sha256:2c5da462e713338ba5bbe271c4669217d012da95eb19eb19153832a72f6632cd",
  "discord-every-message": "sha256:10f02d0d5bf11dfe4911120a5f3f9e83ea5249b8fc69cfff38d88413ae8302ef",
  "whatsapp-group-guidance": "sha256:1852868b2b76c23a35209805d669b360e3495ae9effcb007c85f0c51c5ccffe8",
  "context-bounded": "sha256:b8a586fb82e5477bf7888a90641767542d8a65dddf5bcf29db97bfd5d7a2d5c2",
  "context-with-missing-ids": "sha256:28a9f0e5da2087297531390288b914abdc7baf26a14de6bfe89d3985d6756e62",
  "reply-to-long": "sha256:c3648eadab9f2764aafc4e0945e9e3f58ef99b102e495f0ff332deeca1ae7674",
  "reply-to-astral-complete-pair": "sha256:57ee5bd363070cf0872ca23573d8dbbf8262433852c2e26c53b454f55a887451",
  "reply-to-astral-split-fallback": "sha256:ba1e546c0e19e7a4bd46f3dcd024d07128bf3610e26ca7724bb1952df9b70dac",
  "memories-rendered": "sha256:64db40e18f8bdfbcb5ff8032490bb90ba2de4dfd46578701980c3e7de6c656ae",
  "empty-text-skipped-files": "sha256:c0f9aab6f5e4021af7c7d52b4f9e8f2d32fac79bca9c3c8a2d76f20373f72f0a",
  "stopped-keys-slack":
    '"This connection does not run: OpenBot cannot read its saved keys. Tell the user to connect Slack again in Marketplace > Apps > Slack."',
  "stopped-access-discord":
    '"This connection does not run: Discord no longer accepts OpenBot here, because the app or bot was removed or its access ended. Tell the user to connect it again in Marketplace > Apps > Discord."',
  "stopped-moved-relinked":
    '"This Telegram group became a supergroup and got a new id, so this link does not run. The group is linked again as connection conn-9: use that connection."',
  "stopped-moved-no-relink":
    '"This Telegram group became a supergroup and got a new id, so this link does not run. The bot is still in the group. Tell the user to link the group again in Marketplace > Apps > Telegram > Link a chat."',
  "stopped-moved-empty-relink":
    '"This Telegram group became a supergroup and got a new id, so this link does not run. The bot is still in the group. Tell the user to link the group again in Marketplace > Apps > Telegram > Link a chat."',
  "stopped-removed-slack":
    '"This Telegram chat link does not run: the bot was removed from the chat, or the group became a supergroup and got a new id. Tell the user to check that the bot is in the chat, then link the chat again in Marketplace > Apps > Slack > Link a chat."',
  "too-large-not-error-code": "true",
  "too-large-code": "true",
  "too-large-message-code": "true",
  "too-large-message-suffix": "true",
  "too-large-other": "false",
  "too-large-not-error-plain": "false",
  "role-name-short": '"Ann"',
  "role-name-exact-limit": '"12345"',
  "role-name-cut": '"12345"',
  "role-name-astral-split": '"abcd"',
  "role-name-astral-complete": '"abcd😀"',
  "quiet-plain": "true",
  "quiet-spaced": "true",
  "quiet-starred": "true",
  "quiet-backtick-dot": "true",
  "quiet-last-line": "true",
  "quiet-first-line-only": "false",
  "quiet-lowercase": "false",
  "quiet-trailing-dot": "true",
  "quiet-empty": "false",
  "quiet-crlf-last-line": "true",
  "refusal-whatsapp":
    '"WhatsApp refused the message: whatsapp_463. It was not delivered. Do not post it again: tell the user that WhatsApp did not deliver it."',
  "refusal-local-place_not_allowed":
    '"OpenBot sent nothing: the user did not allow this WhatsApp chat. Tell the user to open Marketplace, then Apps, then WhatsApp, and to use Add contact or Add group for this chat. Then the post can go to it."',
  "refusal-local-place_read_only":
    '"OpenBot sent nothing: the user made this WhatsApp chat read only. OpenBot reads it but never posts in it. Do not post it again: give the result in the conversation that you answer."',
  "refusal-local-not_connected":
    '"WhatsApp is not connected on this number now. Tell the user to open Marketplace, then Apps, then WhatsApp, and to use Reconnect or Link again for this number."',
  "refusal-local-not_linked":
    '"WhatsApp is not connected on this number now. Tell the user to open Marketplace, then Apps, then WhatsApp, and to use Reconnect or Link again for this number."',
  "refusal-local-not_confirmed":
    '"WhatsApp did not confirm the message. It can be in the chat already, or it can be missing. Do not post it again only because of this error: tell the user to check the chat."',
  "refusal-local-no-account": '"NO ACCOUNT TEXT"',
  "refusal-local-miss":
    '"The platform refused the call: chat_postMessage_failed. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-local-not-error":
    '"The platform refused the call: no_answer. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-discord-not-linked":
    '"This Discord server is not linked to this OpenBot server now. Another OpenBot server of the user may answer there. Tell the user to open Marketplace, then Apps, then Discord, and to select Reconnect for this Discord server if this server must answer there."',
  "refusal-discord-other":
    '"The platform refused the call: missing_access. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-discord-local-first":
    '"WhatsApp did not confirm the message. It can be in the chat already, or it can be missing. Do not post it again only because of this error: tell the user to check the chat."',
  "refusal-telegram-503":
    '"OpenBot on this computer is not connected to the OpenBot service now. Telegram calls go through that service, so Telegram did not refuse this call, and the connection and place ids are not the cause. OpenBot connects again by itself. When a Telegram call fails again in a few minutes, tell the user that OpenBot on this computer cannot connect to its service, and that the computer must be online and signed in to OpenBot."',
  "refusal-telegram-504":
    '"The OpenBot service did not answer this Telegram call in time. Telegram did not refuse it, and the connection and place ids are not the cause."',
  "refusal-telegram-other":
    '"The platform refused the call: telegram_500. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-slack-api":
    '"The platform refused the call: channel_not_found. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-other-no-answer":
    '"The platform refused the call: no_answer. Check the connection and place ids with openbot.messaging_list_places."',
  "refusal-not-error":
    '"The platform refused the call: no_answer. Check the connection and place ids with openbot.messaging_list_places."',
  "not-ready-signed-out": '"RELAY_UNAVAILABLE"',
  "not-ready-signed-out-refused": '"RELAY_UNAVAILABLE"',
  "not-ready-no-host-certificate": '"RELAY_UNAVAILABLE"',
  "not-ready-online": '"SERVICE_UNAVAILABLE"',
  "not-ready-online-certificate": '"SERVICE_UNAVAILABLE"',
  "not-ready-connecting-refused": '"SERVICE_UNAVAILABLE"',
  "not-ready-unavailable-refused": '"SERVICE_UNAVAILABLE"',
  "not-ready-connecting-certificate": '"RELAY_CERTIFICATE"',
  "not-ready-unavailable-certificate": '"RELAY_CERTIFICATE"',
  "not-ready-connecting-none": '"RELAY_UNREACHABLE"',
  "not-ready-unavailable-none": '"RELAY_UNREACHABLE"',
  "not-ready-other-failure": '"RELAY_UNREACHABLE"',
  "section-index-empty": "null",
  "section-index-first": "0",
  "section-index-middle": "1",
  "section-index-duplicate-first": "1",
  "section-index-missing": "null",
  "section-index-empty-name": "0",
  "unconfirmed-note-no-files-skipped": '""',
  "unconfirmed-note-no-files": '""',
  "unconfirmed-note-sent": '" The files of this post were sent."',
  "unconfirmed-note-skipped": '" These files were not sent: a.png, b.pdf."',
  "unconfirmed-note-one-skipped": '" These files were not sent: only.txt."',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function expectCase(label: string, actual: unknown): void {
  assert.equal(outcome(() => actual), EXPECTED[label], `${label} differs`);
}

const base: MessagingPromptInput = {
  platform: "slack",
  workspaceName: "Acme",
  isDirect: false,
  fromOwner: false,
  postsAsOwner: false,
  place: "general",
  authorName: "Ann",
  authorId: "U1",
  mentioned: true,
  everyMessage: false,
  text: "hello there",
  context: [],
  replyTo: null,
  skippedFiles: [],
  memories: [],
  guidanceRead: false,
};

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });

  const cases: string[] = [];
  const check = async (label: string, input: MessagingPromptInput) => {
    const actual = await runCauseEffect(messagingPromptTextNative(input));
    expectCase(label, actual);
    cases.push(label);
  };

  await check("slack-mention-group", base);
  await check("slack-direct-owner-posts", { ...base, isDirect: true, postsAsOwner: true, mentioned: false });
  await check("slack-direct-plain", { ...base, isDirect: true, mentioned: false });
  await check("whatsapp-agent-owner", {
    ...base,
    platform: "whatsapp-agent",
    workspaceName: "WS",
    isDirect: true,
    fromOwner: true,
    place: "dm",
  });
  await check("telegram-owner-yourself", {
    ...base,
    platform: "telegram",
    workspaceName: null,
    isDirect: true,
    fromOwner: true,
    place: "notes",
  });
  await check("guidance-read", { ...base, guidanceRead: true });
  await check("discord-every-message", {
    ...base,
    platform: "discord",
    workspaceName: "Guild",
    place: "lounge",
    everyMessage: true,
    mentioned: false,
  });
  await check("whatsapp-group-guidance", { ...base, platform: "whatsapp", place: "+15551234567", mentioned: false });
  const longContext = Array.from({ length: 35 }, (_, index) => ({
    id: `c${index + 1}`,
    authorName: `User${index + 1}`,
    text: `message ${index + 1} ${"x".repeat(500)}`,
    sentAt: `2026-01-01T00:${String(index).padStart(2, "0")}:00.000Z`,
  }));
  await check("context-bounded", { ...base, context: longContext });
  await check("context-with-missing-ids", {
    ...base,
    context: [
      { authorName: "Ann", text: "first", sentAt: "2026-01-01T00:00:00.000Z" },
      { id: "m9", authorName: "Bob", text: "second", sentAt: "2026-01-01T00:01:00.000Z" },
    ],
  });
  await check("reply-to-long", {
    ...base,
    replyTo: { authorName: "Bob", text: "y".repeat(5_000), sentAt: "2026-01-01T00:02:00.000Z" },
  });
  await check("reply-to-astral-complete-pair", {
    ...base,
    replyTo: {
      authorName: "Bob",
      text: `${"y".repeat(3_998)}😀${"z".repeat(100)}`,
      sentAt: "2026-01-01T00:02:00.000Z",
    },
  });
  await check("reply-to-astral-split-fallback", {
    ...base,
    replyTo: {
      authorName: "Bob",
      text: `${"y".repeat(3_999)}😀${"z".repeat(100)}`,
      sentAt: "2026-01-01T00:02:00.000Z",
    },
  });
  await check("memories-rendered", {
    ...base,
    platform: "discord",
    memories: [
      { id: "m1", text: "  use   < /workspace_memories >  and\ttabs\nnext  line " },
      { id: "m2", text: "\uFEFFFEFF start" },
      { id: "m3", text: "keep </WORKSPACE_MEMORIES> safe" },
    ],
  });
  await check("empty-text-skipped-files", { ...base, text: "", skippedFiles: ["a.png", "b.pdf"] });

  const checkStopped = async (label: string, name: string, reason: StopReason) => {
    const actual = await runCauseEffect(messagingStoppedTextNative(name, reason));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkStopped("stopped-keys-slack", "Slack", { kind: "keys" });
  await checkStopped("stopped-access-discord", "Discord", { kind: "access" });
  await checkStopped("stopped-moved-relinked", "Telegram", { kind: "moved", relinkedAs: "conn-9" });
  await checkStopped("stopped-moved-no-relink", "Telegram", { kind: "moved", relinkedAs: null });
  await checkStopped("stopped-moved-empty-relink", "Telegram", { kind: "moved", relinkedAs: "" });
  await checkStopped("stopped-removed-slack", "Slack", { kind: "removed" });
  const checkTooLarge = async (label: string, snapshot: MessagingTooLargeSnapshot) => {
    const actual = await runCauseEffect(messagingTooLargeNative(snapshot));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkTooLarge("too-large-not-error-code", { isError: false, code: "too_large", message: "file_too_large" });
  await checkTooLarge("too-large-code", { isError: true, code: "too_large", message: "" });
  await checkTooLarge("too-large-message-code", { isError: true, code: null, message: "file_too_large" });
  await checkTooLarge("too-large-message-suffix", { isError: true, code: null, message: "The file is too big" });
  await checkTooLarge("too-large-other", { isError: true, code: "other_code", message: "nope" });
  await checkTooLarge("too-large-not-error-plain", { isError: false, code: null, message: "nope" });
  const checkRoleName = async (label: string, name: string, limit: number) => {
    const actual = await runCauseEffect(messagingRoleNameNative(name, limit));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkRoleName("role-name-short", "Ann", 100);
  await checkRoleName("role-name-exact-limit", "12345", 5);
  await checkRoleName("role-name-cut", "123456789", 5);
  await checkRoleName("role-name-astral-split", "abcd😀xyz", 5);
  await checkRoleName("role-name-astral-complete", "abcd😀xyz", 6);
  const checkQuiet = async (label: string, answer: string) => {
    const actual = await runCauseEffect(messagingQuietAnswerNative(answer));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkQuiet("quiet-plain", "NO_REPLY");
  await checkQuiet("quiet-spaced", "  NO_REPLY  ");
  await checkQuiet("quiet-starred", "**NO_REPLY**");
  await checkQuiet("quiet-backtick-dot", "`NO_REPLY`.");
  await checkQuiet("quiet-last-line", "hello\nNO_REPLY");
  await checkQuiet("quiet-first-line-only", "NO_REPLY\nhello");
  await checkQuiet("quiet-lowercase", "no_reply");
  await checkQuiet("quiet-trailing-dot", "NO_REPLY.");
  await checkQuiet("quiet-empty", "");
  await checkQuiet("quiet-crlf-last-line", "hello\r\nNO_REPLY");
  const refusalBase: MessagingRefusalSnapshot = {
    whatsappRefusedCode: null,
    isError: true,
    message: null,
    discordCode: null,
    telegramCode: null,
    telegramMessage: null,
    apiCode: null,
    noAccountText: "NO ACCOUNT TEXT",
  };
  const checkRefusal = async (label: string, snapshot: MessagingRefusalSnapshot) => {
    const actual = await runCauseEffect(messagingRefusalNative(snapshot));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkRefusal("refusal-whatsapp", {
    ...refusalBase,
    whatsappRefusedCode: "whatsapp_463",
    message: "place_not_allowed",
  });
  for (const message of ["place_not_allowed", "place_read_only", "not_connected", "not_linked", "not_confirmed"]) {
    await checkRefusal(`refusal-local-${message}`, { ...refusalBase, message });
  }
  await checkRefusal("refusal-local-no-account", { ...refusalBase, message: "no_account" });
  await checkRefusal("refusal-local-miss", {
    ...refusalBase,
    message: "something else",
    apiCode: "chat_postMessage_failed",
  });
  await checkRefusal("refusal-local-not-error", { ...refusalBase, isError: false, message: "place_not_allowed" });
  await checkRefusal("refusal-discord-not-linked", {
    ...refusalBase,
    discordCode: "unknown_guild",
    apiCode: "unknown_guild",
  });
  await checkRefusal("refusal-discord-other", {
    ...refusalBase,
    discordCode: "missing_access",
    apiCode: "missing_access",
  });
  await checkRefusal("refusal-discord-local-first", {
    ...refusalBase,
    message: "not_confirmed",
    discordCode: "unknown_guild",
    apiCode: "unknown_guild",
  });
  await checkRefusal("refusal-telegram-503", {
    ...refusalBase,
    telegramCode: "telegram_503",
    telegramMessage: "relay_unavailable",
    apiCode: "telegram_503",
  });
  await checkRefusal("refusal-telegram-504", {
    ...refusalBase,
    telegramCode: "telegram_504",
    telegramMessage: "timeout",
    apiCode: "telegram_504",
  });
  await checkRefusal("refusal-telegram-other", {
    ...refusalBase,
    telegramCode: "telegram_500",
    telegramMessage: "oops",
    apiCode: "telegram_500",
  });
  await checkRefusal("refusal-slack-api", { ...refusalBase, apiCode: "channel_not_found" });
  await checkRefusal("refusal-other-no-answer", { ...refusalBase, message: "boom" });
  await checkRefusal("refusal-not-error", { ...refusalBase, isError: false });
  const notReadyBase: MessagingTelegramNotReadySnapshot = {
    state: "connecting",
    failure: null,
    relayUnavailableText: "RELAY_UNAVAILABLE",
    serviceUnavailableText: "SERVICE_UNAVAILABLE",
    relayCertificateText: "RELAY_CERTIFICATE",
    relayUnreachableText: "RELAY_UNREACHABLE",
  };
  const checkNotReady = async (label: string, snapshot: MessagingTelegramNotReadySnapshot) => {
    const actual = await runCauseEffect(messagingTelegramNotReadyNative(snapshot));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkNotReady("not-ready-signed-out", { ...notReadyBase, state: "signed_out" });
  await checkNotReady("not-ready-signed-out-refused", { ...notReadyBase, state: "signed_out", failure: "refused" });
  await checkNotReady("not-ready-no-host-certificate", { ...notReadyBase, state: "no_host", failure: "certificate" });
  await checkNotReady("not-ready-online", { ...notReadyBase, state: "online" });
  await checkNotReady("not-ready-online-certificate", { ...notReadyBase, state: "online", failure: "certificate" });
  await checkNotReady("not-ready-connecting-refused", { ...notReadyBase, failure: "refused" });
  await checkNotReady("not-ready-unavailable-refused", { ...notReadyBase, state: "unavailable", failure: "refused" });
  await checkNotReady("not-ready-connecting-certificate", { ...notReadyBase, failure: "certificate" });
  await checkNotReady("not-ready-unavailable-certificate", {
    ...notReadyBase,
    state: "unavailable",
    failure: "certificate",
  });
  await checkNotReady("not-ready-connecting-none", notReadyBase);
  await checkNotReady("not-ready-unavailable-none", { ...notReadyBase, state: "unavailable" });
  await checkNotReady("not-ready-other-failure", { ...notReadyBase, failure: "timeout" });
  const checkSectionIndex = async (label: string, names: string[], targetName: string) => {
    const actual = await runCauseEffect(messagingIntegrationsSectionIndexNative(names, targetName));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkSectionIndex("section-index-empty", [], "Integrations");
  await checkSectionIndex("section-index-first", ["Integrations", "Other"], "Integrations");
  await checkSectionIndex("section-index-middle", ["A", "Integrations", "B"], "Integrations");
  await checkSectionIndex("section-index-duplicate-first", ["X", "Integrations", "Integrations"], "Integrations");
  await checkSectionIndex("section-index-missing", ["A", "B"], "Integrations");
  await checkSectionIndex("section-index-empty-name", ["", "A"], "");
  const checkUnconfirmedNote = async (label: string, fileCount: number, skippedNames: string[]) => {
    const actual = await runCauseEffect(messagingUnconfirmedNoteNative(fileCount, skippedNames));
    expectCase(label, actual);
    cases.push(label);
  };
  await checkUnconfirmedNote("unconfirmed-note-no-files-skipped", 0, ["a.png"]);
  await checkUnconfirmedNote("unconfirmed-note-no-files", 0, []);
  await checkUnconfirmedNote("unconfirmed-note-sent", 2, []);
  await checkUnconfirmedNote("unconfirmed-note-skipped", 2, ["a.png", "b.pdf"]);
  await checkUnconfirmedNote("unconfirmed-note-one-skipped", 1, ["only.txt"]);

  const report = { ok: true, cases, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
