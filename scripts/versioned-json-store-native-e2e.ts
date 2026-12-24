import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseJson, versionedJsonFallbackPath, versionedJsonLastGoodPath } from "../src/backend/versioned-json-store";

const outDir = join(import.meta.dir, "..", ".openbot-build", "versioned-json-store-native-e2e");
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

const fallbackCases: Array<{ name: string; path: string; version: number }> = [
  { name: "plain-path", path: "/data/store.json", version: 2 },
  { name: "version-zero", path: "file", version: 0 },
  { name: "version-large", path: "/a/b/c", version: 10 },
  { name: "spanish-path", path: "/Users/José/año 😀.json", version: 3 },
];

for (const entry of fallbackCases) {
  const expected = `${entry.path}.v${entry.version}`;
  record(`fallback:${entry.name}`, versionedJsonFallbackPath(entry.path, entry.version) === expected, true);
}

const lastGoodCases: Array<{ name: string; path: string }> = [
  { name: "plain-path", path: "/data/store.json" },
  { name: "relative-path", path: "state.json" },
  { name: "spanish-path", path: "/Users/José/año 😀.json" },
];

for (const entry of lastGoodCases) {
  const expected = `${entry.path}.last-good`;
  record(`last-good:${entry.name}`, versionedJsonLastGoodPath(entry.path) === expected, true);
}

const parseCases: Array<{ name: string; contents: string; expected: unknown }> = [
  {
    name: "valid-object",
    contents: '{"version":1,"key":"value"}',
    expected: { ok: true, value: { version: 1, key: "value" } },
  },
  { name: "valid-array", contents: "[1,2,3]", expected: { ok: true, value: [1, 2, 3] } },
  { name: "valid-string", contents: '"hello"', expected: { ok: true, value: "hello" } },
  { name: "valid-number", contents: "42.5", expected: { ok: true, value: 42.5 } },
  { name: "valid-null", contents: "null", expected: { ok: true, value: null } },
  { name: "empty-contents", contents: "", expected: { ok: false } },
  { name: "nul-only", contents: "\0\0", expected: { ok: false } },
  { name: "whitespace-only", contents: "  \n\t ", expected: { ok: false } },
  { name: "malformed-json", contents: "{no-json", expected: { ok: false } },
  { name: "trailing-junk", contents: '{"a":1} extra', expected: { ok: false } },
  { name: "bom-prefixed", contents: '\uFEFF{"a":1}', expected: { ok: true, value: { a: 1 } } },
  { name: "half-emoji", contents: '{"name":"\\ud83d"}', expected: { ok: true, value: { name: "\ud83d" } } },
  { name: "nonascii", contents: '{"name":"café"}', expected: { ok: true, value: { name: "café" } } },
];

for (const entry of parseCases) {
  const actual = parseJson(entry.contents);
  record(`parse:${entry.name}`, same(actual, entry.expected), false);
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
  throw new Error(`${report.failed} versioned json case(s) differ. See ${join(outDir, "report.json")}`);
}
