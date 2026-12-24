import { nativeInlineAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";

const chunkMarkdownNative = (text: string, limit: number) =>
  nativeInlineAdapter("messaging/messaging-chunks", "openbot_native_messaging_chunks_v1").decode("chunkMarkdownNative", {
    op: "chunkMarkdown",
    text,
    limit,
  });

const outDir = join(import.meta.dir, "..", ".openbot-build", "messaging-chunks-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface ChunkCase {
  readonly name: string;
  readonly text: string;
  readonly limit: number;
  readonly expected?: string[];
}

const longFenced = [
  "intro text",
  "```ts",
  ...Array.from({ length: 40 }, (_, index) => `const value${index} = ${index};`),
  "```",
  "outro text",
].join("\n");

const cases: ChunkCase[] = [
  { name: "empty", text: "", limit: 4000 },
  { name: "whitespace-only", text: "  \n \n\t", limit: 4000, expected: [""] },
  { name: "single-line", text: "hello world", limit: 4000 },
  { name: "short-lines", text: "a\nb\nc", limit: 4000 },
  { name: "plain-flush", text: "aaaa bbbb\ncccc dddd\neeee ffff\ngggg hhhh", limit: 20 },
  {
    name: "fence-open-close",
    text: "```\ncode line here\nmore code\n```\nafter text\nsecond after",
    limit: 30,
    expected: ["```\ncode line here\n```", "```\nmore code\n```\nafter text", "second after"],
  },
  {
    name: "fence-unclosed",
    text: "before\n```\ncode without end",
    limit: 30,
    expected: ["before\n```\n```", "```\ncode without end"],
  },
  {
    name: "fence-leading-spaces",
    text: "   ```js\nconst x = 1;\nmore code here\n```\ndone",
    limit: 25,
    expected: ["   ```js\nconst x = 1;\n```", "```\nmore code here\n```", "done"],
  },
  { name: "fence-leading-tab", text: "\t```\ncode\n```", limit: 20 },
  { name: "fence-only", text: "```", limit: 4000, expected: [""] },
  { name: "fence-empty-block", text: "```\n```\n", limit: 20 },
  { name: "long-line-hard-split", text: "a".repeat(100), limit: 20 },
  { name: "long-words", text: "word ".repeat(30).trim(), limit: 25 },
  { name: "exact-limit", text: "x".repeat(20), limit: 20 },
  { name: "over-limit-one", text: "x".repeat(21), limit: 20 },
  {
    name: "blank-lines",
    text: "first\n\n\nsecond long line here\n\nthird",
    limit: 18,
    expected: ["first\n\n", "second long line h", "ere\n\nthird"],
  },
  { name: "crlf-lines", text: "line one\r\nline two\r\nline three is longer", limit: 20 },
  { name: "whatsapp-limit", text: longFenced, limit: 4000 },
  { name: "large-output", text: "word ".repeat(40000).trim(), limit: 4000 },
  { name: "nonascii", text: "café au lait", limit: 4000 },
  { name: "astral", text: "😀".repeat(30), limit: 20 },
  { name: "reserve-boundary", text: "a".repeat(3993), limit: 4000 },
  { name: "accent-on-boundary", text: `${"a".repeat(3991)}é`, limit: 4000 },
  { name: "accent-before-boundary", text: `${"a".repeat(3990)}éa`, limit: 4000 },
  { name: "emoji-on-boundary", text: `${"a".repeat(3991)}🙂`, limit: 4000 },
  { name: "long-ascii", text: "a".repeat(4010), limit: 4000 },
  {
    name: "emoji-across-limit",
    text: `${"a".repeat(3999)}🙂é`,
    limit: 4000,
    expected: ["a".repeat(3999), "🙂é"],
  },
  {
    name: "fenced-emoji-across-limit",
    text: "```\nabcdefghijk🙂é\n```",
    limit: 20,
    expected: ["```\nabcdefghijk\n```", "```\n🙂é\n```"],
  },
];

for (const entry of cases) {
  const native = chunkMarkdownNative(entry.text, entry.limit);
  const matches = entry.expected
    ? same(native, entry.expected)
    : native?.join(entry.text.includes("\n") ? "\n" : "") === entry.text &&
      (entry.text.length > entry.limit || native.length === 1);
  record(
    `chunk:${entry.name}`,
    native !== undefined &&
      matches &&
      native.every((part) => part.length <= entry.limit) &&
      same(chunkMarkdown(entry.text, entry.limit), native),
    native !== undefined,
  );
}

const invalidLimits: Array<{ name: string; limit: number }> = [
  { name: "limit-eight", limit: 8 },
  { name: "limit-zero", limit: 0 },
  { name: "limit-fraction", limit: 20.5 },
];

for (const entry of invalidLimits) {
  const native = chunkMarkdownNative("hello world this is a long line", entry.limit);
  record(`invalid:${entry.name}`, native === undefined, false);
}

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
  throw new Error(`${report.failed} messaging chunk case(s) differ. See ${join(outDir, "report.json")}`);
}
