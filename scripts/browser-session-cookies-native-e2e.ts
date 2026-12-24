import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { headersKeepingSessionCookies, keptSessionCookieExpiration } from "../src/backend/browser-session-cookies";
import { nativeDocument, nativeStringFilter } from "../src/backend/native-request";

const SESSION_COOKIE_LIFETIME_SECONDS = 30 * 24 * 60 * 60;

const callBrowserHelpers = nativeStringFilter("openbot_native_browser_helpers_v1");

function headersKeepingSessionCookiesNative(headers: Record<string, string[]> | null): Record<string, string[]> | null | undefined {
  const result = nativeDocument<{
    value?: Record<string, string[]> | null;
  }>("object", callBrowserHelpers(JSON.stringify({ op: "cookieHeaders", headers })));
  if (!result || result.value === undefined)
    return undefined;
  if (result.value === null)
    return null;
  const kept: Record<string, string[]> = {};
  for (const [name, entries] of Object.entries(result.value))
    kept[name] = entries;
  return kept;
}

function keptSessionCookieExpirationNative(nowMs: number): number | undefined {
  const result = nativeDocument<{
    value?: unknown;
  }>("object", callBrowserHelpers(JSON.stringify({ op: "cookieExpiration", nowMs })));
  return typeof result?.value === "number" ? result.value : undefined;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-session-cookies-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "expiration-0": 2592000,
  "expiration-1": 2592000,
  "expiration-2": 2592001,
  "expiration-3": 1702592000,
  "expiration-4": 2591999,
  "expiration-5": 2591998,
  "expiration-6": 253404892799,
  "headers-0": null,
  "headers-1": null,
  "headers-2": { "set-cookie": ["a=1; Path=/; Max-Age=2592000"] },
  "headers-3": null,
  "headers-4": null,
  "headers-5": null,
  "headers-6": { "set-cookie": ["a=1; Max-Age=2592000", "b=2; Secure; Max-Age=2592000"] },
  "headers-7": null,
  "headers-8": { "set-cookie": ["noequals; Max-Age=2592000"] },
  "headers-9": null,
  "headers-10": { "set-cookie": ["a=1; path=/; domain=x; Max-Age=2592000"] },
  "headers-11": { "set-cookie": ["café=1; Max-Age=2592000"] },
};

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

const expirationCases: readonly number[] = [0, 999, 1000, 1700000000123, -1, -1500, 253402300799999];
for (const [index, nowMs] of expirationCases.entries()) {
  compare(`expiration-${index}`, () => keptSessionCookieExpiration(nowMs));
}

const headerCases: Array<{ readonly headers: Record<string, string[]> | undefined }> = [
  { headers: undefined },
  { headers: {} },
  { headers: { "set-cookie": ["a=1; Path=/"] } },
  { headers: { "Set-Cookie": ["a=1; Expires=Wed, 01 Jan 2030 00:00:00 GMT"] } },
  { headers: { "SET-COOKIE": ["a=1; Max-Age=10"] } },
  { headers: { "set-cookie": ["a=; Path=/"] } },
  { headers: { "set-cookie": ["a=1", "b=2; Secure"] } },
  { headers: { "x-other": ["v"], "set-cookie": ["a=1; expires=soon"] } },
  { headers: { "set-cookie": ["noequals"] } },
  { headers: { "set-cookie": ["a=1;  Max-Age =5"] } },
  { headers: { "set-cookie": ["a=1; path=/; domain=x"] } },
  { headers: { "set-cookie": ["café=1"] } },
];
for (const [index, entry] of headerCases.entries()) {
  compare(`headers-${index}`, () => headersKeepingSessionCookies(entry.headers));
}

delete process.env.OPENBOT_BROWSER_SESSION_COOKIES_DISABLED;
results.push({
  name: "direct-expiration",
  pass:
    keptSessionCookieExpirationNative(1700000000123) === 1700000000 + SESSION_COOKIE_LIFETIME_SECONDS &&
    keptSessionCookieExpirationNative(-1500) === Math.floor(-1500 / 1000) + SESSION_COOKIE_LIFETIME_SECONDS,
});
results.push({
  name: "direct-headers",
  pass:
    JSON.stringify(headersKeepingSessionCookiesNative({ "set-cookie": ["a=1"] })) ===
      JSON.stringify({ "set-cookie": [`a=1; Max-Age=${SESSION_COOKIE_LIFETIME_SECONDS}`] }) &&
    headersKeepingSessionCookiesNative({ "set-cookie": ["a=1; Max-Age=3"] }) === null &&
    headersKeepingSessionCookiesNative(null) === null,
});
process.env.OPENBOT_BROWSER_SESSION_COOKIES_DISABLED = "1";

delete process.env.OPENBOT_BROWSER_SESSION_COOKIES_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-session-cookies case(s) differ. See ${join(outDir, "report.json")}`);
}
