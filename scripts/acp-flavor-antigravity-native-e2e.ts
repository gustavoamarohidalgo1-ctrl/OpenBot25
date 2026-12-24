import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import {
  ANTIGRAVITY_ACP_FLAVOR,
  antigravityGeminiHome,
  geminiSavedKeyLimitFailure,
} from "../src/backend/acp-flavor-antigravity";
import { nativeLibrary } from "../src/backend/native-request";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "acp-flavor-antigravity-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const antigravity = nativeLibrary("acp-flavor-antigravity");
const refusedToolName = (server: string, schemaName: string | null, file: string) =>
  antigravity.answer("refusedToolName", { server, schemaName, file });

const OUT = resolve(import.meta.dirname, "../.openbot-build/acp-flavor-antigravity-native-e2e");

function libraryFile():
  | "openbot_acp_flavor_antigravity.dll"
  | "libopenbot_acp_flavor_antigravity.dylib"
  | "libopenbot_acp_flavor_antigravity.so" {
  if (process.platform === "win32") return "openbot_acp_flavor_antigravity.dll";
  if (process.platform === "darwin") return "libopenbot_acp_flavor_antigravity.dylib";
  return "libopenbot_acp_flavor_antigravity.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

function err(code: number, message: string, data?: unknown): RequestError {
  return new RequestError(code, message, data);
}

const harness = ANTIGRAVITY_ACP_FLAVOR.sdkHarness;
if (!harness) throw new Error("antigravity flavor missing sdkHarness");

const FIXTURE_ROOT = mkdtempSync(join(tmpdir(), "openbot-antigravity-fixture-"));
const FIXTURE_HOME = join(FIXTURE_ROOT, "home");
const FIXTURE_APP_DATA = "appdata";
const SCHEMA_DIR = join(FIXTURE_HOME, FIXTURE_APP_DATA, "mcp", "server1");
mkdirSync(SCHEMA_DIR, { recursive: true });
writeFileSync(join(SCHEMA_DIR, "arraytool.json"), JSON.stringify({ name: "arraytool", parameters: { type: "array" } }));
writeFileSync(
  join(SCHEMA_DIR, "emptytool.json"),
  JSON.stringify({ name: "emptytool", parameters: { type: "object", properties: { count: "" } } }),
);
const LOG_DIR = join(FIXTURE_HOME, FIXTURE_APP_DATA, "log");
mkdirSync(LOG_DIR, { recursive: true });
writeFileSync(
  join(LOG_DIR, "session.log"),
  [
    "Sending user message to conversation sess-1",
    "agent executor error: first failure",
    "Error 500, Message: second failure, Status: INTERNAL",
    "VALIDATION_REQUIRED https:\\/\\/accounts.google.com\\/signin\\/continue?x=1\\u0026y=2.",
    "",
  ].join("\n"),
);
const FIXTURE_ARGV = [`--gemini-dir=${FIXTURE_HOME}`, `--app-data-dir=${FIXTURE_APP_DATA}`];
const SESSION_ID = "123e4567-e89b-42d3-a456-426614174000";

const CASES: readonly DecodeCase[] = [
  {
    name: "account-link-in-text",
    run: () =>
      outcome(() =>
        harness.accountLink?.(
          "open https://accounts.google.com/v3/signin/abc_auth_success_geminiXYZ now",
          [],
          "sess-1",
        ),
      ),
  },
  {
    name: "account-link-trailing-punct",
    run: () =>
      outcome(() =>
        harness.accountLink?.("see https://accounts.google.com/signin/abc_auth_success_geminiXYZ.", [], "sess-1"),
      ),
  },
  {
    name: "account-link-verification-link",
    run: () =>
      outcome(() =>
        harness.accountLink?.(
          "Verification required. Please complete verification in your browser: https://accounts.google.com/signin/continue?flow=1",
          [],
          "sess-1",
        ),
      ),
  },
  {
    name: "account-link-none",
    run: () => outcome(() => harness.accountLink?.("nothing here", [], "sess-1")),
  },
  {
    name: "account-link-from-logs",
    run: () => outcome(() => harness.accountLink?.("Verify your account to continue.", FIXTURE_ARGV, "sess-1")),
  },
  {
    name: "mcp-load-failure-with-reason",
    run: () =>
      outcome(() =>
        harness.mcpLoadFailure(
          "The MCP server 'my-srv' failed to initialize: connection refused. Fix the MCP server now",
        ),
      ),
  },
  {
    name: "mcp-load-failure-no-reason",
    run: () =>
      outcome(() =>
        harness.mcpLoadFailure("⚠ The MCP server 'my-srv' failed to initialize. Fix the MCP server and retry"),
      ),
  },
  {
    name: "mcp-load-failure-pattern2",
    run: () => outcome(() => harness.mcpLoadFailure("MCP load failed for srv2: timeout after 30s")),
  },
  {
    name: "mcp-load-failure-none",
    run: () => outcome(() => harness.mcpLoadFailure("all good")),
  },
  {
    name: "answer-failure-quota-locked",
    run: () => outcome(() => harness.turnFailure("individual quota reached resets in 2 hours because usage is high")),
  },
  {
    name: "answer-failure-network",
    run: () => outcome(() => harness.turnFailure("the connection reset by peer during the call")),
  },
  {
    name: "answer-failure-plain",
    run: () => outcome(() => harness.turnFailure("some plain answer text")),
  },
  {
    name: "answer-failure-verification",
    run: () => outcome(() => harness.turnFailure("Verification Required right now")),
  },
  {
    name: "answer-failure-warning-prefix",
    run: () => outcome(() => harness.turnFailure("\n⚠ RESOURCE_EXHAUSTED happened")),
  },
  {
    name: "fallback-cause-quota",
    run: () => outcome(() => harness.fallbackCause?.("quota exceeded, quota breached today", true)),
  },
  {
    name: "fallback-cause-mcp-load",
    run: () => outcome(() => harness.fallbackCause?.("MCP load failed for srv: quota breached", true)),
  },
  {
    name: "fallback-cause-404",
    run: () => outcome(() => harness.fallbackCause?.("Error 404, Message: missing thing, Status: NOT_FOUND", true)),
  },
  {
    name: "fallback-cause-404-not-reached",
    run: () => outcome(() => harness.fallbackCause?.("Error 404, Message: missing thing, Status: NOT_FOUND", false)),
  },
  {
    name: "quota-locked",
    run: () =>
      outcome(() => harness.quota("Usage Limit Reached\n\nindividual quota reached and resets in 3h of usage")),
  },
  {
    name: "quota-reached",
    run: () => outcome(() => harness.quota("Usage Limit Reached\n\nplain quota detail here")),
  },
  {
    name: "quota-none",
    run: () => outcome(() => harness.quota("nothing")),
  },
  {
    name: "failed-session",
    run: () => outcome(() => harness.failedSession("Antigravity SDK error processing prompt for session abc-123 done")),
  },
  {
    name: "failed-session-none",
    run: () => outcome(() => harness.failedSession("other line")),
  },
  {
    name: "retry-notice",
    run: () => outcome(() => harness.retryNotice?.("⚠ API error (attempt 3): slow down")),
  },
  {
    name: "retry-notice-zero",
    run: () => outcome(() => harness.retryNotice?.("\n⚠ API error (attempt 0): slow down")),
  },
  {
    name: "retry-notice-none",
    run: () => outcome(() => harness.retryNotice?.("all good")),
  },
  {
    name: "turn-failure-request-error",
    run: () =>
      outcome(() =>
        ANTIGRAVITY_ACP_FLAVOR.turnFailure?.(
          err(-32603, "x"),
          "RequestError: Internal error: RESOURCE_EXHAUSTED quota",
          (text) => text,
          () => undefined,
          null,
          null,
          false,
          () => false,
          "Label",
          () => null,
          () => false,
          "",
        ),
      ),
  },
  {
    name: "turn-failure-non-request-error",
    run: () =>
      outcome(() =>
        ANTIGRAVITY_ACP_FLAVOR.turnFailure?.(
          new Error("x"),
          "plain detail",
          (text) => text,
          () => undefined,
          null,
          null,
          false,
          () => false,
          "Label",
          () => null,
          () => false,
          "",
        ),
      ),
  },
  {
    name: "model-refused",
    run: () =>
      outcome(() => ANTIGRAVITY_ACP_FLAVOR.listedModelRefused?.(err(-32602, "  Unknown model ID: gemini-x  "))),
  },
  {
    name: "model-refused-other",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.listedModelRefused?.(err(-32603, "Unknown model ID: gemini-x"))),
  },
  {
    name: "saved-key-rate-limited",
    run: () => outcome(() => geminiSavedKeyLimitFailure("RESOURCE_EXHAUSTED right now", err(-32603, "x"))),
  },
  {
    name: "saved-key-zero-limit",
    run: () => outcome(() => geminiSavedKeyLimitFailure("rate limit: 0 requests allowed", err(-32603, "x"))),
  },
  {
    name: "saved-key-plain-error",
    run: () => outcome(() => geminiSavedKeyLimitFailure("RESOURCE_EXHAUSTED right now", new Error("x"))),
  },
  {
    name: "saved-key-no-error",
    run: () => outcome(() => geminiSavedKeyLimitFailure("RESOURCE_EXHAUSTED right now")),
  },
  {
    name: "gemini-home-from-env",
    run: () => outcome(() => antigravityGeminiHome({ GEMINI_HOME: "  /custom/gemini  " })),
  },
  {
    name: "gemini-home-blank-env",
    run: () => outcome(() => antigravityGeminiHome({ GEMINI_HOME: "   " })),
  },
  {
    name: "gemini-home-missing-env",
    run: () => outcome(() => antigravityGeminiHome({})),
  },
  {
    name: "session-not-found-read",
    run: () =>
      outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionNotFound?.(err(-32603, "Failed to read session s1; detail"), "s1")),
  },
  {
    name: "session-not-found-message",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionNotFound?.(err(-32602, "Session not found: s2"), "s2")),
  },
  {
    name: "session-not-found-details",
    run: () =>
      outcome(() =>
        ANTIGRAVITY_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "Session not found: s3" }), "s3"),
      ),
  },
  {
    name: "session-not-found-uri",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionNotFound?.(err(-32002, "x", { uri: "session s4" }), "s4")),
  },
  {
    name: "failure-cause-refusal",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.failureCause?.("refusal", "", null)),
  },
  {
    name: "failure-cause-other",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.failureCause?.(new Error("x"), "", null)),
  },
  {
    name: "session-files-valid",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionFiles?.(FIXTURE_ARGV, SESSION_ID)),
  },
  {
    name: "session-files-invalid-id",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionFiles?.(FIXTURE_ARGV, "not-a-uuid")),
  },
  {
    name: "session-files-no-flags",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.sessionFiles?.([], SESSION_ID)),
  },
  {
    name: "own-names-missing",
    run: () => outcome(() => ANTIGRAVITY_ACP_FLAVOR.ownMcpServerNames?.("/nonexistent-cwd-xyz", [])),
  },
  {
    name: "refused-tools-named",
    run: () =>
      outcome(() =>
        harness.refusedMcpTools?.(
          'building toolbox: tool "mcp_files_read" advertises an invalid parameter schema',
          [],
          "sess-1",
        ),
      ),
  },
  {
    name: "refused-tools-google-missing-field",
    run: () =>
      outcome(() =>
        harness.refusedMcpTools?.(
          "GenerateContentRequest.tools[0].function_declarations[1].parameters.items: missing field",
          FIXTURE_ARGV,
          "sess-1",
        ),
      ),
  },
  {
    name: "refused-tools-google-empty",
    run: () =>
      outcome(() =>
        harness.refusedMcpTools?.(
          "GenerateContentRequest.tools[0].function_declarations[1].parameters.properties.count: cannot be empty",
          FIXTURE_ARGV,
          "sess-1",
        ),
      ),
  },
  {
    name: "refused-tools-none",
    run: () => outcome(() => harness.refusedMcpTools?.("all fine", FIXTURE_ARGV, "sess-1")),
  },
  {
    name: "logged-failure",
    run: () =>
      outcome(() => harness.loggedFailure?.("Agent execution terminated due to error.", FIXTURE_ARGV, "sess-1")),
  },
  {
    name: "logged-failure-not-terminated",
    run: () => outcome(() => harness.loggedFailure?.("still running", FIXTURE_ARGV, "sess-1")),
  },
  {
    name: "silent-failure",
    run: () => outcome(() => harness.silentFailure?.(FIXTURE_ARGV, "sess-1", 0)),
  },
  {
    name: "silent-failure-unknown-session",
    run: () => outcome(() => harness.silentFailure?.(FIXTURE_ARGV, "sess-unknown", 0)),
  },
];

function portable(value: unknown): unknown {
  const text = JSON.stringify(value ?? null).replaceAll(FIXTURE_ROOT, "<fixture>").replaceAll(homedir(), "<home>");
  return JSON.parse(text);
}

function compare(entry: DecodeCase): void {
  results.push({ name: entry.name, pass: matchesRecord(entry.name, portable(entry.run())) });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ACP_FLAVOR_ANTIGRAVITY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `acp flavor antigravity library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  const accountLink = { op: "accountLink", text: "https://accounts.google.com/signin/x_auth_success_geminiY" };
  const directLink = antigravity(accountLink);
  process.env.OPENBOT_ACP_FLAVOR_ANTIGRAVITY_DISABLED = "1";
  const disabledLink = antigravity(accountLink);
  delete process.env.OPENBOT_ACP_FLAVOR_ANTIGRAVITY_DISABLED;
  results.push({
    name: "direct-native-and-disabled",
    pass: directLink !== undefined && disabledLink === undefined,
  });

  const refusedLog =
    "GenerateContentRequest.tools[0].function_declarations[2].parameters.items: missing field and GenerateContentRequest.tools[0].function_declarations[2].parameters.properties.name: cannot be empty";
  const parsedLog = antigravity.request<{ groups: unknown }>("refusedFieldLog", { log: refusedLog }).groups;
  results.push({
    name: "refused-field-log",
    pass:
      JSON.stringify(parsedLog) ===
      JSON.stringify([
        [
          "0].function_declarations[2",
          [
            { path: ".items", reason: "missing field" },
            { path: ".properties.name", reason: "cannot be empty" },
          ],
        ],
      ]),
  });
  results.push({
    name: "sort-and-tool-name",
    pass:
      JSON.stringify(antigravity.answer("sortFolderNames", { names: ["zeta", "Alpha", "mcp-one"] })) ===
        JSON.stringify(["Alpha", "mcp-one", "zeta"]) &&
      refusedToolName("srv", null, "my-tool.json") === "mcp_srv_my-tool" &&
      refusedToolName("srv", "Named", "my-tool.json") === "mcp_srv_Named",
  });
  const refusedFolder = mkdtempSync(join(tmpdir(), "openbot-refused-"));
  mkdirSync(join(refusedFolder, "mcp", "srv1"), { recursive: true });
  writeFileSync(
    join(refusedFolder, "mcp", "srv1", "tool-one.json"),
    JSON.stringify({ name: "tool_one", parameters: { type: "array", properties: { name: "" } } }),
  );
  const refusedArgv = [`--gemini-dir=${refusedFolder}`, "--app-data-dir=."];
  const refusedTools = ANTIGRAVITY_ACP_FLAVOR.sdkHarness?.refusedMcpTools?.(refusedLog, refusedArgv, "session-1");
  results.push({
    name: "refused-mcp-tools",
    pass:
      JSON.stringify(refusedTools) === JSON.stringify(["mcp_srv1_tool_one"]),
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
