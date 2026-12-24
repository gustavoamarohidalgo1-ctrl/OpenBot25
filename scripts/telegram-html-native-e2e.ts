import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { telegramHtmlNative } from "../src/backend/messaging/telegram/telegram-native";

const EXPECTED: Readonly<Record<string, unknown>> = {
  plain: "hello <b>world</b> and <i>you</i>",
  "nested-styles": "<b>bold <i>it</i> end</b> plain",
  "heading-bullet": "<b>Title</b>\n• item one\n• item <b>two</b>",
  quote: "<blockquote>quoted <b>text</b></blockquote>\nplain after",
  fence: "<pre><code class=\"language-ts\">const x = 1 &lt; 2;</code></pre>\nafter",
  link: "see <a href=\"https://example.com\">docs</a> now",
  mention: "hi <a href=\"tg://user?id=1234567\">user-1234567</a> there",
  "mention-inert": "hi @⁠someone there"
};

const inputs: readonly (readonly [string, string, boolean])[] = [
  ["plain", "hello **world** and *you*", false],
  ["nested-styles", "**bold *it* end** plain", false],
  ["heading-bullet", "# Title\n- item one\n- item **two**", false],
  ["quote", "> quoted **text**\nplain after", false],
  ["fence", "```ts\nconst x = 1 < 2;\n```\nafter", false],
  ["link", "see [docs](https://example.com) now", false],
  ["mention", "hi @1234567 there", true],
  ["mention-inert", "hi @someone there", false],
];
const rendered = new Map<string, string>();
for (const [name, markdown, withMentions] of inputs) {
  const mentionName = withMentions ? (userId: string) => `user-${userId}` : undefined;
  rendered.set(name, await runCauseEffect(telegramHtmlNative(markdown, mentionName)));
}
const cases = inputs.map(([name]) => ({ name, run: () => rendered.get(name) }));

const outDir = join(import.meta.dir, "..", ".openbot-build", "telegram-html-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} telegram-html-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
