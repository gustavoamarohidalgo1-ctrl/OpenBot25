import { mkdirSync, writeFileSync } from "node:fs";
import { userInfo } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { customConfigSuffix } from "../src/backend/claude-stored-sign-in";
import { nativeInlineAdapter } from "../src/backend/native-request";

const signIn = nativeInlineAdapter("claude-stored-sign-in", "openbot_native_claude_stored_sign_in_v1").required;

const presence = (environment: Record<string, string>) =>
  Object.entries(environment).map(([name, value]): [string, boolean] => [name, Boolean(value)]);

const outDir = join(import.meta.dir, "..", ".openbot-build", "claude-stored-sign-in-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "account-env",
    run: () => signIn.keychainAccountNative("alice_1", "bob"),
    expected: "alice_1",
  },
  {
    name: "account-system",
    run: () => signIn.keychainAccountNative(null, userInfo().username),
    expected: userInfo().username,
  },
  {
    name: "account-invalid-chars",
    run: () => signIn.keychainAccountNative("a b/c", "bob"),
    expected: "claude-code-user",
  },
  {
    name: "account-empty-env",
    run: () => signIn.keychainAccountNative("", userInfo().username),
    expected: userInfo().username,
  },
  {
    name: "override-true",
    run: () => signIn.hasAuthOverride(presence({ ANTHROPIC_API_KEY: "k" })),
    expected: true,
  },
  {
    name: "override-empty",
    run: () => signIn.hasAuthOverride(presence({ ANTHROPIC_API_KEY: "" })),
    expected: false,
  },
  {
    name: "override-other",
    run: () => signIn.hasAuthOverride(presence({ OTHER: "x" })),
    expected: false,
  },
  {
    name: "override-truthy-string",
    run: () => signIn.hasAuthOverride(presence({ USE_LOCAL_OAUTH: "1" })),
    expected: true,
  },
  {
    name: "parts-joined",
    run: () => signIn.credentialPartsNative(["ab", "cd"], 4),
    expected: "abcd",
  },
  {
    name: "parts-null",
    run: () => signIn.credentialPartsNative(["ab", null], 4),
    expected: null,
  },
  {
    name: "parts-length-mismatch",
    run: () => signIn.credentialPartsNative(["ab"], 9),
    expected: null,
  },
  {
    name: "settings-helper",
    run: () => signIn.settingsHasSignIn("helper", []),
    expected: true,
  },
  {
    name: "settings-override",
    run: () => signIn.settingsHasSignIn("", [["CLAUDE_CODE_USE_BEDROCK", true]]),
    expected: true,
  },
  {
    name: "settings-none",
    run: () => signIn.settingsHasSignIn(null, [["HOME", true]]),
    expected: false,
  },
  {
    name: "stored-full",
    run: () => signIn.parseStoredSettingsNative(
        JSON.stringify({
          oauthAccount: { emailAddress: "a@b.c", organizationUuid: "org-1", organizationName: "Org" },
        }),
      ),
    expected: { hasAccount: true, email: "a@b.c", orgId: "org-1", orgName: "Org", credentialManager: false },
  },
  {
    name: "stored-credman",
    run: () => signIn.parseStoredSettingsNative(
        JSON.stringify({
          oauthAccount: { emailAddress: "a@b.c" },
          cachedGrowthBookFeatures: { tengu_windows_credman: true },
        }),
      ),
    expected: { hasAccount: true, email: "a@b.c", orgId: null, orgName: null, credentialManager: true },
  },
  {
    name: "stored-wrong-type",
    run: () => signIn.parseStoredSettingsNative(JSON.stringify({ oauthAccount: { emailAddress: 42 } })),
    expected: { hasAccount: false, email: null, orgId: null, orgName: null, credentialManager: false },
  },
  {
    name: "stored-invalid-json",
    run: () => signIn.parseStoredSettingsNative("{nope"),
    expected: { hasAccount: false, email: null, orgId: null, orgName: null, credentialManager: false },
  },
  {
    name: "stored-missing",
    run: () => signIn.parseStoredSettingsNative(null),
    expected: { hasAccount: false, email: null, orgId: null, orgName: null, credentialManager: false },
  },
  {
    name: "credman-target",
    run: () => signIn.credentialManagerTargetNative("Claude Code-credentials"),
    expected: "Claude Code-credentials/claude-code-user",
  },
  {
    name: "credman-target-suffixed",
    run: () => signIn.credentialManagerTargetNative("Claude Code-credentials-abc123"),
    expected: "Claude Code-credentials-abc123/claude-code-user",
  },
  {
    name: "service-name-plain",
    run: () => signIn.keychainServiceNameNative(null),
    expected: "Claude Code-credentials",
  },
  {
    name: "service-name-suffixed",
    run: () => signIn.keychainServiceNameNative("-abc12345"),
    expected: "Claude Code-credentials-abc12345",
  },
  {
    name: "choice-legacy",
    run: () => signIn.settingsTextChoiceNative("legacy-text", "fallback-text"),
    expected: "legacy-text",
  },
  {
    name: "choice-empty-legacy",
    run: () => signIn.settingsTextChoiceNative("", "fallback-text"),
    expected: "fallback-text",
  },
  {
    name: "choice-missing",
    run: () => signIn.settingsTextChoiceNative(null, null),
    expected: null,
  },
  {
    name: "suffix-custom",
    run: () => customConfigSuffix("/cfg", true),
    expected: "-2e96833a",
  },
  {
    name: "suffix-plain",
    run: () => customConfigSuffix("/cfg", false),
    expected: "",
  },
  {
    name: "part-count-valid",
    run: () => signIn.credentialPartCountValidNative(256),
    expected: true,
  },
  {
    name: "part-count-zero",
    run: () => signIn.credentialPartCountValidNative(0),
    expected: false,
  },
  {
    name: "part-count-over",
    run: () => signIn.credentialPartCountValidNative(257),
    expected: false,
  },
  {
    name: "custom-dir-present",
    run: () => signIn.hasCustomConfigDir(presence({ CLAUDE_CONFIG_DIR: "/cfg" })),
    expected: true,
  },
  {
    name: "custom-dir-absent",
    run: () => signIn.hasCustomConfigDir(presence({})),
    expected: false,
  },
  {
    name: "base-custom",
    run: () => signIn.settingsBasePathNative("/cfg", "/home/u"),
    expected: "/cfg",
  },
  {
    name: "base-home",
    run: () => signIn.settingsBasePathNative(null, "/home/u"),
    expected: "/home/u",
  },
  {
    name: "base-empty-custom",
    run: () => signIn.settingsBasePathNative("", "/home/u"),
    expected: "/home/u",
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
