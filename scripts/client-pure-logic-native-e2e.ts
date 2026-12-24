import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "client-pure-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `clientPureLogic.${op}`, ...payload }))),
  );
}

let cases = 0;
function check(actual: unknown, expected: unknown): void {
  assert.deepEqual(actual, expected);
  cases += 1;
}

check(call("homeEnabledPlugins", { settings: { enabledPlugins: { a: true, b: false, c: true } } }), ["a", "c"]);
check(call("homeEnabledPlugins", { settings: { enabledPlugins: [] } }), []);
check(call("homeEnabledPlugins", { settings: null }), []);
check(
  call("homeSetupPlan", {
    settings: { hooks: { PreToolUse: [] } },
    enabled: ["a", "b"],
    installed: {
      plugins: {
        a: [
          { installPath: "/skip", scope: "project" },
          { installPath: "/ok", scope: "user" },
        ],
        b: { installPath: "/b" },
      },
    },
  }),
  { paths: ["/ok", "/b"], hooks: { PreToolUse: [] } },
);
check(call("homeSetupPlan", { settings: { disableAllHooks: true, hooks: { x: [] } }, enabled: [], installed: {} }), {
  paths: [],
  hooks: null,
});
check(
  call("terminalRefusal", {
    namespace: "openbot",
    name: "routine_no_update",
    content: [{ type: "text", text: '{"status":"quiet"}' }],
  }),
  false,
);
check(
  call("terminalRefusal", {
    namespace: "openbot",
    name: "routine_no_update",
    content: [{ type: "text", text: '{"status":"error"}' }],
  }),
  true,
);
check(
  call("terminalRefusal", {
    namespace: "openbot",
    name: "channel_result",
    content: [{ type: "text", text: '{"accepted":false}' }],
  }),
  true,
);
check(
  call("terminalRefusal", {
    namespace: "openbot",
    name: "channel_result",
    content: [{ type: "text", text: '{"accepted":true}' }],
  }),
  false,
);
check(
  call("terminalRefusal", {
    namespace: "other",
    name: "channel_result",
    content: [{ type: "text", text: '{"accepted":false}' }],
  }),
  false,
);
check(
  call("terminalRefusal", {
    namespace: "openbot",
    name: "channel_result",
    content: [{ type: "text", text: "not json" }],
  }),
  false,
);
check(call("clientLabels", { environment: { A: "1", ANTHROPIC_API_KEY: "k" } }), {
  A: "1",
  ANTHROPIC_API_KEY: "k",
  CLAUDE_AGENT_SDK_CLIENT_APP: "openbot/0.1.0",
  CLAUDE_CODE_ARTIFACT: "0",
  CLAUDE_CODE_ENTRYPOINT: "sdk-ts",
  CLAUDE_CODE_SILENT_TURN_REMINDER: "0",
  CLAUDE_CODE_TODO_REMINDER_MODE: "off",
});
check(call("clientLabels", { environment: {} }), {
  CLAUDE_AGENT_SDK_CLIENT_APP: "openbot/0.1.0",
  CLAUDE_CODE_ARTIFACT: "0",
  CLAUDE_CODE_ENTRYPOINT: "openbot",
  CLAUDE_CODE_SILENT_TURN_REMINDER: "0",
  CLAUDE_CODE_TODO_REMINDER_MODE: "off",
});
check(call("mcpStartupEnvironment", { timeout: null }), { MCP_TIMEOUT: "60000" });
check(call("mcpStartupEnvironment", { timeout: "5000" }), {});
check(call("mcpStartupEnvironment", { timeout: "   " }), { MCP_TIMEOUT: "60000" });
check(call("shortPromptCache", { present: [false, false, false, false] }), {
  CLAUDE_CODE_PROMPT_CACHE_TTL: "5m",
  CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL: "5m",
});
check(call("shortPromptCache", { present: [false, true] }), {});
check(call("fastModeWarning", { reason: "extra_usage_disabled" }), "status.provider.claudeFastModeNeedsUsageCredits");
check(call("fastModeWarning", { reason: "free" }), "status.provider.claudeFastModeNotOnPlan");
check(call("fastModeWarning", { reason: "pending" }), null);
check(call("fastModeWarning", { reason: "something-else" }), "status.provider.claudeFastModeUnavailable");
check(call("turnErrorMessage", { code: "raw", text: "plain" }), { raw: "plain" });
check(call("turnErrorMessage", { code: "externalKey", text: "x" }), {
  key: "error.provider.claudeExternalApiKeyRefused",
  provider: null,
});
check(call("turnErrorMessage", { code: "signInExpired", text: "x" }), {
  key: "error.provider.signInExpired",
  provider: "claude",
});
check(call("turnErrorMessage", { code: "unknown", text: "x" }), null);
check(call("stderrTail", { message: "Claude Code process exited with code 1", text: "  boom  " }), "boom");
check(call("stderrTail", { message: "other error", text: "boom" }), null);
check(call("stderrTail", { message: "Claude Code process terminated by signal 9", text: "   " }), null);
check(
  call("npmWrapperTarget", { text: 'x "%dp0%\\node_modules\\.bin\\claude.exe" %* y' }),
  "%dp0%\\node_modules\\.bin\\claude.exe",
);
check(call("npmWrapperTarget", { text: "no wrapper" }), null);
check(
  call("clearNeedsAuthMarks", {
    marks: { a: { timestamp: 1 }, b: { timestamp: 2 }, c: { other: true } },
    names: ["a", "c"],
  }),
  { write: true, kept: { b: { timestamp: 2 }, c: { other: true } } },
);
check(call("clearNeedsAuthMarks", { marks: { a: { other: true } }, names: ["a"] }), { write: false, kept: null });
check(call("clearNeedsAuthMarks", { marks: [], names: ["a"] }), { write: false, kept: null });
check(
  call("threadFromFragments", {
    threadId: "t",
    fragments: [
      { turnId: "t1", items: [{ id: "a" }], startedAt: 5 },
      { turnId: "t1", items: [{ id: "b" }] },
      { turnId: "t2", items: [{ id: "c" }], status: "failed" },
      { turnId: "t2", items: [{ id: "d" }] },
    ],
  }),
  {
    thread: {
      id: "t",
      turns: [
        { id: "t2", status: "failed", items: [{ id: "c" }, { id: "d" }] },
        { id: "t1", status: "completed", startedAt: 5, items: [{ id: "a" }, { id: "b" }] },
      ],
    },
  },
);
check(call("parseAuthStatus", { stdout: '{"loggedIn":true,"authMethod":"claude.ai"}' }), {
  loggedIn: true,
  authMethod: "claude.ai",
});
check(call("parseAuthStatus", { stdout: "not json" }), null);
check(call("parseAuthStatus", { stdout: '{"loggedIn":"yes"}' }), null);
check(
  call("usageLimitRefusal", {
    message: {
      api_error: "usage_limit_reached",
      api_error_params: { rate_limit_info: { status: "rejected", resetsAt: 1700000000000 } },
    },
  }),
  { resetsAt: 1700000000 },
);
check(
  call("usageLimitRefusal", {
    message: {
      api_error: "usage_limit_reached",
      api_error_params: { rate_limit_info: { status: "rejected", resetsAt: 50 } },
    },
  }),
  {
    resetsAt: 50,
  },
);
check(call("usageLimitRefusal", { message: { api_error: "other" } }), null);
check(call("completedToolInput", { input: { skill: "s", command: "c", file_path: "f", path: "p", other: "x" } }), {
  skill: "s",
  command: "c",
  file_path: "f",
  path: "p",
});
check(call("completedToolInput", { input: null }), {});
check(
  call("failedMcpServers", {
    servers: [
      { name: "a", status: "failed" },
      { name: "b", status: "connected" },
      { name: "", status: "failed" },
      { name: "c", status: "failed" },
    ],
  }),
  ["a", "c"],
);
check(call("failedMcpServers", { servers: null }), []);
check(call("normalizeEffort", { effort: "low" }), "low");
check(call("normalizeEffort", { effort: "max" }), "max");
check(call("normalizeEffort", { effort: "bogus" }), "high");
check(call("normalizeEffort", {}), "high");
check(call("takePrompt", { ids: ["a", "b"], uuid: "c" }), ["a", "b", "c"]);
check(call("takePrompt", { ids: ["a", "b"], uuid: "b" }), ["a", "b"]);
check(
  call("profileStart", {
    signInSettings: { env: { ANTHROPIC_BASE_URL: "https://api.anthropic.com", CLAUDE_CODE_USE_BEDROCK: "1" } },
    cliEnvironment: {},
    variables: ["CLAUDE_CODE_USE_BEDROCK"],
  }),
  { firstPartyApi: false, customApiHost: null },
);
check(
  call("profileStart", {
    signInSettings: { env: { ANTHROPIC_BASE_URL: "https://gateway.example.com:8443/v1" } },
    cliEnvironment: {},
    variables: ["CLAUDE_CODE_USE_BEDROCK"],
  }),
  { firstPartyApi: true, customApiHost: "gateway.example.com" },
);
check(
  call("profileStart", {
    signInSettings: { env: { ANTHROPIC_BASE_URL: null } },
    cliEnvironment: { ANTHROPIC_BASE_URL: "https://cli.example.com", CLAUDE_CODE_USE_VERTEX: "1" },
    variables: ["CLAUDE_CODE_USE_VERTEX"],
  }),
  { firstPartyApi: false, customApiHost: "cli.example.com" },
);
check(
  call("openTurnInput", {
    params: {
      model: "m",
      effort: "high",
      clientUserMessageId: "cid",
      clientTurnId: "tid",
      writeAreas: ["a", "b"],
      input: [{ type: "text", text: "hi" }, { type: "image" }, { type: "text", text: "there" }],
    },
  }),
  {
    writeAreas: ["a", "b"],
    requestedModel: "m",
    requestedEffort: "high",
    clientId: "cid",
    clientTurnId: "tid",
    text: "hi\nthere",
  },
);
check(call("openTurnInput", { params: null }), {
  writeAreas: null,
  requestedModel: null,
  requestedEffort: null,
  clientId: null,
  clientTurnId: null,
  text: "",
});
check(call("openTurnMessage", { threadId: "th", turnId: "tu", text: "hello", context: [], images: [] }), {
  type: "user",
  message: { role: "user", content: "hello" },
  parent_tool_use_id: null,
  uuid: "tu",
  session_id: "th",
});
check(
  call("openTurnMessage", {
    threadId: "th",
    turnId: "tu",
    text: "hello",
    context: ["ctx"],
    images: [{ type: "image", source: { type: "base64", media_type: "image/png", data: "AA==" } }],
  }),
  {
    type: "user",
    message: {
      role: "user",
      content: [
        { type: "text", text: "ctx" },
        { type: "text", text: "hello" },
        { type: "image", source: { type: "base64", media_type: "image/png", data: "AA==" } },
      ],
    },
    parent_tool_use_id: null,
    uuid: "tu",
    session_id: "th",
  },
);

const report = { ok: true, cases };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
