import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isPlainJsonValue } from "../src/backend/native-guards";
import { nativeAdapter } from "../src/backend/native-request";
import { getRecord } from "../src/backend/protocol";

const callNative = nativeAdapter("provider-usage");
const providerUsageOps = callNative.api;
const cursorRateLimitsNative = (value: unknown, merged: boolean) =>
  callNative({ op: "cursorRateLimits", value, merged });
const openCodeGoRateLimitsNative = (value: unknown) => callNative({ op: "openCodeGoRateLimits", value: value ?? null });
const ownKeysNative = (keys: readonly (string | undefined)[]) =>
  callNative.select("strings", { op: "ownKeysSelect", keys });
const servedByConsoleNative = (server: unknown, consoleUrl: string) =>
  providerUsageOps.servedByConsole(typeof server === "string" ? server : null, typeof server === "string", consoleUrl);

function authFileApiKeyNative(
  entry: unknown,
  servedByConsole: boolean,
): { readonly key: string; readonly servedByConsole: boolean } | null | undefined {
  if (entry !== undefined && entry !== null && !isPlainJsonValue(entry)) return undefined;
  return callNative.nullableShape(
    { op: "authFileApiKey", entry: entry ?? null, servedByConsole },
    { key: "text", servedByConsole: "boolean" },
  );
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-usage-native-e2e");

function libraryFile():
  | "openbot_provider_usage_parsers.dll"
  | "libopenbot_provider_usage_parsers.dylib"
  | "libopenbot_provider_usage_parsers.so" {
  if (process.platform === "win32") return "openbot_provider_usage_parsers.dll";
  if (process.platform === "darwin") return "libopenbot_provider_usage_parsers.dylib";
  return "libopenbot_provider_usage_parsers.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("cursor-split", () => {
    assert.deepStrictEqual(
      cursorRateLimitsNative(
        {
          billingCycleStart: 1_700_000_000_000,
          billingCycleEnd: 1_702_592_000_000,
          planUsage: { autoPercentUsed: 25, apiPercentUsed: 40, totalPercentUsed: 33 },
        },
        false,
      ),
      {
        rateLimits: {
          limitId: "cursor",
          primary: { usedPercent: 25, windowDurationMins: 43200, resetsAt: 1702592000 },
          secondary: { usedPercent: 40, windowDurationMins: 43200, resetsAt: 1702592000 },
        },
        rateLimitsByLimitId: null,
        tertiary: { usedPercent: 33, windowDurationMins: 43200, resetsAt: 1702592000 },
      },
    );
  });
  check("cursor-merged", () => {
    assert.deepStrictEqual(
      cursorRateLimitsNative(
        {
          billingCycleStart: "1700000000000",
          billingCycleEnd: "1700259200000",
          planUsage: { totalPercentUsed: 55 },
        },
        true,
      ),
      {
        rateLimits: {
          limitId: "cursor",
          primary: { usedPercent: 55, windowDurationMins: 4320, resetsAt: 1700259200 },
          secondary: null,
        },
        rateLimitsByLimitId: null,
        sharedQuotaWith: "grok",
      },
    );
  });
  check("cursor-no-usage", () => {
    assert.deepStrictEqual(cursorRateLimitsNative({}, false), { rateLimits: null, rateLimitsByLimitId: null });
    assert.deepStrictEqual(cursorRateLimitsNative("junk", false), {
      rateLimits: null,
      rateLimitsByLimitId: null,
    });
    assert.deepStrictEqual(cursorRateLimitsNative({ billingCycleStart: "abc" }, false), {
      rateLimits: null,
      rateLimitsByLimitId: null,
    });
  });
  check("opencode-go-basic", () => {
    assert.deepStrictEqual(
      openCodeGoRateLimitsNative({
        usage: {
          rolling: { percent: 10, resetsAt: "2026-01-01T05:00:00Z" },
          weekly: { percent: 20, resetsAt: "2026-01-08T00:00:00Z" },
          monthly: { percent: 30, resetsAt: "2026-02-01T00:00:00Z" },
        },
      }),
      {
        rateLimits: {
          limitId: "opencode",
          primary: { usedPercent: 10, windowDurationMins: 300, resetsAt: Date.UTC(2026, 0, 1, 5) / 1000 },
          secondary: { usedPercent: 30, windowDurationMins: 43200, resetsAt: Date.UTC(2026, 1, 1) / 1000 },
        },
        rateLimitsByLimitId: null,
        tertiary: { usedPercent: 20, windowDurationMins: 10080, resetsAt: Date.UTC(2026, 0, 8) / 1000 },
      },
    );
  });
  check("opencode-go-none", () => {
    assert.deepStrictEqual(openCodeGoRateLimitsNative({ usage: {} }), {
      rateLimits: null,
      rateLimitsByLimitId: null,
    });
    assert.deepStrictEqual(openCodeGoRateLimitsNative({ usage: { rolling: { percent: "x", resetsAt: null } } }), {
      rateLimits: null,
      rateLimitsByLimitId: null,
    });
  });
  check("opencode-go-clamp", () => {
    const result = openCodeGoRateLimitsNative({
      usage: { rolling: { percent: 150, resetsAt: "not-a-date" } },
    });
    assert.deepStrictEqual(getRecord(result, "rateLimits")?.primary, {
      usedPercent: 100,
      windowDurationMins: 300,
      resetsAt: null,
    });
  });
  check("media-providers", () => {
    assert.deepStrictEqual(
      providerUsageOps.mediaProvidersNative({
        acme: {
          env: ["acme_key", "OTHER"],
          models: { img: { type: "image" }, txt: { type: "chat" } },
        },
        plain: { models: { txt: { type: "chat" } } },
        broken: { env: "nope", models: { img: { type: "video" } } },
      }),
      { providers: ["opencode", "acme"], keys: ["OPENCODE_API_KEY", "ACME_KEY", "OTHER"] },
    );
  });
  check("served-by-console", () => {
    const consoleUrl = "https://opencode.ai/console";
    assert.strictEqual(servedByConsoleNative("https://opencode.ai/console", consoleUrl), true);
    assert.strictEqual(servedByConsoleNative("https://opencode.ai/console/", consoleUrl), true);
    assert.strictEqual(servedByConsoleNative("https://opencode.ai:443/console", consoleUrl), true);
    assert.strictEqual(servedByConsoleNative("https://opencode.ai/other", consoleUrl), false);
    assert.strictEqual(servedByConsoleNative("https://evil.example/console", consoleUrl), false);
    assert.strictEqual(servedByConsoleNative("not a url", consoleUrl), false);
    assert.strictEqual(servedByConsoleNative(undefined, consoleUrl), true);
    assert.strictEqual(servedByConsoleNative(42, consoleUrl), true);
  });
  check("auth-file-key", () => {
    assert.deepStrictEqual(authFileApiKeyNative({ type: "api", key: "sk-1" }, true), {
      key: "sk-1",
      servedByConsole: true,
    });
    assert.strictEqual(authFileApiKeyNative({ type: "oauth", key: "sk-1" }, false), null);
    assert.strictEqual(authFileApiKeyNative(undefined, false), null);
  });
  check("auth-providers-from-text", () => {
    assert.deepStrictEqual(
      providerUsageOps.authProvidersFromTextNative({
        text: '{"opencode":{"type":"api","key":"sk-1"},"broken":42,"other":{"type":"key"},"missing":{}}',
      }),
      ["opencode", "other"],
    );
    assert.deepStrictEqual(providerUsageOps.authProvidersFromTextNative({ text: "{oops" }), []);
    assert.deepStrictEqual(providerUsageOps.authProvidersFromTextNative({ text: "[]" }), []);
  });
  check("catalog-media-providers", () => {
    assert.strictEqual(providerUsageOps.catalogMetaDigestNative({ text: JSON.stringify({ digest: "d1" }) }), "d1");
    assert.strictEqual(providerUsageOps.catalogMetaDigestNative({ text: "{oops" }), null);
    assert.strictEqual(providerUsageOps.catalogMetaDigestNative({ text: JSON.stringify({ digest: 1 }) }), null);
    const body = { acme: { env: ["acme_key"], models: { img: { type: "image" } } } };
    const raw = providerUsageOps.catalogMediaProvidersNative({
      text: JSON.stringify({ digest: "d1", body }),
    });
    assert.ok(raw && raw !== "null");
    assert.deepStrictEqual(JSON.parse(raw), {
      digest: "d1",
      providers: ["opencode", "acme"],
      keys: ["OPENCODE_API_KEY", "ACME_KEY"],
    });
    const bodyText = providerUsageOps.catalogMediaProvidersNative({
      text: JSON.stringify({ digest: "d2", body: JSON.stringify(body) }),
    });
    assert.ok(bodyText && bodyText !== "null");
    assert.strictEqual(JSON.parse(bodyText).digest, "d2");
    assert.strictEqual(
      providerUsageOps.catalogMediaProvidersNative({ text: JSON.stringify({ digest: "d1", body: "{oops" }) }),
      null,
    );
    assert.strictEqual(providerUsageOps.catalogMediaProvidersNative({ text: null }), null);
  });
  check("stored-key-from-text", () => {
    const consoleUrl = "https://opencode.ai/console";
    const consoleKey = JSON.stringify({ type: "key", key: "  abc  ", metadata: { server: consoleUrl } });
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: consoleKey, consoleMode: false, consoleUrl }),
      "abc",
    );
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: consoleKey, consoleMode: true, consoleUrl }),
      "abc",
    );
    const otherServer = JSON.stringify({ type: "key", key: "abc", metadata: { server: "https://other" } });
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: otherServer, consoleMode: true, consoleUrl }),
      null,
    );
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: otherServer, consoleMode: false, consoleUrl }),
      "abc",
    );
    const noServer = JSON.stringify({ type: "key", key: "abc", metadata: null });
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: noServer, consoleMode: true, consoleUrl }),
      "abc",
    );
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({
        text: JSON.stringify({ type: "key", key: "   " }),
        consoleMode: false,
        consoleUrl,
      }),
      null,
    );
    assert.strictEqual(
      providerUsageOps.storedKeyFromTextNative({ text: "{oops", consoleMode: false, consoleUrl }),
      null,
    );
    assert.strictEqual(providerUsageOps.storedKeyFromTextNative({ text: null, consoleMode: true, consoleUrl }), null);
  });
  check("refusal-status-from-text", () => {
    assert.strictEqual(
      providerUsageOps.refusalStatusFromTextNative({
        text: JSON.stringify({ error: { type: "provider.auth", status: 429 } }),
      }),
      429,
    );
    assert.strictEqual(
      providerUsageOps.refusalStatusFromTextNative({
        text: JSON.stringify({ error: { type: "other", status: 429 } }),
      }),
      null,
    );
    assert.strictEqual(providerUsageOps.refusalStatusFromTextNative({ text: "{oops" }), null);
    assert.strictEqual(providerUsageOps.refusalStatusFromTextNative({ text: null }), null);
  });
  check("opencode-db-path", () => {
    assert.strictEqual(
      providerUsageOps.openCodeDatabasePathNative("custom.db", "/data/opencode"),
      "/data/opencode/custom.db",
    );
    assert.strictEqual(
      providerUsageOps.openCodeDatabasePathNative(null, "/data/opencode"),
      "/data/opencode/opencode.db",
    );
    assert.strictEqual(providerUsageOps.openCodeDatabasePathNative(":memory:", "/data/opencode"), null);
    assert.strictEqual(providerUsageOps.openCodeDatabasePathNative("/abs/path.db", "/data/opencode"), "/abs/path.db");
    assert.strictEqual(providerUsageOps.openCodeDatabasePathNative("../up.db", "/data/opencode"), "/data/up.db");
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROVIDER_USAGE_PARSERS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `provider usage parsers library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_PROVIDER_USAGE_PARSERS_DISABLED = "1";
  const disabledUndefined =
    cursorRateLimitsNative({}, false) === undefined &&
    openCodeGoRateLimitsNative({}) === undefined &&
    providerUsageOps.mediaProvidersNative({}) === undefined &&
    servedByConsoleNative("https://opencode.ai/console", "https://opencode.ai/console") === undefined &&
    providerUsageOps.openCodeDatabasePathNative(null, "/data") === undefined;
  delete process.env.OPENBOT_PROVIDER_USAGE_PARSERS_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

  const selectionPass =
    JSON.stringify(ownKeysNative([undefined, "k2", "", "k2", "k1"])) === '["k2","k1"]' &&
    providerUsageOps.storedKeyNative({ found: true, key: "  abc  ", served: true, consoleMode: false }) === "abc" &&
    providerUsageOps.storedKeyNative({ found: true, key: "   ", served: true, consoleMode: false }) === null &&
    providerUsageOps.storedKeyNative({ found: true, key: "abc", served: false, consoleMode: true }) === null &&
    providerUsageOps.storedKeyNative({ found: false, key: null, served: false, consoleMode: true }) === null &&
    JSON.stringify(
      providerUsageOps.authProvidersNative([
        ["opencode", true],
        ["other", false],
        ["opencode-go", true],
      ]),
    ) === '["opencode","opencode-go"]' &&
    providerUsageOps.hasMediaKeyVariable(
      [
        ["OPENAI_API_KEY", "sk-x"],
        ["OTHER_API_KEY", ""],
      ],
      ["OPENAI_API_KEY"],
    ) === true &&
    providerUsageOps.hasMediaKeyVariable([["OPENAI_API_KEY", "  "]], ["OPENAI_API_KEY"]) === false;
  results.push({ name: "stored-key-selection", pass: selectionPass });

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
