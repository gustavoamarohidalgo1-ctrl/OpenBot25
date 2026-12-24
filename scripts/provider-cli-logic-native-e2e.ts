import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import {
  antigravityAppDataDir,
  BUILT_IN_PROVIDER_DRIVERS,
  claudeSignInFailure,
  codexVariableOverrides,
  isKeyAccountSupport,
  requireProviderDriver,
} from "../src/backend/provider-drivers";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "provider-cli-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `providerCliLogic.${op}`, ...fields }))),
  );
}

interface AntigravityTemp {
  root: string;
  availableDiskBytes: number | null;
}
interface AuthState {
  kind: string;
  email?: string | null;
}
interface AccountRow {
  id: string;
  label: string | null;
  email: string | null;
  state: string;
  message: string | null;
  usesApiKey?: boolean;
  models?: readonly { readonly id: string }[] | null;
}
interface ResetRow {
  provider: string;
  accountId: string;
  available: number;
}
interface Reading {
  id: string;
  accountId: string;
  primary: { usedPercent: number } | null;
  secondary: null;
  extra: boolean;
}
interface StatePatch {
  state: string;
  email: string | null;
  organization: string | null;
  message: string | null;
  usesApiKey: boolean;
  checkedAt: number;
  changed: boolean;
  fromState: string | null;
}
interface CodeStart {
  accountId: string;
  start: {
    kind: string;
    userCode?: string;
    verificationUrl?: string;
    verificationUrlComplete?: string;
    expiresAt?: number;
  };
}
interface LoginStatus {
  result: { error: string | null } | null;
}
interface McpChallengeFlags {
  bearer: boolean;
  insufficientScope: boolean;
  scope: string | null;
  resourceMetadata: boolean;
}
interface ErrorPlan {
  key: string;
  seconds?: number;
  detail?: string;
  text?: string;
  status?: number;
  command?: string;
}
type ResolverPlan =
  | { k: "d"; c: readonly { executable: string; source: string }[]; n: number }
  | { k: "c"; b: string | null; p: string | null };

const cases: Array<{ readonly name: string; readonly pass: boolean }> = [];

function check(name: string, run: () => void): void {
  const pass = (() => {
    try {
      run();
      return true;
    } catch {
      return false;
    }
  })();
  cases.push({ name, pass });
}

interface DriverCommandShape {
  readonly special?: string;
  readonly argv?: { readonly kind: string; readonly names?: string[]; readonly provider?: string };
  readonly env?: {
    readonly kind: string;
    readonly managed?: Record<string, string>;
    readonly system?: Record<string, string>;
    readonly values?: Record<string, string>;
  };
  readonly timeoutMs?: number;
  readonly closeInput?: boolean;
  readonly acpLogout?: boolean | string;
  readonly pageByOpenBotOn?: string[];
  readonly failureText?: boolean;
}
interface DriverShape {
  readonly env: {
    readonly antigravity: Record<string, string>;
    readonly antigravityLink: Record<string, string>;
    readonly cline: Record<string, string>;
    readonly copilot: Record<string, string>;
    readonly kimiCodeLogin: Record<string, string>;
    readonly mistral: Record<string, string>;
  };
  readonly commands: {
    readonly claudeSignIn: DriverCommandShape;
    readonly claudeCodeSignIn: DriverCommandShape;
    readonly codexKeySignIn: DriverCommandShape;
    readonly copilotCodeSignIn: DriverCommandShape;
    readonly copilotSignOut: DriverCommandShape;
    readonly mistralSignOut: DriverCommandShape;
    readonly antigravityCodeSignIn: DriverCommandShape;
  };
  readonly drivers: Array<{
    readonly id: string;
    readonly cliProvider?: string;
    readonly piProvider?: string;
    readonly signIn: {
      readonly kind: string;
      readonly command?: string;
      readonly special?: string;
      readonly methodId?: string;
    };
    readonly codeSignIn?: {
      readonly kind: string;
      readonly flow?: string;
      readonly command?: string;
      readonly methodId?: string;
    };
    readonly signOut?: string;
    readonly signInFiles?: { readonly kind: string; readonly dir?: string; readonly names?: string[] };
    readonly resolveCli: string;
    readonly authState: { readonly kind: string };
    readonly accounts?: { readonly homeVariable?: string; readonly keyEnvironment?: Record<string, string> };
    readonly catalog?: { readonly features?: string; readonly modelFields?: string; readonly fallback?: string };
    readonly acp?: {
      readonly flavor: string;
      readonly launch: string;
      readonly options?: string;
      readonly statePaths?: string;
    };
  }>;
}

const driverSpecs = call<DriverShape>("driverSpecs", {
  keyOnlyProviders: ["inception", "deepseek", "openrouter"],
  cursorKeyAccountsMinVersion: "2026.10.01",
  codexLoginFile: "auth.json",
  platform: "darwin",
});
const driverSpecsWindows = call<DriverShape>("driverSpecs", {
  keyOnlyProviders: ["inception", "deepseek", "openrouter"],
  cursorKeyAccountsMinVersion: "2026.10.01",
  codexLoginFile: "auth.json",
  platform: "win32",
});

check("driver-specs-env", () => {
  assert.equal(driverSpecs.env.antigravity.WSL_DISTRO_NAME, "OpenBot");
  assert.equal(driverSpecs.env.antigravity.AGY_CLI_DISABLE_AUTO_UPDATE, "true");
  assert.equal(driverSpecs.env.antigravityLink.SSH_CONNECTION, "127.0.0.1 0 127.0.0.1 0");
  assert.equal(driverSpecs.env.kimiCodeLogin.BROWSER, "true");
  assert.equal(driverSpecsWindows.env.kimiCodeLogin.BROWSER, undefined);
  assert.equal(driverSpecs.env.cline.CLINE_NO_AUTO_UPDATE, "1");
  assert.equal(driverSpecs.env.copilot.COPILOT_AUTO_UPDATE, "false");
  assert.equal(driverSpecs.env.mistral.VIBE_ENABLE_TELEMETRY, "false");
});

check("driver-specs-commands", () => {
  const claude = driverSpecs.commands.claudeSignIn;
  assert.equal(claude.timeoutMs, 600_000);
  assert.equal(claude.env?.kind, "cliSource");
  assert.equal(claude.env?.managed?.DISABLE_AUTOUPDATER, "1");
  assert.deepEqual(claude.pageByOpenBotOn, ["win32", "darwin"]);
  assert.equal(claude.failureText, true);
  assert.equal(driverSpecs.commands.claudeCodeSignIn.failureText, undefined);
  assert.equal(driverSpecs.commands.codexKeySignIn.timeoutMs, 60_000);
  assert.equal(driverSpecs.commands.copilotCodeSignIn.closeInput, true);
  assert.equal(driverSpecs.commands.copilotSignOut.acpLogout, true);
  assert.equal(driverSpecs.commands.mistralSignOut.acpLogout, "_auth/signOut");
  assert.equal(driverSpecs.commands.antigravityCodeSignIn.special, "antigravityCodeSignIn");
});

check("driver-specs-drivers", () => {
  assert.deepEqual(
    driverSpecs.drivers.map((driver) => driver.id),
    [
      "pi",
      "inception",
      "deepseek",
      "openrouter",
      "muse",
      "codex",
      "claude",
      "grok",
      "opencode",
      "antigravity",
      "cursor",
      "cline",
      "kimi",
      "devin",
      "copilot",
      "mistral",
      "hermes",
      "acp",
    ],
  );
  const pi = driverSpecs.drivers.find((driver) => driver.id === "pi");
  assert.equal(pi?.piProvider, "pi");
  assert.equal(pi?.signInFiles?.dir, "pi");
  const inception = driverSpecs.drivers.find((driver) => driver.id === "inception");
  assert.equal(inception?.piProvider, "inception");
  assert.equal(inception?.cliProvider, "pi");
  const codex = driverSpecs.drivers.find((driver) => driver.id === "codex");
  assert.equal(codex?.signIn.kind, "browser");
  assert.equal(codex?.accounts?.homeVariable, "CODEX_HOME");
  const antigravity = driverSpecs.drivers.find((driver) => driver.id === "antigravity");
  assert.equal(antigravity?.signIn.kind, "acp-authenticate");
  assert.equal(antigravity?.acp?.launch, "antigravity");
  const cursor = driverSpecs.drivers.find((driver) => driver.id === "cursor");
  assert.equal(cursor?.accounts?.keyEnvironment?.CURSOR_AUTH_TOKEN, "");
});

check("built-in-provider-drivers", () => {
  assert.equal(BUILT_IN_PROVIDER_DRIVERS.length, 18);
  for (const driver of BUILT_IN_PROVIDER_DRIVERS) {
    assert.equal(driver.id, requireProviderDriver(driver.id).id);
    assert.equal(typeof driver.createClient, "function");
    assert.equal(typeof driver.resolveCli, "function");
  }
  const codex = requireProviderDriver("codex");
  assert.equal(codex.signIn.kind, "browser");
  assert.equal(codex.codeSignIn?.kind, "codex-device");
  if (codex.accounts && "homeVariable" in codex.accounts) {
    assert.equal(codex.accounts.homeVariable, "CODEX_HOME");
    assert.equal(typeof codex.accounts.keySignIn?.homeUsesKey, "function");
  }
  const claude = requireProviderDriver("claude");
  assert.equal(claude.signIn.kind, "cli-command");
  const antigravity = requireProviderDriver("antigravity");
  assert.equal(antigravity.signIn.kind, "acp-authenticate");
  assert.equal(antigravity.rechecksFirstSignInFailure, true);
  const kimi = requireProviderDriver("kimi");
  assert.equal(kimi.signIn.kind, "cli-command");
  assert.equal(kimi.signOut?.timeoutMs, 30_000);
  const grok = requireProviderDriver("grok");
  assert.equal(typeof grok.createMediaClient, "function");
  const acp = requireProviderDriver("acp");
  assert.equal(typeof acp.catalog?.modelFields, "function");
});

check("provider-driver-exported-helpers", () => {
  assert.equal(antigravityAppDataDir({ GEMINI_HOME: "/home/u/.gemini" }), "/home/u/.gemini/antigravity-acp");
  const loginFailure = sourceText("error.provider.claudeLoginNotSaved");
  assert.equal(claudeSignInFailure("error: couldn't save your login data"), loginFailure);
  assert.equal(claudeSignInFailure("all good"), null);
  assert.equal(isKeyAccountSupport(undefined), false);
  assert.equal(isKeyAccountSupport({ keyEnvironment: () => ({}) }), true);
  assert.deepEqual(codexVariableOverrides({ OPENAI_BASE_URL: "https://api.example.com/v1/", OPENAI_API_KEY: "k" }), [
    "model_provider=openbot_environment",
    "model_providers.openbot_environment.name=OpenBot",
    "model_providers.openbot_environment.base_url=https://api.example.com/v1",
    "model_providers.openbot_environment.wire_api=responses",
    "model_providers.openbot_environment.env_key=OPENAI_API_KEY",
  ]);
  assert.deepEqual(codexVariableOverrides({ OPENAI_BASE_URL: "ftp://example.com" }), []);
});

check("driver-helper-ops", () => {
  assert.equal(
    call<string | null>("claudeSignInFailure", { output: "Couldn’t save your login", failureText: "FAIL" }),
    "FAIL",
  );
  assert.equal(
    call<string | null>("claudeSignInFailure", { output: "couldn\nt save your login", failureText: "FAIL" }),
    null,
  );
  assert.equal(call<boolean>("isKeyAccountSupport", { hasKey: true }), true);
  assert.equal(call<boolean>("isKeyAccountSupport", { hasKey: false }), false);
  assert.deepEqual(call<Record<string, string>>("opencodeEnv", { source: "managed" }), {
    OPENCODE_DISABLE_AUTOUPDATE: "1",
  });
  assert.deepEqual(call<Record<string, string>>("opencodeEnv", { source: "system" }), {});
  assert.equal(call<string>("joinPath", { base: "/tmp/pt", tail: "antigravity" }), "/tmp/pt/antigravity");
  assert.equal(call<string>("joinPath", { base: "", tail: "auth.json" }), "auth.json");
  assert.deepEqual(call<AntigravityTemp | null>("antigravityTemp", { providerTempDirectory: null }), null);
  assert.deepEqual(
    call<AntigravityTemp | null>("antigravityTemp", { providerTempDirectory: "/tmp/pt", availableDiskBytes: 42 }),
    {
      root: "/tmp/pt/antigravity",
      availableDiskBytes: 42,
    },
  );
  assert.equal(
    call<boolean>("savedKeyAllowed", { accountPresent: false, hasGateway: false, hasGeminiKey: false }),
    true,
  );
  assert.equal(
    call<boolean>("savedKeyAllowed", { accountPresent: true, hasGateway: false, hasGeminiKey: false }),
    false,
  );
  assert.equal(call<boolean>("antigravityUsesSavedKey", { hasApiKey: true, hasAccountEnvironment: false }), true);
  assert.equal(call<boolean>("antigravityUsesSavedKey", { hasApiKey: true, hasAccountEnvironment: true }), false);
  assert.equal(call<boolean>("settingsUnreadable", { readOk: false, missing: false }), true);
  assert.equal(call<boolean>("settingsUnreadable", { readOk: false, missing: true }), false);
  assert.equal(call<boolean>("requireHermesProvider", { methodIds: ["hermes-setup"] }), true);
  assert.equal(call<boolean>("requireHermesProvider", { methodIds: ["hermes-setup", "other"] }), false);
  assert.equal(call<boolean>("requireHermesProvider", { methodIds: [] }), false);
  assert.deepEqual(
    call<Record<string, string>>("kimiLoginEnv", { base: { A: "1" }, isPython: true, pythonEnv: { B: "2" } }),
    {
      A: "1",
      B: "2",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("kimiProcessEnv", {
      isPython: true,
      savedRegionEnv: { S: "1" },
      agentEnvironment: { A: "2" },
    }),
    {
      S: "1",
      A: "2",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("kimiProcessEnv", {
      isPython: false,
      savedRegionEnv: { S: "1" },
      agentEnvironment: { A: "2" },
    }),
    {
      A: "2",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("accountEnvironmentMerge", { agentEnv: { A: "1", B: "2" }, accountEnv: { B: "3" } }),
    {
      A: "1",
      B: "3",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("claudeAgentEnvironment", {
      ttlOneHour: true,
      compactWindow: "120000",
      baseEnv: { A: "1" },
      providerVars: { B: "2" },
      ownKey: "k",
    }),
    {
      ENABLE_PROMPT_CACHING_1H: "1",
      CLAUDE_CODE_AUTO_COMPACT_WINDOW: "120000",
      A: "1",
      B: "2",
      ANTHROPIC_API_KEY: "k",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("claudeProviderVariables", {
      variables: { ANTHROPIC_API_KEY: "k", ANTHROPIC_AUTH_TOKEN: "t" },
      accountUsesKey: true,
    }),
    { ANTHROPIC_API_KEY: "k" },
  );
  assert.equal(
    call<boolean>("claudeFallbackApiKey", { hasAccountEnvironment: false, hasApiKey: true, variables: {} }),
    true,
  );
  assert.equal(
    call<boolean>("claudeFallbackApiKey", {
      hasAccountEnvironment: false,
      hasApiKey: true,
      variables: { ANTHROPIC_API_KEY: "k" },
    }),
    false,
  );
  assert.equal(call<string | null>("claudeSetupDirectory", { hasConfigDir: true, directory: "/x" }), null);
  assert.equal(call<string | null>("claudeSetupDirectory", { hasConfigDir: false, directory: "/x" }), "/x");
  assert.deepEqual(call<Record<string, boolean>>("steeringFields", { model: { steersTurns: true } }), {
    steersTurns: true,
  });
  assert.deepEqual(call<Record<string, boolean>>("steeringFields", { model: {} }), {});
  assert.deepEqual(call<Record<string, string>>("piCacheEnvironment", { ttlIs1h: true }), {
    PI_CACHE_RETENTION: "long",
  });
  assert.deepEqual(call<Record<string, string>>("piCacheEnvironment", { ttlIs1h: false }), {});
  assert.equal(call<boolean>("isLocalModelServer", { host: "localhost", isIp: false, isPublic: false }), true);
  assert.equal(call<boolean>("isLocalModelServer", { host: "8.8.8.8", isIp: true, isPublic: true }), false);
  assert.equal(call<boolean>("opencodeLocalModelFallback", { modelId: "ollama/llama" }), true);
  assert.equal(call<boolean>("opencodeLocalModelFallback", { modelId: "openai/gpt" }), false);
  assert.equal(call<boolean>("opencodeSavedKey", { hasApiKey: true, modelId: "OpenCode-Go/model" }), true);
  assert.equal(call<boolean>("opencodeSavedKey", { hasApiKey: false, modelId: "opencode-go/model" }), false);
  assert.deepEqual(call<Record<string, string>>("keyEnvironment", { template: { A: "{key}", B: "" }, key: "k" }), {
    A: "k",
    B: "",
  });
  assert.deepEqual(
    call<Record<string, string>>("customAgentEnv", { launchPath: "/bin", configEnv: [{ name: "A", value: "1" }] }),
    {
      PATH: "/bin",
      A: "1",
    },
  );
  assert.deepEqual(
    call<Record<string, string>>("customAgentExtraEnv", {
      env: { A: "1", SSL_CERT_DIR: "/d" },
      inherited: { A: "x", B: "2", GIT_CONFIG_COUNT: "1", SSL_CERT_FILE: "/f" },
    }),
    { B: "2", GIT_CONFIG_COUNT: "1" },
  );
  assert.equal(call<boolean>("codexLoginTypeValid", { type: "chatgpt" }), true);
  assert.equal(call<boolean>("codexLoginTypeValid", { type: "apiKey" }), true);
  assert.equal(call<boolean>("codexLoginTypeValid", { type: "other" }), false);
  assert.deepEqual(call<AuthState>("authState", { provider: "codex", email: "a@b", accountType: null }), {
    kind: "chatgpt",
    email: "a@b",
  });
  assert.deepEqual(call<AuthState>("authState", { provider: "muse", email: "a@b", accountType: "other" }), {
    kind: "unknown",
  });
  assert.deepEqual(call<AuthState>("authState", { provider: "acp", email: "a@b", accountType: "acp" }), {
    kind: "acp",
    email: null,
  });
});

check("account-helper-ops", () => {
  assert.equal(
    call<boolean>("ownApiKeyNotice", { accountType: "claude-api-key", expectedType: "claude-api-key" }),
    true,
  );
  assert.equal(call<boolean>("ownApiKeyNotice", { accountType: null, expectedType: "claude-api-key" }), false);
  assert.equal(call<string>("accountStateOf", { value: "connected" }), "connected");
  assert.throws(() => call<string>("accountStateOf", { value: "bogus" }));
  assert.equal(call<string>("setRemoving", { hasKey: false, removing: true }), "add");
  assert.equal(call<string>("setRemoving", { hasKey: true, removing: false }), "delete");
  assert.equal(call<string>("setRemoving", { hasKey: true, removing: true }), "noop");
  assert.deepEqual(
    call<Record<string, string> | null>("poolDecision", { support: true, pools: true, storePool: { inUse: "a" } }),
    {
      inUse: "a",
    },
  );
  assert.equal(
    call<Record<string, string> | null>("poolDecision", { support: false, pools: true, storePool: { inUse: "a" } }),
    null,
  );
  assert.equal(
    call<string | null>("liveVoiceAccount", {
      supportCodex: true,
      accountId: "acc",
      isDefault: false,
      storedExists: true,
    }),
    "acc",
  );
  assert.equal(
    call<string | null>("liveVoiceAccount", {
      supportCodex: true,
      accountId: "acc",
      isDefault: false,
      storedExists: false,
    }),
    null,
  );
  const rows = call<AccountRow[]>("accountRows", {
    label: "Default",
    email: "d@example.com",
    message: null,
    usesApiKey: false,
    removes: "Removes",
    accounts: [
      {
        id: "a1",
        label: "One",
        key: false,
        state: { state: "connected", email: "a@example.com", message: null },
        models: [{ id: "m1" }],
        removing: false,
        usesKey: false,
      },
      {
        id: "a2",
        label: "Two",
        key: false,
        state: { state: "error", email: null, message: "bad" },
        models: null,
        removing: true,
        usesKey: true,
      },
    ],
  });
  assert.equal(rows[0]?.id, "default");
  assert.equal(rows[1]?.id, "a1");
  assert.equal(rows[1]?.email, "a@example.com");
  assert.deepEqual(rows[1]?.models, [{ id: "m1" }]);
  assert.equal(rows[2]?.message, "Removes");
  assert.equal(rows[2]?.usesApiKey, true);
  const skipped = call<AccountRow[]>("accountRows", {
    label: "Default",
    email: null,
    message: null,
    usesApiKey: true,
    removes: "Removes",
    accounts: [{ id: "k1", label: "Key", key: true, state: null, models: null, removing: false, usesKey: true }],
  });
  assert.equal(skipped.length, 1);
  assert.deepEqual(
    call<Record<string, string>>("accountEnvironment", {
      homeVar: "CODEX_HOME",
      home: "/h",
      key: "k",
      ownKey: "o",
      ownKeyVar: "ANTHROPIC_API_KEY",
    }),
    { CODEX_HOME: "/h", ANTHROPIC_API_KEY: "o" },
  );
  assert.deepEqual(
    call<ResetRow[]>("accountUsageResets", {
      provider: "codex",
      accounts: [
        { id: "a1", state: "connected", credits: 3 },
        { id: "a2", state: "error", credits: 2 },
        { id: "a3", state: "connected", credits: null },
      ],
    }),
    [{ provider: "codex", accountId: "a1", available: 3 }],
  );
  assert.deepEqual(
    call<Reading | null>("accountStoreReading", {
      account: { provider: "codex", id: "a1" },
      usage: { limits: [{ primary: { usedPercent: 1 }, secondary: null, extra: true }] },
    }),
    { primary: { usedPercent: 1 }, secondary: null, extra: true, id: "codex", accountId: "a1" },
  );
  assert.equal(
    call<Reading | null>("accountStoreReading", {
      account: { provider: "codex", id: "a1" },
      usage: { limits: [{ primary: null, secondary: null }] },
    }),
    null,
  );
  assert.equal(
    call<boolean>("accountLoginTaken", {
      login: { email: "A@example.com", organization: null },
      own: { email: "a@example.com", organization: null },
      accountId: "a1",
      accounts: [],
    }),
    true,
  );
  assert.equal(
    call<boolean>("accountLoginTaken", {
      login: { email: "a@example.com", organization: "o1" },
      own: null,
      accountId: "a1",
      accounts: [{ id: "a1", state: { email: "a@example.com", organization: "o1" } }],
    }),
    false,
  );
  assert.equal(
    call<boolean>("accountLoginTaken", {
      login: { email: "a@example.com", organization: "o1" },
      own: null,
      accountId: "a1",
      accounts: [{ id: "a2", state: { email: "A@EXAMPLE.COM", organization: "o1" } }],
    }),
    true,
  );
  const patch = call<StatePatch>("accountSetStatePatch", {
    current: { state: "checking", email: "a@b", organization: null, message: null, usesApiKey: false, checkedAt: 5 },
    patch: { state: "connected", usesApiKey: true },
    nowMs: 100,
  });
  assert.deepEqual(patch, {
    state: "connected",
    email: "a@b",
    organization: null,
    message: null,
    usesApiKey: true,
    checkedAt: 100,
    changed: true,
    fromState: "checking",
  });
  assert.deepEqual(
    call<CodeStart>("accountCodeStart", {
      accountId: "a1",
      expiresAt: 55,
      printed: {
        flow: "device",
        userCode: "ABC",
        verificationUrl: "https://x",
        verificationUrlComplete: "https://x/c",
      },
    }),
    {
      accountId: "a1",
      start: {
        kind: "code",
        userCode: "ABC",
        verificationUrl: "https://x",
        verificationUrlComplete: "https://x/c",
        expiresAt: 55,
      },
    },
  );
  assert.deepEqual(call<CodeStart>("accountCodeStart", { accountId: "a1", expiresAt: 9, printed: null }), {
    accountId: "a1",
    start: { kind: "connected" },
  });
  assert.deepEqual(
    call<LoginStatus>("accountCodeSignInStatus", {
      signIns: false,
      code: false,
      ended: { error: null },
      account: true,
      hostEnded: "ended",
    }),
    { result: { error: null } },
  );
  assert.deepEqual(
    call<LoginStatus>("accountCodeSignInStatus", {
      signIns: true,
      code: true,
      ended: null,
      account: true,
      hostEnded: "ended",
    }),
    { result: null },
  );
  assert.equal(call<string | null>("defaultUsageModel", { provider: "codex", defaultModel: "gpt" }), null);
  assert.equal(call<string | null>("defaultUsageModel", { provider: "claude", defaultModel: "sonnet" }), "sonnet");
  assert.equal(call<string>("removalKey", { provider: "codex", accountId: "a1" }), "codex\na1");
  assert.deepEqual(
    call<string[]>("planAccounts", {
      accounts: [
        { id: "a1", usesKey: false, state: "connected" },
        { id: "a2", usesKey: true, state: "connected" },
        { id: "a3", usesKey: false, state: "error" },
      ],
    }),
    ["a1"],
  );
  assert.deepEqual(call<string[]>("setPoolLeftOut", { leftOut: ["default", "a1", "gone"], known: ["default", "a1"] }), [
    "default",
    "a1",
  ]);
  assert.equal(
    call<string | null>("renamePrecheck", { supported: false, isDefault: false, accountExists: true }),
    "error.provider.accountsUnsupported",
  );
  assert.equal(
    call<string | null>("renamePrecheck", { supported: true, isDefault: false, accountExists: false }),
    "error.provider.accountNotFound",
  );
  assert.equal(call<string | null>("renamePrecheck", { supported: true, isDefault: true, accountExists: false }), null);
  assert.equal(
    call<string | null>("setPoolPrecheck", { acp: true, supported: true, enabled: true, pools: true }),
    "error.provider.accountsUnsupported",
  );
  assert.equal(
    call<string | null>("setPoolPrecheck", { acp: false, supported: true, enabled: true, pools: false }),
    "error.provider.accountPoolUnsupported",
  );
  assert.equal(
    call<string | null>("setPoolPrecheck", { acp: false, supported: true, enabled: true, pools: true }),
    null,
  );
  assert.equal(
    call<string | null>("connectPrecheck", {
      supported: true,
      keySupport: false,
      hasCli: true,
      code: true,
      hasCodeSignIn: true,
      codeFlowPaste: true,
      codePiped: false,
      pasteSupported: false,
    }),
    "error.provider.codeLoginUnsupported",
  );
  assert.equal(
    call<string | null>("connectPrecheck", {
      supported: true,
      keySupport: false,
      hasCli: true,
      code: false,
      hasCodeSignIn: false,
      codeFlowPaste: false,
      codePiped: false,
      pasteSupported: false,
    }),
    null,
  );
  assert.equal(
    call<string | null>("connectKeyPrecheck", { keySupport: false, keySignIn: false, keyAccount: false, hasCli: true }),
    "error.provider.accountsUnsupported",
  );
  assert.equal(
    call<string | null>("liveVoicePrecheck", {
      supported: true,
      isNull: false,
      isDefault: false,
      storedExists: false,
      storedUsesKey: false,
    }),
    "error.provider.accountNotFound",
  );
  assert.equal(
    call<string | null>("removePrecheck", { isDefault: true, accountExists: true }),
    "error.provider.accountDefault",
  );
  assert.equal(call<boolean>("resetUsagePrecheck", { accountExists: true, connected: true, hasCli: true }), true);
  assert.equal(call<boolean>("resetUsagePrecheck", { accountExists: true, connected: false, hasCli: true }), false);
});

check("mcp-helper-ops", () => {
  const simple = call<McpChallengeFlags>("mcpChallengeHeader", { status: 401, header: 'Bearer realm="mcp"' });
  assert.deepEqual(simple, { bearer: true, insufficientScope: false, scope: null, resourceMetadata: false });
  const scope = call<McpChallengeFlags>("mcpChallengeHeader", {
    status: 403,
    header: 'Bearer realm="café", error="insufficient_scope", scope="read:ñ write", resource_metadata="https://x"',
  });
  assert.deepEqual(scope, { bearer: true, insufficientScope: true, scope: "read:ñ write", resourceMetadata: true });
  const noScope = call<McpChallengeFlags>("mcpChallengeHeader", {
    status: 403,
    header: 'Bearer error="insufficient_scope"',
  });
  assert.deepEqual(noScope, { bearer: true, insufficientScope: true, scope: null, resourceMetadata: false });
  const noBearer = call<McpChallengeFlags>("mcpChallengeHeader", {
    status: 403,
    header: 'error="insufficient_scope"',
  });
  assert.deepEqual(noBearer, { bearer: false, insufficientScope: false, scope: null, resourceMetadata: false });
  assert.equal(
    call<string | null>("mcpConnectionFailureText", {
      chain: [{ loopbackRefused: true, origin: "https://127.0.0.1:1", code: "ECONNREFUSED" }],
    }),
    "LOCALOFF:https://127.0.0.1:1",
  );
  assert.equal(call<string | null>("mcpConnectionFailureText", { chain: [{ code: "EACCES" }] }), "__BLOCKED__");
  assert.equal(
    call<string | null>("mcpConnectionFailureText", { chain: [{ code: "ERR", untrusted: true }] }),
    "__CERT__",
  );
  assert.equal(
    call<string | null>("mcpConnectionFailureText", { chain: [{ protocolMismatch: true }] }),
    "__INCOMPATIBLE__",
  );
  assert.equal(call<string | null>("mcpConnectionFailureText", { chain: [{ code: "X" }] }), null);
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { isTimeout: true, timeoutSeconds: 30 }), {
    key: "timeout",
    seconds: 30,
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { isUnauthorized: true }), { key: "signIn" });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { isExit: true, downloadFailed: true }), {
    key: "downloadFailed",
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { isExit: true, exitOutput: "boom" }), {
    key: "exitedWithOutput",
    detail: "boom",
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { transport: "stdio", connectionClosed: true }), {
    key: "exited",
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { transport: "http", described: "refused" }), {
    key: "described",
    text: "refused",
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { githubUnreachable: true }), { key: "github" });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { httpStatus: 404 }), { key: "httpStatus", status: 404 });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { transport: "http", isNetworkFailure: true }), {
    key: "networkUnreachable",
  });
  assert.deepEqual(
    call<ErrorPlan>("mcpErrorPlan", { transport: "http", isInitializeUnreadable: true, hasCredential: true }),
    { key: "keyNotAccepted" },
  );
  assert.deepEqual(
    call<ErrorPlan>("mcpErrorPlan", { transport: "http", isInitializeUnreadable: true, hasCredential: false }),
    { key: "incompatible" },
  );
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { message: "spawn ENOENT failed", command: "x" }), {
    key: "commandNotFound",
    command: "x",
  });
  assert.deepEqual(call<ErrorPlan>("mcpErrorPlan", { message: "other", redactedMessage: "safe" }), {
    key: "fallback",
    text: "safe",
  });
  assert.equal(call<string>("mcpHttpStatusMessage", { status: 401, credentialsText: "creds" }), "creds");
  assert.equal(call<string>("mcpHttpStatusMessage", { status: 410, urlText: "gone" }), "gone");
  assert.equal(call<string>("mcpHttpStatusMessage", { status: 500, host: "x", temporaryText: "temp" }), "temp");
  assert.equal(
    call<string>("mcpHttpStatusMessage", { status: 418, host: "x", temporaryText: "temp" }),
    "The server answered 418.",
  );
});

check("cli-resolver-plan", () => {
  assert.deepEqual(
    call<ResolverPlan>("resolverPlan", {
      mode: 3,
      provider: "antigravity",
      systemCandidates: ["/a/cli"],
      bundledProvided: true,
      bundledExecutable: "/b/cli",
      bundledComputed: null,
      configuredPath: "/c/cli",
    }),
    { k: "d", c: [{ executable: "/a/cli", source: "system" }], n: 1 },
  );
  assert.deepEqual(
    call<ResolverPlan>("resolverPlan", {
      mode: 3,
      provider: "antigravity",
      systemCandidates: null,
      bundledProvided: true,
      bundledExecutable: "/b/cli",
      bundledComputed: null,
      configuredPath: null,
    }),
    { k: "d", c: [{ executable: "/b/cli", source: "managed" }], n: 0 },
  );
  assert.deepEqual(
    call<ResolverPlan>("resolverPlan", {
      mode: 0,
      provider: "codex",
      systemCandidates: null,
      bundledProvided: false,
      bundledExecutable: null,
      bundledComputed: "/managed/codex",
      configuredPath: "/env/codex",
    }),
    { k: "c", b: "/managed/codex", p: "/env/codex" },
  );
  assert.deepEqual(
    call<ResolverPlan>("resolverPlan", {
      mode: 2,
      provider: "codex",
      systemCandidates: null,
      bundledProvided: false,
      bundledExecutable: null,
      bundledComputed: "/managed/codex",
      configuredPath: "/env/codex",
    }),
    { k: "c", b: null, p: "/env/codex" },
  );
  assert.deepEqual(
    call<ResolverPlan>("resolverPlan", {
      mode: 1,
      provider: "cursor",
      systemCandidates: ["/cursor"],
      bundledProvided: true,
      bundledExecutable: "/managed/cursor",
      bundledComputed: null,
      configuredPath: "/env/cursor",
    }),
    { k: "c", b: "/managed/cursor", p: null },
  );
});

const failed = cases.filter((entry) => !entry.pass);
const report = { total: cases.length, failed: failed.length, cases };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} provider CLI logic native case(s) differ. See ${join(outDir, "report.json")}`);
}
