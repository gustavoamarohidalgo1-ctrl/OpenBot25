import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { hasTelegramMentionNative, telegramHtmlNative } from "../src/backend/messaging/telegram/telegram-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "telegram-render-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const htmlCases: readonly (readonly [name: string, markdown: string, expected: string])[] = [
  ["escape:all", "a & b < c > d", "a &amp; b &lt; c &gt; d"],
  ["escape:order", "&lt;", "&amp;lt;"],
  ["escape:nonascii", "café <", "café &lt;"],
  ["inert:letter", "@alice", "@\u2060alice"],
  ["inert:digit", "@12345", "@\u206012345"],
  ["inert:underscore", "@_bot", "@\u2060_bot"],
  ["inert:plain-at", "mail @ home", "mail @ home"],
  ["inert:at-end", "hi @", "hi @"],
  ["inert:nonascii", "café @alice", "café @\u2060alice"],
  ["inert:inside-fence", "```\n@alice\n```", "<pre>@alice</pre>"],
  ["inert:inside-code-span", "run `@alice` now", "run <code>@alice</code> now"],
  ["inert:inside-link", "[docs](https://example.test/@alice)", "<a href=\"https://example.test/@alice\">docs</a>"],
  ["lang:plain", "```python\nx\n```", "<pre><code class=\"language-python\">x</code></pre>"],
  ["lang:with-plus", "```c++\nx\n```", "<pre><code class=\"language-c++\">x</code></pre>"],
  ["lang:with-hash", "```c#\nx\n```", "<pre><code class=\"language-c#\">x</code></pre>"],
  ["lang:invalid-space", "```my lang\nx\n```", "<pre>x</pre>"],
  ["lang:empty", "```\nx\n```", "<pre>x</pre>"],
  ["lang:trailing-space", "```ts  \nx\n```", "<pre><code class=\"language-ts\">x</code></pre>"],
];
for (const [name, markdown, expected] of htmlCases) {
  const html = await runCauseEffect(telegramHtmlNative(markdown));
  check(name, () => html, expected);
}

const mentionCases: readonly (readonly [name: string, markdown: string, expected: boolean])[] = [
  ["numeric", "hi @12345 there", true],
  ["name", "hi @alice_1 there", true],
  ["too-short-name", "hi @ab there", false],
  ["too-short-number", "hi @123 there", false],
  ["inside-fence", "```\n@alice\n```", false],
  ["inside-code-span", "run `@alice` now", false],
  ["inside-link", "[docs](https://example.test/@alice)", false],
  ["word-before", "mail@alice", false],
  ["double-at", "@@alice", false],
  ["nonascii", "café @alice", true],
];
for (const [name, markdown, expected] of mentionCases) {
  const found = await runCauseEffect(hasTelegramMentionNative(markdown));
  check(`mention:${name}`, () => found, expected);
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} telegram-render case(s) differ. See ${join(outDir, "report.json")}`);
