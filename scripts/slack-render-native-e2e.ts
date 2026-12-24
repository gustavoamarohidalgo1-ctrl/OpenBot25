import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";
import { nativeAdapter } from "../src/backend/native-request";

const callNative3 = nativeAdapter("messaging/slack/slack-render");
const { slackEscapeNative, slackBlockNative, slackInlineNative, slackPingedUsersNative, slackMrkdwnNative } =
  callNative3.api;

const SLACK_CHUNK_CHARACTERS = 3_900;

function slackChunks(text: string, limit = SLACK_CHUNK_CHARACTERS): string[] {
  return chunkMarkdown(text, limit);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-render-native-e2e");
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

const FENCE = "```";

record("escape:all", slackEscapeNative("a & b < c > d") === "a &amp; b &lt; c &gt; d", true);
record("escape:wired-via-mrkdwn", slackMrkdwnNative("a & b", false, FENCE) === "a &amp; b", true);
record("escape:nonascii-fallback", slackEscapeNative("café") === undefined, false);

record("block:quote", slackBlockNative("&gt; hello") === "> hello", true);
record("block:heading", slackBlockNative("## Title") === "**Title**", true);
record("block:bullet", slackBlockNative("- item") === "• item", true);
record("block:bullet-indent", slackBlockNative("  * item") === "  • item", true);
record("block:plain", slackBlockNative("plain") === "plain", true);

record("inline:bold-double", slackInlineNative("**bold** text", false) === "*bold* text", true);
record("inline:bold-underscore", slackInlineNative("__bold__ text", false) === "*bold* text", true);
record("inline:italic-star", slackInlineNative("*soft* text", false) === "_soft_ text", true);
record("inline:italic-underscore", slackInlineNative("_soft_ text", false) === "_soft_ text", true);
record("inline:strike", slackInlineNative("~~gone~~ text", false) === "~gone~ text", true);
record(
  "inline:link",
  slackInlineNative("[docs](https://example.test/guide)", false) === "<https://example.test/guide|docs>",
  true,
);
record("inline:code-span-untouched", slackInlineNative("run `**raw**` now", false) === "run `**raw**` now", true);
record("inline:mention-unescape", slackInlineNative("&lt;@UALICE&gt;", true) === "<@UALICE>", true);
record(
  "inline:mention-off-wired",
  slackMrkdwnNative("&lt;@UALICE&gt;", false, FENCE) === "&amp;lt;@UALICE&amp;gt;",
  true,
);
record("inline:nonascii-fallback", slackInlineNative("café", false) === undefined, false);

record(
  "mrkdwn:fence-toggle",
  slackMrkdwnNative("before\n```\n**raw**\n```\nafter", false, FENCE) === "before\n```\n**raw**\n```\nafter",
  true,
);
record("mrkdwn:unclosed-fence", slackMrkdwnNative("```\ncode", false, FENCE) === "```\ncode", true);
record("mrkdwn:wired-heading", slackMrkdwnNative("# Title", false, FENCE) === "*Title*", true);
record("mrkdwn:nonascii-fallback", slackMrkdwnNative("café au lait", false, FENCE) === undefined, false);
record("mrkdwn:nonascii-wired", slackMrkdwnNative("café", false, FENCE) === undefined, false);

record(
  "pinged:unique-order",
  JSON.stringify(slackPingedUsersNative("<@UALICE> hi <@UBOB> <@UALICE>", FENCE)) === '["UALICE","UBOB"]',
  true,
);
record("pinged:none", JSON.stringify(slackPingedUsersNative("no mentions", FENCE)) === "[]", true);
record("pinged:wired", JSON.stringify(slackPingedUsersNative("<@UALICE> hi", FENCE)) === '["UALICE"]', true);
record("pinged:in-fence-ignored", JSON.stringify(slackPingedUsersNative("```\n<@UALICE>\n```", FENCE)) === "[]", true);

record("chunks:still-works", slackChunks("hello world this is a long line", 10).join("|").length > 0, true);

process.env.OPENBOT_SLACK_RENDER_DISABLED = "1";
record("disabled-env:escape-fallback", slackEscapeNative("a & b") === undefined, false);
record("disabled-env:wired-fallback", slackMrkdwnNative("**bold**", false, FENCE) === undefined, false);
delete process.env.OPENBOT_SLACK_RENDER_DISABLED;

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
  throw new Error(`${report.failed} slack render case(s) differ. See ${join(outDir, "report.json")}`);
}
