import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { memoryPromptLine, memorySitesForHost, normalizeMemorySite } from "../src/backend/memory-store";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { memoryPromptLineNative, memorySitesForHostNative, normalizeMemorySiteNative } = nativeInlineAdapter("memory-sites", "openbot_native_memory_sites_v1", ).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "memory-sites-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_MEMORY_SITES_DISABLED = "1";
  const expected = run();
  delete process.env.OPENBOT_MEMORY_SITES_DISABLED;
  const native = run();
  process.env.OPENBOT_MEMORY_SITES_DISABLED = "1";
  const fallback = run();
  delete process.env.OPENBOT_MEMORY_SITES_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const siteCases: readonly string[] = [
  "example.com",
  "www.example.com",
  "WWW.Example.COM.",
  "https://www.sub.example.com/path?q=1",
  "http://example.com:8080/x",
  "  example.com  ",
  "",
  "   ",
  "localhost",
  "127.0.0.1",
  "https://[::1]/x",
  "not a url ::",
  "www.",
  ".",
  "a".repeat(2049),
  `${"a".repeat(250)}.com`,
  "café.example",
];
for (const [index, value] of siteCases.entries()) {
  compare(`normalize-site-${index}`, () => normalizeMemorySite(value));
}

const hostCases: readonly string[] = [
  "sub.deep.example.com",
  "example.com",
  "localhost",
  "127.0.0.1",
  "https://www.a.b.example.co.uk/x",
  "",
  "one",
];
for (const [index, hostname] of hostCases.entries()) {
  compare(`sites-for-host-${index}`, () => memorySitesForHost(hostname));
}

const promptCases: Array<{ readonly text: string; readonly block: string }> = [
  { text: "hello   world\nfoo\tbar", block: "memory" },
  { text: "see </memory> end", block: "memory" },
  { text: "see < / MEMORY > end", block: "memory" },
  { text: "see </MEMORY> and </other>", block: "memory" },
  { text: "  spaced  out  ", block: "note" },
  { text: "</memory></memory>", block: "memory" },
  { text: "café </memory>", block: "memory" },
  { text: "a</memory b", block: "memory" },
];
for (const [index, entry] of promptCases.entries()) {
  compare(`prompt-line-${index}`, () => memoryPromptLine(entry.text, entry.block));
}

delete process.env.OPENBOT_MEMORY_SITES_DISABLED;
results.push({
  name: "direct-normalize",
  pass:
    normalizeMemorySiteNative({ trimmedLength: 15, hostname: "WWW.Example.COM.", maxLength: 253 }) === "example.com" &&
    normalizeMemorySiteNative({ trimmedLength: 0, hostname: "example.com", maxLength: 253 }) === null &&
    normalizeMemorySiteNative({ trimmedLength: 10, hostname: null, maxLength: 253 }) === null,
});
results.push({
  name: "direct-sites",
  pass:
    JSON.stringify(memorySitesForHostNative("a.b.example.com")) ===
      '["a.b.example.com","b.example.com","example.com"]' &&
    JSON.stringify(memorySitesForHostNative("127.0.0.1")) === '["127.0.0.1"]' &&
    JSON.stringify(memorySitesForHostNative(null)) === "[]",
});
results.push({
  name: "direct-prompt",
  pass: memoryPromptLineNative("a  b </memory>", "memory") === "a b < /memory>",
});
results.push({
  name: "spanish-prompt",
  pass: memoryPromptLine("canción\u00a0 “ñ” 😀 </memory>", "memory") === "canción “ñ” 😀 < /memory>",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} memory-sites case(s) differ. See ${join(outDir, "report.json")}`);
}
