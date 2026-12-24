import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
import { websiteUrl } from "../src/backend/password-vault";

const { websiteUrlKindNative } = nativeAdapter("website-url").required;

function nativeWebsiteUrl(value: string): URL | null {
  const trimmed = value.trim();
  const kind = websiteUrlKindNative(trimmed);
  if (kind.empty) return null;
  try {
    return new URL(kind.hasScheme ? trimmed : `https://${trimmed}`);
  } catch {
    return null;
  }
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "website-url-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
  readonly expected: unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "empty",
    run: () => websiteUrl("")?.href ?? null,
    native: () => nativeWebsiteUrl("")?.href ?? null,
    expected: null,
  },
  {
    name: "spaces-only",
    run: () => websiteUrl("   ")?.href ?? null,
    native: () => nativeWebsiteUrl("   ")?.href ?? null,
    expected: null,
  },
  {
    name: "bare-host",
    run: () => websiteUrl("example.com")?.href ?? null,
    native: () => nativeWebsiteUrl("example.com")?.href ?? null,
    expected: "https://example.com/",
  },
  {
    name: "https-url",
    run: () => websiteUrl("https://example.com/path")?.href ?? null,
    native: () => nativeWebsiteUrl("https://example.com/path")?.href ?? null,
    expected: "https://example.com/path",
  },
  {
    name: "ftp-url",
    run: () => websiteUrl("ftp://example.com")?.href ?? null,
    native: () => nativeWebsiteUrl("ftp://example.com")?.href ?? null,
    expected: "ftp://example.com/",
  },
  {
    name: "digit-scheme",
    run: () => websiteUrl("1http://example.com")?.href ?? null,
    native: () => nativeWebsiteUrl("1http://example.com")?.href ?? null,
    expected: "https://1http//example.com",
  },
  {
    name: "spanish-host",
    run: () => websiteUrl("\u00a0españa.es/año?q=😀 ")?.href ?? null,
    native: () => nativeWebsiteUrl("\u00a0españa.es/año?q=😀 ")?.href ?? null,
    expected: "https://xn--espaa-rta.es/a%C3%B1o?q=%F0%9F%98%80",
  },
  {
    name: "spanish-path",
    run: () => websiteUrl("https://example.com/canci\u00f3n")?.href ?? null,
    native: () => nativeWebsiteUrl("https://example.com/canci\u00f3n")?.href ?? null,
    expected: "https://example.com/canci%C3%B3n",
  },
  {
    name: "accent-is-no-scheme",
    run: () => websiteUrl("é://example.com")?.href ?? null,
    native: () => nativeWebsiteUrl("é://example.com")?.href ?? null,
    expected: "https://xn--9ca//example.com",
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  results.push({
    name: entry.name,
    pass: matches(entry.run(), entry.expected) && matches(native, entry.expected),
    nativeUsed: native !== undefined,
  });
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
  throw new Error(`${report.failed} website-url-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
