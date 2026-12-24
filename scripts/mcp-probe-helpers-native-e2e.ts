import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { Effect } from "effect";
import type { McpSignIn } from "../src/backend/mcp-oauth-provider";
import {
  describeConnectionFailure,
  describeMcpError,
  httpStatus,
  mcpServerHost,
  probeNeed,
  probeSecrets,
  resourceMetadata,
} from "../src/backend/mcp-probe";
import type { UsableMcpServer } from "../src/backend/mcp-provider-shapes";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const { required: native, select } = nativeInlineAdapter("mcp-probe", "openbot_native_mcp_probe_v1");
const text = (request: object) => select("text", request);
const gateway = (op: string, ...a: unknown[]) => bridgeValue({ op: `mcpFlow.${op}`, a });

const config: McpServerConfig = {
  id: "srv-1",
  name: "Test Server",
  transport: "http",
  enabled: true,
  command: "",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory: "",
  url: "https://mcp.example.com/server",
  headers: [
    { key: "Authorization", value: "abc123" },
    { key: "x-api-key", value: "key-1" },
  ],
};
const usableServer: UsableMcpServer = {
  config,
  command: "",
  args: [],
  workingDirectory: "",
  path: null,
  url: config.url,
  authorization: null,
  proxied: false,
};

const fakeSignIn: McpSignIn = {
  provider: {
    get redirectUrl() {
      return undefined;
    },
    get clientMetadata() {
      return { redirect_uris: [] };
    },
    clientInformation: async () => undefined,
    tokens: async () => undefined,
    saveTokens: async () => {},
    redirectToAuthorization: async () => {},
    saveCodeVerifier: async () => {},
    codeVerifier: async () => "",
  },
  begin: () => Effect.succeed(true),
  complete: () => Effect.void,
  abandon: () => {},
  secrets: () => ["s1"],
  registrationFailed: () => false,
  registrationUnsupported: () => false,
  signInServerMissing: () => false,
  otherAddress: () => null,
  registrationStatus: () => null,
  registrationRedirectRefused: () => false,
  signInServerHost: () => null,
  watchRegistration: (fetchFn) => fetchFn,
  cancelled: () => false,
  exchangeFailed: () => false,
};

const httpError = Object.assign(new Error("HTTP 403 from server"), { code: 403 });
const denied = Object.assign(new Error("denied"), { code: "EACCES" });
const notAccepted = sourceText("error.backend.mcpSignInNotAccepted");
const credentials = (status: number) => sourceText("error.backend.mcpServerHttpCredentials", { status });

const probeFailure = {
  cancelled: false,
  cancelledText: "cancelled",
  otherAddressText: null,
  signInServerMissing: false,
  bearerKeyText: "bearer key",
  hasSignIn: true,
  registrationRefusal: false,
  registrationUnsupported: false,
  registrationUnavailableText: "registration unavailable",
  registrationRefusedText: "registration refused",
  accountRefused: false,
  accountRefusedText: "account refused",
  status: 401,
  notAcceptedText: notAccepted,
  exchangeFailed: false,
  isInvalidGrant: false,
  grantRefusedText: "grant refused",
  challenge401BearerKeyOnly: false,
  bearerNoCredential: false,
  described: null,
  fallbackText: "fallback",
};
const accountRefusal = {
  is403: true,
  exchangeFailed: false,
  insufficientScope: false,
  signedIn: true,
  hasAuthorization: false,
  hasCredential: false,
};
const signInChallenge = {
  normalizedOk: true,
  needsHttpsText: "needs https",
  onHostText: "on host",
  requiredText: "required",
};
const registration = {
  unsupported: false,
  status: null,
  redirectRefused: false,
  registrationFailed: false,
  isAccessDenied: false,
  isUnauthorizedClient: false,
  isInvalidClient: false,
  isInvalidClientMetadata: false,
  errorStatus: null,
};
const statusMessage = { host: "mcp.example.com", credentialsText: "credentials", urlText: "url", temporaryText: "later" };

const cases = [
  {
    name: "describe-probe-failure-not-accepted",
    run: () => native.describeProbeFailureNative(probeFailure),
    expected: notAccepted,
  },
  {
    name: "describe-probe-failure-cancelled",
    run: () => native.describeProbeFailureNative({ ...probeFailure, cancelled: true }),
    expected: "cancelled",
  },
  { name: "refuses-signed-in", run: () => native.refusesSignedInAccountNative(accountRefusal), expected: true },
  {
    name: "refuses-signed-in-scope",
    run: () => native.refusesSignedInAccountNative({ ...accountRefusal, insufficientScope: true }),
    expected: false,
  },
  {
    name: "sign-in-challenge-host",
    run: () => native.describeSignInChallengeNative({ ...signInChallenge, place: "host" }),
    expected: "on host",
  },
  {
    name: "https-address",
    run: () => [
      native.httpsAddressNative("http://example.com/path?q=1#frag", "http://fallback.example/x"),
      native.httpsAddressNative("https://example.com/path?q=1#frag", "http://fallback.example/x"),
    ],
    expected: ["https://fallback.example/x", "https://example.com/path"],
  },
  {
    name: "probe-need-key",
    run: () => [
      text({ op: "probeNeed", status: 401, bearer: false, keyOnly: false, hasCredential: false, normalizedOk: true }),
      probeNeed(config, { status: 401, bearer: false, resourceMetadata: false, url: config.url }),
    ],
    expected: ["key", "key"],
  },
  {
    name: "authorization-without-scheme",
    run: () => [
      native.authorizationWithoutSchemeNative(config.headers),
      native.authorizationWithoutSchemeNative([{ key: "Authorization", value: "Bearer abc123" }]),
    ],
    expected: [true, false],
  },
  {
    name: "probe-secrets",
    run: () => [
      native.probeSecretsNative({ authorization: "tok", secrets: ["s1"] }),
      probeSecrets({ ...usableServer, authorization: "tok" }, fakeSignIn),
    ],
    expected: ['["tok","s1"]', ["tok", "s1"]],
  },
  {
    name: "resource-metadata",
    run: () => [
      native.resourceMetadataNative("https://example.com/api/mcp/"),
      resourceMetadata("https://example.com/api/mcp/"),
    ],
    expected: [
      '["/.well-known/oauth-protected-resource/api/mcp","/.well-known/oauth-protected-resource","/.well-known/oauth-authorization-server"]',
      [
        "/.well-known/oauth-protected-resource/api/mcp",
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-authorization-server",
      ],
    ],
  },
  {
    name: "sign-in-metadata",
    run: () => native.signInMetadataNative.document<string[]>("array", "https://example.com/api"),
    expected: [
      "/.well-known/oauth-protected-resource/api",
      "/.well-known/oauth-protected-resource",
      "/.well-known/oauth-authorization-server",
      "/.well-known/openid-configuration",
    ],
  },
  {
    name: "lookup-after-refusal",
    run: () => [native.lookupAfterRefusalNative(true), native.lookupAfterRefusalNative(false)],
    expected: ["this-server-or-origin", "this-server"],
  },
  {
    name: "server-output",
    run: () => native.serverOutputNative({ output: "  short output  ", cut: false, limit: 1000 }),
    expected: "short output",
  },
  {
    name: "mcp-remote-bridge-url",
    run: () =>
      native.mcpRemoteBridgeUrlNative({
        transport: "stdio",
        command: "npx",
        args: ["mcp-remote", "https://example.com/mcp"],
      }),
    expected: "https://example.com/mcp",
  },
  {
    name: "package-download-failure",
    run: () => [
      native.isPackageDownloadFailureNative("npm ERR! ECONNRESET network"),
      native.isPackageDownloadFailureNative("npm ERR! code ECONNRESET network"),
      native.isPackageDownloadFailureNative("npm error code ENOTFOUND\nnpm error syscall getaddrinfo"),
      native.isPackageDownloadFailureNative("npm error code E404"),
      native.isPackageDownloadFailureNative("error: ConnectionRefused downloading package manifest app"),
      native.isPackageDownloadFailureNative("server ready"),
    ],
    expected: [true, true, true, false, true, false],
  },
  {
    name: "describe-connection-failure",
    run: () => [
      text({
        op: "describeConnectionFailure",
        chain: [{ code: "EACCES", loopbackRefused: false, untrusted: false, protocolMismatch: false, origin: "" }],
      }),
      describeConnectionFailure(denied, "https://example.com/mcp"),
    ],
    expected: ["__BLOCKED__", sourceText("error.backend.mcpServerBlocked")],
  },
  {
    name: "github-unreachable",
    run: () =>
      [true, false].map((isStreamable) =>
        native.isGitHubToolServerUnreachableNative(
          [{ isStreamable, message: "github_network_unreachable" }],
          "github_network_unreachable",
        ),
      ),
    expected: [true, false],
  },
  {
    name: "protocol-mismatch",
    run: () =>
      [405, 500].map((streamableCode) =>
        native.isProtocolMismatchNative({ isStreamable: true, streamableCode, name: "Error", code: null }),
      ),
    expected: [true, false],
  },
  {
    name: "registration-refusal",
    run: () =>
      [true, false].map((unsupported) => native.isRegistrationRefusalNative({ ...registration, unsupported })),
    expected: [true, false],
  },
  {
    name: "http-status-message",
    run: () => [503, 401].map((status) => native.httpStatusMessageNative({ ...statusMessage, status })),
    expected: ["later", "credentials"],
  },
  {
    name: "mcp-server-host",
    run: () => [native.mcpServerHostNative("http", config.url), mcpServerHost(config)],
    expected: ["mcp.example.com", "mcp.example.com"],
  },
  {
    name: "http-status",
    run: () => [
      text({ op: "httpStatus", isError: true, code: 403, message: "HTTP 403 from server" }),
      httpStatus(httpError),
    ],
    expected: ["403", 403],
  },
  {
    name: "describe-mcp-error",
    run: () => [
      native.describeMcpErrorNative2({ described: "described", bridgeUrl: null, qualifies: false, bridgeText: "" }),
      describeMcpError(httpError, config),
    ],
    expected: ["described", credentials(403)],
  },
  {
    name: "describe-mcp-error-reasons",
    run: () => {
      const program: McpServerConfig = { ...config, transport: "stdio", command: "myserver", url: "", headers: [] };
      return [
        describeMcpError(new Error("spawn ENOENT failed"), program),
        describeMcpError(new Error("connection reset"), program),
      ];
    },
    expected: ["Command not found: myserver", "connection reset"],
  },
  {
    name: "dropped-servers",
    run: () => {
      const state = gateway("createState");
      const drop = (name: string, reason: string, detail: string, signIn = false) => ({ name, reason, detail, signIn });
      const claim = (provider: string, ...drops: DynamicRecord[]) =>
        gateway("claimDrops", state, provider, "Codex", drops);
      const missing = drop("figma", "command_not_found", "Command not found: /Applications/Figma.app/figma");
      const claimed = [
        claim(
          "codex",
          drop("crm", "failed_in_provider", "The server ended."),
          drop("docs", "unsupported_schema", "search"),
          drop("other", "command_not_found", "npx"),
          drop("mail", "failed_in_provider", "401", true),
          missing,
        ),
        claim("codex", drop("crm", "failed_in_provider", "The server ended."), missing),
        claim("claude", drop("crm", "failed_in_provider", "The server ended."), missing),
      ];
      gateway("dropState", state);
      return claimed.map((entries) =>
        Array.isArray(entries) ? entries.map((entry) => [entry.name, entry.text]) : entries,
      );
    },
    expected: [
      [
        ["crm", "The server ended."],
        [
          "docs",
          "Codex cannot use the MCP server docs, because its tool search has an input format that Codex does not support. Codex agents work without docs. Agents with other providers can still use it.",
        ],
        ["other", 'Codex did not get the MCP server "other". npx'],
        ["mail", null],
        [
          "figma",
          "OpenBot could not start the MCP server figma, because its program is not installed on the computer that runs OpenBot. Install the app that gives figma on that computer, or turn figma off in Marketplace, Apps.",
        ],
      ],
      [],
      [["crm", "The server ended."]],
    ],
  },
  {
    name: "sign-in-states",
    run: () =>
      gateway("signInStates", [
        ["s1", "http", true, true, true],
        ["s2", "stdio", false, false, false],
        ["s3", "http", true, false, true],
        ["s4", "http", false, true, false],
      ]),
    expected: [
      { mcpServerId: "s1", signedIn: false, needsSignIn: true },
      { mcpServerId: "s3", signedIn: true, needsSignIn: false },
      { mcpServerId: "s4", signedIn: false, needsSignIn: false },
    ],
  },
  {
    name: "service-sign-ins",
    run: () => {
      const account = `${config.url}#account-acct`;
      return gateway("serviceSignInsView", "mcp.example.com", [
        ["b", "B", config.url, true, true],
        ["c", "C", config.url, false, true],
        ["d", "D", config.url, true, false],
        ["e", "E", "https://other.example.com/mcp", true, true],
        ["a", "A", account, true, true],
      ]);
    },
    expected: [
      { id: "b", name: null, url: config.url, sourceUrl: config.url },
      { id: "a", name: "A", url: config.url, sourceUrl: `${config.url}#account-acct` },
    ],
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "mcp-probe-helpers-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} mcp-probe-helpers-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
