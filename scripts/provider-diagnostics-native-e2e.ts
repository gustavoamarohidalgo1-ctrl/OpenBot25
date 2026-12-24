import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import {
  createAcpRequestEchoReader,
  isBalanceDiagnostic,
  isContextTooSmallFailure,
  isGeminiLicenseRefusal,
  isIgnoredConfigDiagnostic,
  isImageCountDiagnostic,
  isImageTooLargeDiagnostic,
  isImageTooSmallDiagnostic,
  isMcpSessionClosingDiagnostic,
  isMcpSignInDiagnostic,
  isPlanLimitDiagnostic,
  isRequestBodyLimitDiagnostic,
  isSpentBalanceDiagnostic,
  isUnreadableContentDiagnostic,
  isUsageLimitDiagnostic,
  mcpProviderFailureKind,
  providerResetDelayMs,
} from "../src/backend/agent/provider-diagnostics";
import type { AcpRequestEcho } from "../src/backend/agent/provider-diagnostics-types";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-diagnostics-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  const native = run();
  process.env.OPENBOT_PROVIDER_DIAGNOSTICS_DISABLED = "1";
  let expected: unknown;
  try {
    expected = run();
  } catch {
    expected = native;
  }
  delete process.env.OPENBOT_PROVIDER_DIAGNOSTICS_DISABLED;
  let fallback: unknown;
  process.env.OPENBOT_PROVIDER_DIAGNOSTICS_DISABLED = "1";
  try {
    fallback = run();
  } catch {
    fallback = native;
  }
  delete process.env.OPENBOT_PROVIDER_DIAGNOSTICS_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const messages: readonly string[] = [
  "mcp server started",
  "openbot mcp server",
  "rmcp transport failed",
  "worker quit with fatal: boom",
  "worker quit with join error: x",
  "worker quit with other: x",
  "Auth Required by server",
  "authrequired prompt",
  "authentication required",
  "401 Unauthorized",
  "unauthorised access",
  "not authenticated",
  "not logged in",
  "HTTP 401",
  "HTTP401",
  "status code: 401",
  "status 401",
  "status code 500",
  "HTTP 500",
  "HTTP 503",
  "http 500",
  "session is closing (process scope already reclaimed) now",
  "xsession is closing (process scope already reclaimed)",
  "request timed out",
  "deadline has elapsed",
  "timeout happened",
  "connection refused",
  "ECONNRESET",
  "dns error",
  "service unavailable",
  "bad gateway",
  "gateway timeout",
  "gateway time-out",
  "opentelemetry exporter failed",
  "BatchSpanProcessor.ExporterError raised",
  "openbot telemetry failed",
  "tool_error: execution_failure happened",
  'error executing cascade step: CORTEX_STEP_TYPE_MCP_TOOL: calling "tools/call": Error: boom',
  "error executing cascade step: CORTEX_STEP_TYPE_MCP_TOOL: Error: boom",
  'error executing cascade step:CORTEX_STEP_TYPE_MCP_TOOL:MCP tool call to server "search" timed out',
  "ERROR billing: upstream request failed",
  "error billing: upstream error",
  "Error handling request failed",
  "Error handling requests are fun",
  "Error handling notification dropped",
  "x Error handling request",
  "Codex is ignoring 3 unrecognized configuration settings in your config",
  "Codex is ignoring 1 unrecognized configuration setting",
  "Codex is ignoring 2 unrecognized configuration settingsx",
  "plain boring line",
];

function runReader(lines: readonly string[]): Array<string | AcpRequestEcho> {
  const reader = createAcpRequestEchoReader();
  return lines.map((line) => {
    const echo = reader(line);
    return echo === undefined ? "u" : echo === null ? "n" : echo;
  });
}

compare("echo-basic", () =>
  runReader(["Error handling request {", '  method: "session/prompt",', '  message: "oops"}']),
);
compare("echo-ignored-then-start", () =>
  runReader(['method: "x",', "Error handling notification {", 'method: "m",', 'message: "e"', "}", "trailing plain"]),
);
compare("echo-braces-in-quotes", () =>
  runReader(["Error handling request {", 'method: "a{b}c",', 'message: "} not close",', "}"]),
);
compare("echo-escaped-quotes", () =>
  runReader(["Error handling request {", 'method: "m",', 'message: "say \\"hi\\" now"}']),
);
compare("echo-not-start", () => runReader(["Error handling requests are fun", "plain"]));
compare("echo-unicode-fallback", () => runReader(["Error handling request {", 'method: "café",', 'message: "x"}']));
compare("echo-restart", () =>
  runReader([
    "Error handling request {",
    'method: "first",',
    'message: "one"}',
    "Error handling request {",
    'method: "second",',
    'message: "two"}',
  ]),
);

const messages2: readonly string[] = [
  "I2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "W2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "E2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "x harness stderr: I2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "harness stderr: E2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "ERROR: logging before google.Init: I2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "ERROR: logging before flag.Parse: W2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "random I2026-09-14 10:00:00.123456 123 file.go:99] hello",
  "[2026-09-14T10:00:00Z INFO starting]",
  "INFO hello",
  "[INFO] hello",
  "WARN: hello",
  "WARN hello",
  "(node:1234) Warning: something broke",
  "(node:1234) [DEP0001] DeprecationWarning: x",
  "(node:1234) Warning: x",
  "(Use `node --trace-warnings ...` to show where the warning was created)",
  "(Use `node --trace-warnings ...` to show where the warning was created)\n",
  "Warning: low disk",
  "warning: lower case",
  "nothing to compact (session too small)",
  "  Already Compacted  ",
  "nothing to compact (session too big)",
  "cannot be reduced further without losing the latest exchange",
  "nothing to compact yet",
  "exceed_context_size_error",
  "insufficient quota",
  "insufficient_quota",
  "insufficient credits remaining",
  "your quota is exhausted",
  "credits depleted",
  "billing hard limit has been reached",
  "hit your daily limit",
  "hit your session usage limit",
  "reached your weekly spend limit",
  "reached your weekly requests limit",
  "session limit reached",
  "weekly usage limit resets soon",
  "GoUsageLimitError",
  "usage limit reached for 3 hours",
  "daily limit exhausted",
  "subscription:free-usage-exhausted",
  "individual quota reached, resets in 40 seconds",
  "third-party quota reached and resets in 5 minutes",
  "balance is low, try again at midnight",
  "credit balance exhausted",
  "workspace is out of credits",
  "image is too small to process",
  "image height must be at least 256 px",
  "must be larger than factor 2",
  "image length and width do not meet the model restrictions",
  "image is big. too small",
  "image exceeds the maximum allowed size",
  "image exceed max dimensions",
  "image is too large",
  "Unable to process input image",
  "Unable to process input: the file or media data is empty, corrupted, or malformed",
  "you do not have a valid license",
  "you don't have a valid license",
  "at most 4 images may be provided",
  "too many images in this request",
  "10 images exceed the maximum of 5",
  "10 images exceed the maximum of 5MB",
  "request has more images than the limit of 4",
  "at most 4 images per minute",
  "a maximum of 2 images per day",
  "maximum of 3 images allowed",
  "request body exceeds 1048576 bytes",
  "message size exceeds 10 MB limit",
  "payload too large",
  "HTTP 413",
  "status code 413",
  "status 413",
  "request body exceeds ten bytes",
  "failed to load workspace requirements",
  "failed to reload workspace requirements",
  "failed to load workspace setting",
  "[unsupported_content_type] received",
  "this is not a multimodal model",
  'content part type "audio" is not supported',
  "model does not support media type",
  "image_url is only supported by certain models",
  "that support image input",
  'content.type is invalid, allowed values: ["text"]',
  "content.type is invalid, allowed values: [text]",
  "Invalid image or video input",
  "this model supports text-only output",
  "plain boring line again",
];

const resetMessages: readonly string[] = [
  "resets in 2 hours",
  "reset after 1 day, 2 hours and 30 minutes",
  "resets in 90 seconds",
  "quotaResetDelay:1h30m",
  "retryDelay:45s",
  "quotaResetDelay:0h",
  "resets in 1.5 hours",
  "no reset here",
  "resets in 2 hrs",
  "resets in 3 days",
  "resets in ten minutes",
  "limit resets in 5m",
];

for (const [index, message] of resetMessages.entries()) {
  compare(`reset-${index}`, () => providerResetDelayMs(message));
}

delete process.env.OPENBOT_PROVIDER_DIAGNOSTICS_DISABLED;

const CLASSIFIED: readonly string[] = [
  "kind:failed subsystem",
  "kind:failed",
  "kind:failed subsystem",
  "kind:failed subsystem",
  "kind:failed subsystem",
  "kind:failed",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:failed",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:sign_in signIn",
  "kind:unavailable",
  "kind:unavailable",
  "kind:unavailable",
  "kind:failed",
  "kind:failed sessionClosing",
  "kind:failed",
  "kind:timeout",
  "kind:timeout",
  "kind:failed",
  "kind:unreachable",
  "kind:unreachable",
  "kind:unreachable",
  "kind:unavailable",
  "kind:unavailable",
  "kind:unavailable",
  "kind:unavailable",
  "kind:failed telemetry",
  "kind:failed telemetry",
  "kind:failed",
  "kind:failed toolCall",
  "kind:failed toolCall",
  "kind:failed toolCall",
  "kind:timeout subsystem toolCall",
  "kind:failed usageRead",
  "kind:failed",
  "acpHandler kind:failed",
  "kind:failed",
  "acpHandler kind:failed",
  "kind:failed",
  "ignoredConfig kind:failed",
  "ignoredConfig kind:failed",
  "kind:failed",
  "kind:failed",
];

const CLASSIFIED_2: readonly string[] = [
  "",
  "",
  "",
  "",
  "",
  "",
  "",
  "",
  "rustLogBelowError",
  "rustLogBelowError",
  "",
  "",
  "rustLogBelowError",
  "nodeWarning",
  "nodeWarning",
  "nodeWarning",
  "nodeWarning",
  "",
  "piWarning",
  "",
  "contextTooSmall piNoOp",
  "piNoOp",
  "",
  "contextTooSmall",
  "contextTooSmall",
  "contextTooSmall",
  "balance spentBalance usageLimit",
  "usageLimit",
  "balance spentBalance usageLimit",
  "balance spentBalance usageLimit",
  "balance spentBalance usageLimit",
  "balance spentBalance usageLimit",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "",
  "",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "planLimit usageLimit",
  "balance planLimit usageLimit",
  "balance planLimit usageLimit",
  "balance spentBalance",
  "balance spentBalance usageLimit",
  "balance spentBalance workspaceCredits",
  "imageTooSmall",
  "imageTooSmall",
  "imageTooSmall",
  "imageTooSmall",
  "",
  "imageTooLarge",
  "imageTooLarge",
  "",
  "imageUnreadable",
  "imageUnreadable",
  "geminiLicenseRefused",
  "geminiLicenseRefused",
  "imageCount",
  "imageCount",
  "imageCount",
  "",
  "imageCount",
  "",
  "",
  "imageCount",
  "requestBodyLimit",
  "requestBodyLimit",
  "requestBodyLimit",
  "requestBodyLimit",
  "requestBodyLimit",
  "requestBodyLimit",
  "",
  "codexAccountSettings",
  "codexAccountSettings",
  "",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "unreadableContent",
  "",
];

function shown(op: "classify" | "classify2", message: string): string {
  const flags = bridgeValue({ op: `providerDiagnostics.${op}`, message });
  assert.ok(isDynamicRecord(flags), "classification shape");
  return Object.entries(flags)
    .flatMap(([name, value]) => (value === true ? [name] : typeof value === "string" ? [`${name}:${value}`] : []))
    .sort()
    .join(" ");
}

function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

assert.equal(messages.length, CLASSIFIED.length);
assert.equal(messages2.length, CLASSIFIED_2.length);
for (const [index, message] of messages.entries()) {
  const expected = CLASSIFIED[index] ?? "";
  const flags = expected.split(" ");
  check(`classify-${index}`, shown("classify", message), expected);
  check(
    `classify-product-${index}`,
    {
      signIn: isMcpSignInDiagnostic(message),
      sessionClosing: isMcpSessionClosingDiagnostic(message),
      kind: `kind:${mcpProviderFailureKind(message)}`,
      ignoredConfig: isIgnoredConfigDiagnostic(message),
    },
    {
      signIn: flags.includes("signIn"),
      sessionClosing: flags.includes("sessionClosing"),
      kind: flags.find((flag) => flag.startsWith("kind:")),
      ignoredConfig: flags.includes("ignoredConfig"),
    },
  );
}
for (const [index, message] of messages2.entries()) {
  const expected = CLASSIFIED_2[index] ?? "";
  const flags = expected.split(" ");
  check(`classify2-${index}`, shown("classify2", message), expected);
  const product = {
    contextTooSmall: isContextTooSmallFailure(message),
    usageLimit: isUsageLimitDiagnostic(message),
    planLimit: isPlanLimitDiagnostic(message),
    balance: isBalanceDiagnostic(message),
    spentBalance: isSpentBalanceDiagnostic(message),
    imageTooSmall: isImageTooSmallDiagnostic(message),
    imageTooLarge: isImageTooLargeDiagnostic(message),
    geminiLicenseRefused: isGeminiLicenseRefusal("antigravity", message),
    imageCount: isImageCountDiagnostic(message),
    requestBodyLimit: isRequestBodyLimitDiagnostic(message),
    unreadableContent: isUnreadableContentDiagnostic(message),
  };
  for (const [name, value] of Object.entries(product)) {
    if (value !== flags.includes(name)) check(`classify2-product-${index}-${name}`, value, flags.includes(name));
  }
  check(`classify2-product-${index}`, product.geminiLicenseRefused, flags.includes("geminiLicenseRefused"));
}
check("gemini-other-provider", isGeminiLicenseRefusal("codex", "you do not have a valid license"), false);

for (const [message, expected] of [
  ["You've hit your 5-hour limit · resets 7:50pm", true],
  ["You've hit your 12-hour limit", true],
  ["You've hit your -hour limit", false],
  ["You've hit your 5-hour rate limit", false],
] as const) {
  check(message, isPlanLimitDiagnostic(message), expected);
}

check("classify-accented-text", shown("classify", "café mcp").split(" ").includes("subsystem"), true);
check(
  "reset-stamp",
  bridgeValue({
    op: "providerDiagnostics.resetDelay",
    message: "quotaResetTimeStamp:2030-01-01T00:00:00.000Z",
    nowMs: 0,
  }),
  Date.parse("2030-01-01T00:00:00.000Z"),
);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} provider-diagnostics case(s) differ. See ${join(outDir, "report.json")}`);
}
