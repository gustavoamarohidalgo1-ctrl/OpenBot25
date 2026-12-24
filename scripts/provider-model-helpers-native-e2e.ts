import { mkdirSync, writeFileSync } from "node:fs";

import { join } from "node:path";
import { type ProviderAccountStatus } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import type { AgentProvider } from "../src/backend/agent-client";

import { N as engineN } from "../src/backend/browser-tools";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

import { isKeyAccountSupport } from "../src/backend/provider-drivers";

const modelToolsF = (a: AgentProvider, b: string, c: readonly ProviderAccountStatus[] | undefined): string => engineN<string>("listedAccountId", { p: a, id: b, r: c ?? null });

const callNative = nativeAdapter("agent/model-tools");

const modelToolsNativeOperations = callNative.api;

const providerDriversNativeCallNative = nativeInlineAdapter("provider-drivers", "openbot_native_provider_drivers_v1");

const driverTextValue = (request: unknown): string | undefined => providerDriversNativeCallNative.select("text", request);

function claudeFallbackApiKeyNative(fields: NativeRecord<"ClaudeFallbackApiKeyInput">): string | null | undefined {
  const text = driverTextValue({ op: "claudeFallbackApiKey", ...fields });
  if (text === undefined)
    return undefined;
  if (text === "__undefined__")
    return null;
  return text === "null" ? null : text;
}

const providerDriversNativeOperations = providerDriversNativeCallNative.api;

const listedAccountId = modelToolsF;

const modelToolsOps = modelToolsNativeOperations;

const providerDriversOps = providerDriversNativeOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-model-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(results, "is-key-support-true", providerDriversOps.isKeyAccountSupportNative({ keyEnvironment: "X_KEY" }), true);
push(results, "key-account-callback", isKeyAccountSupport({ keyEnvironment: () => ({}) }), true);
push(results, "no-key-account", isKeyAccountSupport(undefined), false);
const loginFailure = sourceText("error.provider.claudeLoginNotSaved");
push(
  results,
  "curly-apostrophe",
  providerDriversOps.claudeSignInFailureNative("Couldn’t save your login", loginFailure),
  loginFailure,
);
push(
  results,
  "unicode-wildcard",
  providerDriversOps.claudeSignInFailureNative("couldnİt save your login", loginFailure),
  loginFailure,
);
push(
  results,
  "unicode-case-fold",
  providerDriversOps.claudeSignInFailureNative("couldn't ſave your login", loginFailure),
  loginFailure,
);
push(
  results,
  "unicode-separator",
  providerDriversOps.claudeSignInFailureNative("couldn\u2028t save your login", loginFailure),
  null,
);
push(
  results,
  "line-break",
  providerDriversOps.claudeSignInFailureNative("couldn\nt save your login", loginFailure),
  null,
);
push(
  results,
  "claude-sign-in-failure",
  providerDriversOps.claudeSignInFailureNative(
    "error: couldn't save your login data",
    sourceText("error.provider.claudeLoginNotSaved"),
  ),
  loginFailure,
);
push(results, "opencode-env", parsed(providerDriversOps.opencodeEnvNative("managed")), {
  OPENCODE_DISABLE_AUTOUPDATE: "1",
});

push(
  results,
  "claude-fallback-key",
  claudeFallbackApiKeyNative({ hasAccountEnvironment: false, variables: {}, apiKey: "the-key" }),
  "the-key",
);

push(
  results,
  "listed-account-id",
  modelToolsOps.listedAccountIdNative({
    provider: "codex",
    accountId: "acct-1",
    apiKeyAccountId: "api-key-account",
    defaultAccountId: "default",
    rows: null,
  }),
  listedAccountId("codex", "acct-1", undefined),
);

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
  throw new Error(`${report.failed} provider/model helper case(s) differ. See ${join(outDir, "report.json")}`);
}
