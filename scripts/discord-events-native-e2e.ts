import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DiscordInboundAttachment } from "@openbot/contracts/signal-protocol/discord-api";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

const discordEventsOps = nativeAdapter("messaging/discord/discord-events").required;
function discordContextTextNative(input: NativeRecord<"DiscordContextTextInput">): string | undefined {
  if (typeof input.text !== "string" || typeof input.forwarded !== "boolean") return undefined;
  if (!Array.isArray(input.attachments) || !input.attachments.every((a) => typeof a.filename === "string")) {
    return undefined;
  }
  if (!Array.isArray(input.embeds) || !input.embeds.every((e) => typeof e === "string")) return undefined;
  return callNative.select("text", { op: "contextText", ...input }, "text");
}

const callNative = nativeAdapter("messaging/discord/discord-events");

const outDir = join(import.meta.dir, "..", ".openbot-build", "discord-events-native-e2e");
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

const PREFIX = "openbot:";

record("route:removed", discordEventsOps.discordRouteDecisionNative("removed", false) === "invalidToken", true);
record(
  "route:removed-duplicate",
  discordEventsOps.discordRouteDecisionNative("removed", true) === "invalidToken",
  true,
);
record("route:duplicate", discordEventsOps.discordRouteDecisionNative("message", true) === "skip", true);
record(
  "route:interaction",
  discordEventsOps.discordRouteDecisionNative("interaction", false) === "parseInteraction",
  true,
);
record("route:message", discordEventsOps.discordRouteDecisionNative("message", false) === "parseMessage", true);
record("route:wired", discordEventsOps.discordRouteDecisionNative("interaction", false) === "parseInteraction", true);

record(
  "plain:user-mention",
  discordEventsOps.discordPlainTextNative("hi <@123> and <@!456>") === "hi @123 and @456",
  true,
);
record(
  "plain:role-mention",
  discordEventsOps.discordPlainTextNative("ask <@&789> please") === "ask @role:789 please",
  true,
);
record("plain:channel-mention", discordEventsOps.discordPlainTextNative("see <#42> now") === "see #42 now", true);
record(
  "plain:emoji",
  discordEventsOps.discordPlainTextNative("wave <:wave:99> and <a:party:100>") === "wave :wave: and :party:",
  true,
);
record("plain:trimmed", discordEventsOps.discordPlainTextNative("  hello  ") === "hello", true);
record("plain:wired", discordEventsOps.discordPlainTextNative("hi <@123>") === "hi @123", true);

record(
  "mentions:unique-order",
  JSON.stringify(discordEventsOps.discordMentionIdsNative("<@1> <@2> <@!1> <@3>")) === '["1","2","3"]',
  true,
);
record("mentions:none", JSON.stringify(discordEventsOps.discordMentionIdsNative("no mentions")) === "[]", true);
record("mentions:wired", JSON.stringify(discordEventsOps.discordMentionIdsNative("<@9> <@9>")) === '["9"]', true);

record("snowflake:less", discordEventsOps.discordCompareSnowflakesNative("100", "200") === -1, true);
record("snowflake:equal", discordEventsOps.discordCompareSnowflakesNative("200", "200") === 0, true);
record("snowflake:greater", discordEventsOps.discordCompareSnowflakesNative("300", "200") === 1, true);
record(
  "snowflake:huge",
  discordEventsOps.discordCompareSnowflakesNative("99999999999999999999", "100000000000000000000") === -1,
  true,
);
let invalidRefused = false;
try {
  discordEventsOps.discordCompareSnowflakesNative("abc", "1");
} catch {
  invalidRefused = true;
}
record("snowflake:invalid-refused", invalidRefused, false);

record(
  "sorted:ascending",
  JSON.stringify(discordEventsOps.discordSortedIdsNative(["300", "100", "200"])) === '["100","200","300"]',
  true,
);
record("sorted:wired", JSON.stringify(discordEventsOps.discordSortedIdsNative(["9", "10"])) === '["9","10"]', true);

function attachment(filename: string, contentType: string | null): DiscordInboundAttachment {
  return { id: `att-${filename}`, filename, contentType, size: 42, url: `https://cdn.test/${filename}` };
}

record(
  "context:plain",
  discordContextTextNative({ text: "hello", attachments: [], embeds: [], forwarded: false }) === "hello",
  true,
);
record(
  "context:files",
  discordContextTextNative({
    text: "see",
    attachments: [attachment("a.txt", "text/plain"), attachment("b.png", null)],
    embeds: [],
    forwarded: false,
  }) === "see\n(Attached files: a.txt, b.png)",
  true,
);
record(
  "context:embeds",
  discordContextTextNative({ text: "", attachments: [], embeds: ["<@1> hi"], forwarded: false }) === "(Embed)\n@1 hi",
  true,
);
record(
  "context:forwarded-empty",
  discordContextTextNative({ text: "", attachments: [], embeds: [], forwarded: true }) ===
    "(Forwarded message: Discord did not give its text or files)",
  true,
);
record(
  "context:forwarded-with-text",
  discordContextTextNative({ text: "old", attachments: [], embeds: [], forwarded: true }) ===
    "(Forwarded message)\nold",
  true,
);
record(
  "context:wired",
  discordContextTextNative({ text: "old", attachments: [], embeds: [], forwarded: true }) ===
    "(Forwarded message)\nold",
  true,
);

record(
  "custom-id:build",
  discordEventsOps.discordCustomIdNative(PREFIX, "accept", "tok-1") === "openbot:accept:tok-1",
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
  throw new Error(`${report.failed} discord events case(s) differ. See ${join(outDir, "report.json")}`);
}
