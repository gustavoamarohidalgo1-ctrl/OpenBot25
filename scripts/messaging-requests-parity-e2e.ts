import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { Effect } from "effect";
import catalog from "../native/openbot-native/messages.json";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { nativeStringFilter } from "../src/backend/native-request";

const out = resolve(import.meta.dirname, "../.openbot-build/messaging-requests-parity-e2e");
const assemble = nativeStringFilter("openbot_native_messaging_catalog_v1");
const digest = createHash("sha256").update(JSON.stringify(catalog)).digest("hex");
const constants = { prefix: "example", textLimit: 2000, limit: 100, linkPattern: "link" };

type Translation = Parameters<ReturnType<typeof messagingTranslationsNative>>[0];
const translations: [Translation, string, string?, string?][] = [
  ["slack.inboundMessage", "payload workspaceId botUserId"],
  ["slack.inboundAction", "payload workspaceId"],
  ["slack.mentionIds", "text botUserId"],
  ["slack.plainText", "text botUserId"],
  ["slack.slackRoute", "text kind appId workspaceId botUserId"],
  ["slack.authorNameFromProfile", "payload userId"],
  ["slack.placeNameFromInfo", "payload channelId"],
  ["slack.authorLabel", "message botUserId"],
  ["slack.pingedUsers", "markdown"],
  ["slack.chunks", "text limit"],
  ["discord.inboundMessage", "message"],
  ["discord.inboundAction", "interaction prefix"],
  ["discord.mentionIds", "text"],
  ["discord.discordRoute", "kind duplicate"],
  ["discord.postAnswerStart", "hasReplace", "postAnswerStep", "start"],
  ["discord.postAnswerEdit", "success", "postAnswerStep", "editResult"],
  ["discord.refusedStep", "isApiError code possiblyPostedCodes httpPrefix"],
  ["discord.leftOutNote", "count"],
  ["discord.plainText", "text"],
  ["discord.inboundFile", "attachment"],
  ["discord.chunks", "text limit"],
  ["telegram.link", "update linkPattern"],
  ["telegram.removal", "update botId chatId"],
  ["telegram.migration", "update chatId"],
  ["telegram.placement", "target"],
  ["telegram.threadKey", "target"],
  ["telegram.plainText", "markdown"],
  ["telegram.hasMention", "markdown"],
  ["telegram.escapeHtml", "text"],
  ["telegram.history", "recent threadKey afterId beforeId nowIso"],
  ["telegram.recent", "recent threadKey limit filter"],
  ["telegram.reactPlan", "chatId messageId reaction on"],
  ["telegram.addEmojiPlan", "chatId messageId emoji"],
  ["telegram.telegramRoute", "event"],
  ["telegram.mentionIds", "text"],
  ["telegram.uploadGate", "size limit"],
  ["telegram.downloadGate", "hasFileToken fileSize maxBytes"],
  ["telegram.answerMode", "byteLength limit", "answerStep", "mode"],
  ["telegram.answerError", "isUnparsable", "answerStep", "error"],
  ["telegram.notModified", "isCallError errorCode message", "errorClassifier", "notModified"],
  ["telegram.unparsable", "isCallError errorCode message", "errorClassifier", "unparsable"],
];

const prior = process.env.OPENBOT_MESSAGING_CATALOG_DISABLED;
let cases = 0;
try {
  for (const [name, keys, alias, phase] of translations) {
    const names = keys.split(" ");
    const operation = alias ?? name.split(".")[1];
    const raw = assemble(JSON.stringify([digest, "requestLayout", { method: name }]));
    assert.ok(raw, `Rust did not prepare ${name}`);
    const layout: { method: string; phase: string; fields: Record<string, string> } = JSON.parse(raw);
    assert.equal(layout.method, operation);
    assert.equal(layout.phase, phase ?? "");
    assert.deepEqual(Object.keys(layout.fields), names);
    const args = names
      .filter((key) => key !== "prefix" && key !== "linkPattern")
      .map((key) => (key === "recent" || key === "possiblyPostedCodes" ? [key] : key));
    const expected = Object.fromEntries(
      names.map((key) => {
        if (key === "prefix" || key === "linkPattern") return [key, constants[key]];
        return [key, key === "recent" || key === "possiblyPostedCodes" ? [key] : key];
      }),
    );
    const bind = messagingTranslationsNative((method, params, decode) => {
      assert.equal(method, operation);
      assert.deepEqual(params, phase ? { phase, ...expected } : expected);
      const value = decode(null);
      if (value === undefined) return Effect.die(new Error("missing decode"));
      return Effect.succeed(value);
    }, constants);
    const send = bind(name, () => args);
    for (const setting of ["0", "1"]) {
      process.env.OPENBOT_MESSAGING_CATALOG_DISABLED = setting;
      assert.deepEqual(Effect.runSync(send(...args)), args);
      cases++;
    }
  }
} finally {
  if (prior === undefined) delete process.env.OPENBOT_MESSAGING_CATALOG_DISABLED;
  else process.env.OPENBOT_MESSAGING_CATALOG_DISABLED = prior;
}
assert.equal(assemble(JSON.stringify(["stale", "requestLayout", { method: "writePost" }])), null);
for (const method of ["unknown", "__proto__", "constructor", "toString"]) {
  assert.equal(assemble(JSON.stringify([digest, "requestLayout", { method }])), null);
}
mkdirSync(out, { recursive: true });
writeFileSync(resolve(out, "report.json"), JSON.stringify({ digest, cases }, null, 2));
process.stdout.write(`Compared ${cases} messaging requests in Rust and TypeScript.\n`);
