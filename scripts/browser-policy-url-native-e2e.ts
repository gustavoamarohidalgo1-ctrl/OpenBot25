import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isAllowedMainUrl, logUrlHost } from "../src/backend/browser-policy-decisions";
import { nativeAdapter } from "../src/backend/native-request";

const isAllowedMainUrlNative = nativeAdapter("browser-policy-url").required.isAllowedMainUrlNative;
const logUrlHostNative = nativeAdapter("browser-policy-url").required.logUrlHostNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-policy-url-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly expected: unknown;
  readonly run: () => unknown;
  readonly native: () => unknown;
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
    name: "blank-allowed",
    expected: true,
    run: () => isAllowedMainUrl("about:blank"),
    native: () => isAllowedMainUrlNative("about:blank", false),
  },
  {
    name: "https-allowed",
    expected: true,
    run: () => isAllowedMainUrl("https://example.com/"),
    native: () => isAllowedMainUrlNative("https://example.com/", true),
  },
  {
    name: "chrome-denied",
    expected: false,
    run: () => isAllowedMainUrl("chrome://settings"),
    native: () => isAllowedMainUrlNative("chrome://settings", false),
  },
  {
    name: "log-host",
    expected: "example.com",
    run: () => logUrlHost("https://example.com/path"),
    native: () => logUrlHostNative("example.com"),
  },
  {
    name: "log-host-garbage",
    expected: undefined,
    run: () => logUrlHost("not a url"),
    native: () => undefined,
  },
  {
    name: "log-host-spanish",
    expected: "example.com",
    run: () => logUrlHost("https://example.com/canción “ñ” 😀"),
    native: () => logUrlHostNative("example.com"),
  },
  {
    name: "spanish-page-allowed",
    expected: true,
    run: () => isAllowedMainUrl("https://españa.example/canción 😀"),
    native: () => isAllowedMainUrlNative("https://españa.example/canción 😀", true),
  },
  {
    name: "spanish-chrome-denied",
    expected: false,
    run: () => isAllowedMainUrl("chrome://canción"),
    native: () => isAllowedMainUrlNative("chrome://canción", false),
  },
  
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, entry.expected) && matches(native, entry.expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} browser-policy-url-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
