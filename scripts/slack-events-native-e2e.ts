import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { decodeTextField, replyAs } from "../src/backend/messaging/translation-replies";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import { nativeTranslation } from "../src/backend/native-translation";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;
function slackAuthorNameNative(input: NativeRecord<"SlackAuthorNameInput">): string | undefined {
  if (typeof input.userId !== "string") return undefined;
  for (const field of ["displayName", "realName", "userRealName", "userName"] as const) {
    const value = input[field];
    if (value !== null && typeof value !== "string") return undefined;
  }
  return callNative1.select("text", { op: "authorName", ...input }, "name");
}
function slackAuthorLabelNative(input: NativeRecord<"SlackAuthorLabelInput">): string | null | undefined {
  if (typeof input.botUserId !== "string" || typeof input.hasBotId !== "boolean") return undefined;
  for (const field of ["user", "username", "profileName"] as const) {
    const value = input[field];
    if (value !== null && typeof value !== "string") return undefined;
  }
  return callNative1.select("nullableText", { op: "authorLabel", ...input }, "label");
}
const slackEventsOps = operations;
const { callNativeOnly } = nativeTranslation("slack", "Slack translation", "runs the translation", "Slack");
const programPlainText = messagingTranslationsNative(callNativeOnly)("slack.plainText", decodeTextField);
const programAttachedFilesTexts = (filesList: readonly unknown[]) =>
  callNativeOnly("attachedFilesTexts", { filesList }, (value) => replyAs<{ texts: string[] }>(value).texts);

const plainText = (text: string, botUserId: string) => slackEventsOps.slackPlainTextNative(text, botUserId);
const slackMentionIds = (text: string, botUserId: string) => slackEventsOps.slackMentionIdsNative(text, botUserId);
const slackAttachedFilesText = (files: unknown) => slackEventsOps.slackAttachedFilesTextNative(files);
const slackIsTemporaryLookup = (failure: { kind: string; code: string | null }) =>
  slackEventsOps.slackTemporaryLookupNative(failure.kind, failure.code);
const slackAuthorNameFromProfile = (response: DynamicRecord, userId: string) => {
  const user = isDynamicRecord(response.user) ? response.user : {};
  const profile = isDynamicRecord(user.profile) ? user.profile : {};
  return slackAuthorNameNative({
    userId,
    displayName: isString(profile.display_name) ? profile.display_name : null,
    realName: isString(profile.real_name) ? profile.real_name : null,
    userRealName: isString(user.real_name) ? user.real_name : null,
    userName: isString(user.name) ? user.name : null,
  });
};
const slackPlaceNameFromInfo = (response: DynamicRecord, channelId: string) => {
  const channelName =
    isDynamicRecord(response.channel) && isString(response.channel.name) ? response.channel.name : null;
  return slackEventsOps.slackPlaceNameNative(channelId, channelName);
};
const slackAuthorLabel = (message: DynamicRecord, botUserId: string) => {
  const profile = isDynamicRecord(message.bot_profile) ? message.bot_profile.name : undefined;
  return slackAuthorLabelNative({
    user: isString(message.user) ? message.user : null,
    botUserId,
    hasBotId: message.bot_id !== undefined,
    username: isString(message.username) ? message.username : null,
    profileName: isString(profile) ? profile : null,
  });
};

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-events-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

const BOT = "UBOT123";

record("plain:bot-removed", slackEventsOps.slackPlainTextNative(`<@${BOT}> hello`, BOT) === "hello", true);
record("plain:user-label", slackEventsOps.slackPlainTextNative("<@UALICE|alice> hi", BOT) === "@UALICE hi", true);
record(
  "plain:group-label",
  slackEventsOps.slackPlainTextNative("<!subteam^S123|devs> deploy", BOT) === "devs deploy",
  true,
);
record(
  "plain:group-no-label",
  slackEventsOps.slackPlainTextNative("<!subteam^S123> deploy", BOT) === "@group:S123 deploy",
  true,
);
record("plain:channel", slackEventsOps.slackPlainTextNative("<#C123|general> look", BOT) === "#general look", true);
record("plain:broadcast", slackEventsOps.slackPlainTextNative("<!here> all", BOT) === "@here all", true);
record(
  "plain:mailto-same",
  slackEventsOps.slackPlainTextNative("<mailto:a@b.test|a@b.test>", BOT) === "a@b.test",
  true,
);
record(
  "plain:mailto-label",
  slackEventsOps.slackPlainTextNative("<mailto:a@b.test|Write us>", BOT) === "Write us (a@b.test)",
  true,
);
record(
  "plain:link-label",
  slackEventsOps.slackPlainTextNative("<https://example.test|Example>", BOT) === "Example (https://example.test)",
  true,
);
record(
  "plain:link-bare",
  slackEventsOps.slackPlainTextNative("<https://example.test>", BOT) === "https://example.test",
  true,
);
record(
  "plain:entities-in-order",
  slackEventsOps.slackPlainTextNative("&amp;lt; a &lt; b &gt;", BOT) === "&lt; a < b >",
  true,
);
record("plain:trimmed", slackEventsOps.slackPlainTextNative("  hello  ", BOT) === "hello", true);
record("plain:wired", plainText(`<@${BOT}> hi <@UALICE>`, BOT) === "hi @UALICE", true);
record("plain:nonascii-fallback", slackEventsOps.slackPlainTextNative("café", BOT) === undefined, false);
record(
  "plain:nonascii-program",
  (await runCauseEffect(programPlainText("café <@UALICE>", BOT))) === "café @UALICE",
  true,
);

record(
  "mentions:bot-excluded",
  JSON.stringify(slackEventsOps.slackMentionIdsNative(`<@${BOT}> <@UALICE> <@UALICE>`, BOT)) === '["UALICE"]',
  true,
);
record(
  "mentions:label-form",
  JSON.stringify(slackEventsOps.slackMentionIdsNative("<@UALICE|alice>", BOT)) === '["UALICE"]',
  true,
);
record("mentions:wired", JSON.stringify(slackMentionIds("<@UBOB>", BOT)) === '["UBOB"]', true);

record(
  "files:names-and-titles",
  slackEventsOps.slackAttachedFilesTextNative([
    { name: "a.txt" },
    { title: "Report" },
    { id: "file-3" },
    "junk",
    {},
  ]) === "(Attached files: a.txt, Report, file-3)",
  true,
);
record(
  "files:newline-collapse",
  slackEventsOps.slackAttachedFilesTextNative([{ name: "line\nbreak" }]) === "(Attached files: line break)",
  true,
);
record(
  "files:non-array",
  slackEventsOps.slackAttachedFilesTextNative("nope") === undefined &&
    JSON.stringify(await runCauseEffect(programAttachedFilesTexts(["nope", [{ name: "café.txt" }]]))) ===
      '["","(Attached files: café.txt)"]',
  true,
);
record("files:wired", slackAttachedFilesText([{ name: "a.txt" }]) === "(Attached files: a.txt)", true);
record(
  "files:nonascii-fallback",
  slackEventsOps.slackAttachedFilesTextNative([{ name: "café.txt" }]) === undefined,
  false,
);

record("temp:connection", slackEventsOps.slackTemporaryLookupNative("connection", null) === false, true);
record("temp:http-prefix", slackEventsOps.slackTemporaryLookupNative("api", "http_503") === true, true);
record("temp:ratelimited", slackEventsOps.slackTemporaryLookupNative("api", "ratelimited") === true, true);
record("temp:not-found", slackEventsOps.slackTemporaryLookupNative("api", "user_not_found") === false, true);
record("temp:null-code", slackEventsOps.slackTemporaryLookupNative("api", null) === true, true);
record("temp:other-kind", slackEventsOps.slackTemporaryLookupNative("other", "whatever") === true, true);
record(
  "temp:wired",
  slackIsTemporaryLookup({ kind: "api", code: "ratelimited" }) === true &&
    slackIsTemporaryLookup({ kind: "connection", code: null }) === false,
  true,
);

record(
  "author:display-name",
  slackAuthorNameNative({
    userId: "U1",
    displayName: "  Ada  ",
    realName: "Ada L",
    userRealName: null,
    userName: null,
  }) === "Ada",
  true,
);
record(
  "author:fallback-chain",
  slackAuthorNameNative({
    userId: "U1",
    displayName: "   ",
    realName: null,
    userRealName: "Grace",
    userName: "grace",
  }) === "Grace",
  true,
);
record(
  "author:user-id-fallback",
  slackAuthorNameNative({
    userId: "U9",
    displayName: null,
    realName: null,
    userRealName: null,
    userName: null,
  }) === "U9",
  true,
);
record(
  "author:wired",
  slackAuthorNameFromProfile({ user: { profile: { display_name: "Ada" } } }, "U1") === "Ada",
  true,
);

record("place:with-name", slackEventsOps.slackPlaceNameNative("C1", "general") === "#general", true);
record("place:without-name", slackEventsOps.slackPlaceNameNative("C1", null) === "C1", true);
record("place:wired", slackPlaceNameFromInfo({ channel: { name: "random" } }, "C1") === "#random", true);

record(
  "label:own-bot",
  slackAuthorLabelNative({
    user: BOT,
    botUserId: BOT,
    hasBotId: false,
    username: null,
    profileName: null,
  }) === "OpenBot",
  true,
);
record(
  "label:bot-profile",
  slackAuthorLabelNative({
    user: null,
    botUserId: BOT,
    hasBotId: true,
    username: "Deploy Bot",
    profileName: "ignored",
  }) === "Deploy Bot (bot)",
  true,
);
record(
  "label:bot-default",
  slackAuthorLabelNative({
    user: null,
    botUserId: BOT,
    hasBotId: true,
    username: null,
    profileName: null,
  }) === "a bot (bot)",
  true,
);
record(
  "label:human-null",
  slackAuthorLabelNative({
    user: "UALICE",
    botUserId: BOT,
    hasBotId: false,
    username: null,
    profileName: null,
  }) === null,
  true,
);
record(
  "label:wired",
  slackAuthorLabel({ user: BOT }, BOT) === "OpenBot" && slackAuthorLabel({ user: "UALICE" }, BOT) === null,
  true,
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} slack events case(s) differ. See ${join(outDir, "report.json")}`);
}
