import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, posix, resolve, win32 } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { apiUrl, managedProvider } from "../src/backend/kimi-usage";
import { kimiCodeHomeDirectory, kimiHomeDirectory } from "../src/backend/process-confinement";
import type { AccountRateLimitsReadResult, AccountRateLimitWindowResult } from "../src/backend/protocol";
import { nativeStringFilter } from "../src/backend/native-request";
import { rustRules } from "../src/backend/rust-logic";
const runKimiUsage = nativeStringFilter("openbot_native_kimi_usage_v1");
const callKimiUsage = (request: object) => JSON.parse(runKimiUsage(JSON.stringify(request)) ?? "{}");

const OUT = resolve(import.meta.dirname, "../.openbot-build/kimi-usage-parity-e2e");

function libraryFile(): "openbot_native.dll" | "libopenbot_native.dylib" | "libopenbot_native.so" {
  if (process.platform === "win32") return "openbot_native.dll";
  if (process.platform === "darwin") return "libopenbot_native.dylib";
  return "libopenbot_native.so";
}

interface ManagedKimiProvider {
  readonly baseUrl: string | null;
  readonly key: string | null;
}

interface DecodedKimiToken {
  readonly accessToken: string;
  readonly refreshToken: string | null;
  readonly expiresAt: number | null;
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const CONFIG_CASES: readonly {
  readonly name: string;
  readonly config: string;
  readonly expected: ManagedKimiProvider;
}[] = [
  {
    name: "provider-inline-oauth",
    expected: { baseUrl: "https://api.kimi.com/coding/v1", key: "oauth/token-1" },
    config:
      '[providers."managed:kimi-code"]\nbase_url = "https://api.kimi.com/coding/v1"\noauth = { key = "oauth/token-1" }\n',
  },
  {
    name: "oauth-section-single-quotes",
    expected: { baseUrl: null, key: "secret-1" },
    config: "[providers.\"managed:kimi-code\".oauth]\nkey = 'secret-1'\n",
  },
  {
    name: "inline-key-wins-over-oauth-section",
    expected: { baseUrl: null, key: "oauth/first" },
    config:
      '[providers."managed:kimi-code"]\noauth = { key = "oauth/first" }\n[providers."managed:kimi-code".oauth]\nkey = "second"\n',
  },
  {
    name: "first-base-url-wins",
    expected: { baseUrl: "https://first.example", key: null },
    config:
      '[providers."managed:kimi-code"]\nbase_url = "https://first.example"\nbase_url = "https://second.example"\n',
  },
  {
    name: "spaces-and-comment-header",
    expected: { baseUrl: "https://single.example", key: null },
    config: "[ providers.'managed:kimi-code' ] # managed\nbase_url='https://single.example'\n",
  },
  {
    name: "crlf-config",
    expected: { baseUrl: "https://crlf.example", key: "oauth/crlf" },
    config:
      '[providers."managed:kimi-code"]\r\nbase_url = "https://crlf.example"\r\noauth = { key = "oauth/crlf" }\r\n',
  },
  {
    name: "quoted-special-chars",
    expected: { baseUrl: "https://example.com/a=b#c?d=e", key: null },
    config: '[providers."managed:kimi-code"]\nbase_url = "https://example.com/a=b#c?d=e"\n',
  },
  {
    name: "unterminated-quote",
    expected: { baseUrl: null, key: null },
    config: '[providers."managed:kimi-code"]\nbase_url = "https://open.example\n',
  },
  {
    name: "other-section-ignored",
    expected: { baseUrl: null, key: null },
    config: '[providers.other]\nbase_url = "https://other.example"\n[providers."managed:kimi-code"]\nkey = "plain"\n',
  },
  {
    name: "inline-multiple-keys-last-wins",
    expected: { baseUrl: null, key: "second" },
    config: '[providers."managed:kimi-code"]\noauth = { key = "first", other = 1, key = "second" }\n',
  },
  {
    name: "inline-xkey-no-boundary",
    expected: { baseUrl: null, key: null },
    config: '[providers."managed:kimi-code"]\noauth = { xkey = "no" }\n',
  },
  { name: "empty-config", expected: { baseUrl: null, key: null }, config: "" },
  {
    name: "spaces-around-equals",
    expected: { baseUrl: "https://spaced.example", key: null },
    config: '[providers."managed:kimi-code"]\nbase_url    =    "https://spaced.example"\n',
  },
  {
    name: "plain-key-in-provider-ignored",
    expected: { baseUrl: null, key: null },
    config: '[providers."managed:kimi-code"]\nkey = "plain-secret"\n',
  },
];

const API_URL_CASES: readonly {
  readonly name: string;
  readonly url: string;
  readonly expected: string | null;
}[] = [
  { name: "url-known-https", expected: "https://api.kimi.com/coding/v1", url: "https://api.kimi.com/coding/v1" },
  { name: "url-trailing-slash", expected: "https://api.kimi.com/coding/v1", url: "https://api.kimi.com/coding/v1/" },
  { name: "url-root-slash", expected: "https://api.kimi.com", url: "https://api.kimi.com/" },
  { name: "url-no-path", expected: "https://api.kimi.com", url: "https://api.kimi.com" },
  { name: "url-http-null", expected: null, url: "http://api.kimi.com/x" },
  { name: "url-userinfo-null", expected: null, url: "https://user@api.kimi.com" },
  { name: "url-user-pass-null", expected: null, url: "https://user:pass@api.kimi.com" },
  { name: "url-empty-userinfo", expected: "https://api.kimi.com", url: "https://@api.kimi.com" },
  { name: "url-empty-user-pass", expected: "https://api.kimi.com", url: "https://:@api.kimi.com" },
  { name: "url-port-kept", expected: "https://api.kimi.com:8443/v1", url: "https://api.kimi.com:8443/v1" },
  { name: "url-port-443-dropped", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com:443/v1" },
  { name: "url-port-0443-dropped", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com:0443/v1" },
  { name: "url-port-too-large", expected: null, url: "https://api.kimi.com:99999/v1" },
  { name: "url-port-invalid", expected: null, url: "https://api.kimi.com:abc/v1" },
  { name: "url-empty-port", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com:/v1" },
  { name: "url-query-null", expected: null, url: "https://api.kimi.com/v1?x=1" },
  { name: "url-bare-query", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com/v1?" },
  { name: "url-bare-fragment", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com/v1#" },
  { name: "url-fragment-null", expected: null, url: "https://api.kimi.com/v1#frag" },
  { name: "url-uppercase-scheme-host", expected: "https://api.kimi.com/V1", url: "HTTPS://API.KIMI.COM/V1" },
  { name: "url-percent-path-kept", expected: "https://api.kimi.com/%41%42", url: "https://api.kimi.com/%41%42" },
  { name: "url-dot-segment", expected: "https://api.kimi.com/b", url: "https://api.kimi.com/a/../b" },
  { name: "url-backslash", expected: "https://api.kimi.com/v1", url: "https://api.kimi.com\\v1" },
  { name: "url-ipv6", expected: null, url: "https://[::1]/v1" },
  { name: "url-no-slashes", expected: "https://api.kimi.com", url: "https:api.kimi.com" },
  { name: "url-space", expected: "https://api.kimi.com/a%20b", url: "https://api.kimi.com/a b" },
  { name: "url-percent-host", expected: "https://example.com/v1", url: "https://%65xample.com/v1" },
  { name: "url-empty-string", expected: null, url: "" },
  {
    name: "url-spanish-host-path",
    expected: "https://xn--espaa-rta.example/v1/%C3%B1",
    url: "https://españa.example/v1/ñ/",
  },
  { name: "url-spanish-http-null", expected: null, url: "http://españa.example/v1" },
  { name: "url-spanish-text-null", expected: null, url: "canción 😀" },
];

const CREDENTIAL_CASES: readonly { readonly name: string; readonly key: string; readonly expected: string | null }[] = [
  { name: "oauth-prefix", key: "oauth/kimi-code", expected: "kimi-code.json" },
  { name: "plain-name", key: "plain-name", expected: "plain-name.json" },
  { name: "oauth-empty-name", key: "oauth/", expected: null },
  { name: "empty-key", key: "", expected: null },
  { name: "dot-dot-evil", key: "../evil", expected: null },
  { name: "oauth-dot-dot-evil", key: "oauth/../evil", expected: null },
  { name: "slash-inside", key: "a/b", expected: null },
  { name: "backslash-inside", key: "a\\b", expected: null },
  { name: "hidden-dotfile", key: ".hidden", expected: null },
  { name: "oauth-hidden", key: "oauth/.hidden", expected: null },
];
const signInSource = (providerKey: string | null, providerBaseUrl: string | null, configuredBaseUrl: string | null) =>
  rustRules("connectionRules")<{ credentialFile: string | null; baseUrl: string }>("kimiSignInSource", {
    providerKey,
    providerBaseUrl,
    configuredBaseUrl,
  });

const emptyLimits = { rateLimits: null, rateLimitsByLimitId: null };

function usageWindow(
  usedPercent: number,
  windowDurationMins: number | null = null,
  resetsAt: number | null = null,
): AccountRateLimitWindowResult {
  return { usedPercent, windowDurationMins, resetsAt };
}

function expectedLimits(
  primary: AccountRateLimitWindowResult | null,
  secondary: AccountRateLimitWindowResult | null = null,
  tertiary?: AccountRateLimitWindowResult,
): AccountRateLimitsReadResult {
  return {
    rateLimits: { limitId: "kimi", primary, secondary },
    rateLimitsByLimitId: null,
    ...(tertiary ? { tertiary } : {}),
  };
}

const RATE_LIMIT_CASES: readonly {
  readonly name: string;
  readonly value: unknown;
  readonly expected: AccountRateLimitsReadResult | undefined;
}[] = [
  {
    name: "limits-rolling-basic",
    expected: expectedLimits(usageWindow(40, 300, Date.UTC(2026, 0, 1) / 1_000)),
    value: {
      limits: [
        {
          window: { duration: 5, timeUnit: "TIME_UNIT_HOUR" },
          detail: { limit: 100, used: 40, resetTime: "2026-01-01T00:00:00Z" },
        },
      ],
    },
  },
  {
    name: "limits-rolling-shortest",
    expected: expectedLimits(usageWindow(90, 60)),
    value: {
      limits: [
        { window: { duration: 5, timeUnit: "TIME_UNIT_HOUR" }, detail: { limit: 100, used: 10 } },
        { window: { duration: 1, timeUnit: "TIME_UNIT_HOUR" }, detail: { limit: 100, used: 90 } },
      ],
    },
  },
  {
    name: "limits-weekly-from-remaining",
    expected: expectedLimits(null, usageWindow(75, 10_080)),
    value: { usage: { limit: 200, remaining: 50 } },
  },
  {
    name: "limits-ratio-primary",
    expected: expectedLimits(usageWindow(50, 300, Date.UTC(2026, 0, 1, 6) / 1_000)),
    value: { usages: { limit_5h: { used_ratio: 0.5, reset_time: "2026-01-01T06:00:00Z" } } },
  },
  {
    name: "limits-binding-later-reset",
    expected: expectedLimits(
      null,
      usageWindow(100, 10_080, Date.UTC(2026, 0, 10) / 1_000),
      usageWindow(100, 43_200, Date.UTC(2026, 0, 5) / 1_000),
    ),
    value: {
      usage: { limit: 100, used: 120, resetTime: "2026-01-10T00:00:00Z" },
      usages: { limit_month_total: { used_ratio: 1.5, reset_time: "2026-01-05T00:00:00Z" } },
    },
  },
  {
    name: "limits-binding-higher-percent",
    expected: expectedLimits(null, usageWindow(80, 43_200), usageWindow(50, 10_080)),
    value: {
      usage: { limit: 100, used: 50 },
      usages: { limit_month_total: { used_ratio: 0.8 } },
    },
  },
  { name: "limits-empty", expected: emptyLimits, value: {} },
  {
    name: "limits-count-strings",
    expected: expectedLimits(usageWindow(25)),
    value: { limits: [{ detail: { limit: "100", used: "25" } }] },
  },
  {
    name: "limits-count-invalid-string",
    expected: undefined,
    value: { limits: [{ detail: { limit: "abc", used: 10 } }] },
  },
  {
    name: "limits-reset-invalid-gate",
    expected: undefined,
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "tomorrow" } }] },
  },
  {
    name: "limits-reset-no-tz-gate",
    expected: undefined,
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-01-01T00:00:00" } }] },
  },
  {
    name: "limits-reset-feb30",
    expected: expectedLimits(usageWindow(10, null, Date.UTC(2026, 2, 2) / 1_000)),
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-02-30T00:00:00Z" } }] },
  },
  {
    name: "limits-reset-hour24",
    expected: expectedLimits(usageWindow(10, null, Date.UTC(2026, 0, 2) / 1_000)),
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-01-01T24:00:00Z" } }] },
  },
  {
    name: "limits-reset-fraction",
    expected: expectedLimits(usageWindow(10, null, Date.UTC(2026, 0, 1, 0, 0, 0, 123) / 1_000)),
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-01-01T00:00:00.1239Z" } }] },
  },
  {
    name: "limits-reset-offset-colon",
    expected: expectedLimits(usageWindow(10, null, Date.UTC(2025, 11, 31, 18, 30) / 1_000)),
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-01-01T00:00:00+05:30" } }] },
  },
  {
    name: "limits-reset-offset-compact",
    expected: expectedLimits(usageWindow(10, null, Date.UTC(2025, 11, 31, 18, 30) / 1_000)),
    value: { limits: [{ detail: { limit: 100, used: 10, resetTime: "2026-01-01T00:00:00+0530" } }] },
  },
  {
    name: "limits-ratio-string-count",
    expected: expectedLimits(usageWindow(25, 300)),
    value: { usages: { limit_5h: { used_ratio: "0.25" } } },
  },
  {
    name: "limits-unknown-time-unit",
    expected: expectedLimits(usageWindow(30)),
    value: {
      limits: [
        {
          window: { duration: 2, timeUnit: "TIME_UNIT_WEEK" },
          detail: { limit: 100, used: 30 },
        },
      ],
    },
  },
  {
    name: "limits-detail-limit-zero",
    expected: emptyLimits,
    value: { limits: [{ detail: { limit: 0, used: 10 } }] },
  },
];

const simpleToken = { accessToken: "tok", refreshToken: null, expiresAt: null };
const TOKEN_CASES: readonly {
  readonly name: string;
  readonly text: string;
  readonly expected: DecodedKimiToken | null;
}[] = [
  {
    name: "token-valid-full",
    expected: { accessToken: "tok", refreshToken: "ref", expiresAt: 123.5 },
    text: '{"access_token":"tok","refresh_token":"ref","expires_at":123.5}',
  },
  { name: "token-minimal", expected: simpleToken, text: '{"access_token":"tok"}' },
  { name: "token-refresh-null", expected: simpleToken, text: '{"access_token":"tok","refresh_token":null}' },
  {
    name: "token-refresh-empty",
    expected: { ...simpleToken, refreshToken: "" },
    text: '{"access_token":"tok","refresh_token":""}',
  },
  { name: "token-access-empty", expected: null, text: '{"access_token":""}' },
  { name: "token-access-space", expected: { ...simpleToken, accessToken: " " }, text: '{"access_token":" "}' },
  { name: "token-access-number", expected: null, text: '{"access_token":42}' },
  { name: "token-expires-null", expected: null, text: '{"access_token":"tok","expires_at":null}' },
  { name: "token-expires-string", expected: null, text: '{"access_token":"tok","expires_at":"123"}' },
  { name: "token-expires-huge", expected: null, text: '{"access_token":"tok","expires_at":1e999}' },
  { name: "token-refresh-number", expected: null, text: '{"access_token":"tok","refresh_token":42}' },
  { name: "token-top-array", expected: null, text: "[1,2]" },
  { name: "token-top-string", expected: null, text: '"str"' },
  { name: "token-bad-json", expected: null, text: "{bad json" },
  { name: "token-excess-keys", expected: simpleToken, text: '{"access_token":"tok","extra":1}' },
  {
    name: "token-expires-int",
    expected: { ...simpleToken, expiresAt: 1893456000 },
    text: '{"access_token":"tok","expires_at":1893456000}',
  },
];

const HOME_CASES: readonly {
  readonly name: string;
  readonly python: boolean;
  readonly env: NodeJS.ProcessEnv;
  readonly home: string;
  readonly expected: string;
}[] = [
  {
    name: "home-share-set-trimmed",
    expected: "/opt/kimi",
    python: true,
    env: { KIMI_SHARE_DIR: " /opt/kimi " },
    home: "/home/u",
  },
  { name: "home-share-unset", expected: "/home/u/.kimi", python: true, env: {}, home: "/home/u" },
  {
    name: "home-share-blank",
    expected: "/home/u/.kimi",
    python: true,
    env: { KIMI_SHARE_DIR: "   " },
    home: "/home/u",
  },
  {
    name: "home-share-relative",
    expected: "../kimi",
    python: true,
    env: { KIMI_SHARE_DIR: "../kimi" },
    home: "/home/u",
  },
  {
    name: "home-code-set",
    expected: "/opt/code",
    python: false,
    env: { KIMI_CODE_HOME: "/opt/code" },
    home: "/home/u",
  },
  { name: "home-code-unset", expected: "/home/u/.kimi-code", python: false, env: {}, home: "/home/u" },
  {
    name: "home-code-blank",
    expected: "/home/u/.kimi-code",
    python: false,
    env: { KIMI_CODE_HOME: "  " },
    home: "/home/u",
  },
];

const JOIN_CASES: readonly { readonly name: string; readonly base: string; readonly parts: readonly string[] }[] = [
  { name: "join-config", base: "/home/u/.kimi", parts: ["config.toml"] },
  { name: "join-credentials", base: "/home/u/.kimi", parts: ["credentials", "x.json"] },
  { name: "join-trailing-slash-base", base: "/home/u/", parts: ["credentials", "x.json"] },
  { name: "join-dotdot-normalizes", base: "/home/u", parts: ["a", "..", "b"] },
  { name: "join-root-base", base: "/", parts: ["x"] },
  { name: "join-relative-base", base: "rel/home", parts: ["credentials", "x.json"] },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_NATIVE_REQUEST_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `Native library not found at ${libraryPath}`);

  for (const { name, config, expected } of CONFIG_CASES) {
    results.push({ name, pass: isDeepStrictEqual(managedProvider(config), expected) });
  }
  
  for (const { name, url, expected } of API_URL_CASES) {
    results.push({ name, pass: apiUrl(url) === expected });
  }
  for (const { name, key, expected } of CREDENTIAL_CASES) {
    results.push({ name: `credential-${name}`, pass: signInSource(key, null, null).credentialFile === expected });
  }
  results.push({
    name: "sign-in-source-defaults",
    pass: isDeepStrictEqual(signInSource(null, null, null), {
      credentialFile: "kimi-code.json",
      baseUrl: "https://api.kimi.com/coding/v1",
    }),
  });
  const ownAddress = signInSource(null, "https://provider.example/v1", " https://own.example/v1 ").baseUrl;
  results.push({ name: "sign-in-source-configured-url", pass: ownAddress === "https://own.example/v1" });
  for (const { name, python, env, home, expected } of HOME_CASES) {
    const readHome = python ? kimiHomeDirectory : kimiCodeHomeDirectory;
    const request = {
      op: "homeDirectory",
      python,
      home,
      shareDir: env.KIMI_SHARE_DIR ?? null,
      codeHome: env.KIMI_CODE_HOME ?? null,
    };
    const native = callKimiUsage(request);
    assert.equal(readHome(env, home), process.platform === "win32" ? win32.normalize(expected) : expected, name);
    results.push({ name, pass: isDeepStrictEqual(native, { homeDir: expected }) });
  }
  for (const { name, base, parts } of JOIN_CASES) {
    const joined = callKimiUsage({ op: "joinPath", base, parts });
    results.push({ name, pass: isDeepStrictEqual(joined, { path: posix.join(base, ...parts) }) });
  }
  for (const { name, text, expected } of TOKEN_CASES) {
    results.push({ name, pass: isDeepStrictEqual(callKimiUsage({ op: "decodeToken", text }), { token: expected }) });
  }
  for (const { name, value, expected } of RATE_LIMIT_CASES) {
    results.push({ name, pass: isDeepStrictEqual(callKimiUsage({ op: "rateLimits", value }).result, expected) });
  }

  results.push({
    name: "token-hash",
    pass:
      callKimiUsage({ op: "tokenHash", refreshToken: "refresh-abc", accessToken: "access-xyz" }).value ===
        createHash("sha256").update("refresh-abc").digest("hex") &&
      callKimiUsage({ op: "tokenHash", refreshToken: null, accessToken: "access-xyz" }).value ===
        createHash("sha256").update("access-xyz").digest("hex"),
  });

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
