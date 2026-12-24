import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { agentProviderAccount, boundedResultText, isArchivedThreadError, isCodexMissingRollout, isCodexRolloutPending, isCodexThreadInUse, isCodexTurnNotRunning, isMissingProviderSessionError, isToolItem, openBotTool, refusedSessionFailure, toolFailed, toolProgressText, toolTraceDetail, toolUsage } from "../src/backend/agent/thread-items";

import type { AgentProvider } from "../src/backend/agent-client";
import {
  MissingClaudeSessionError,
  MissingPiSessionError,
  reportsMissingClaudeSession,
} from "../src/backend/agent-client";
import { AppServerError } from "../src/backend/codex-app-server-error";

function isMissingClaudeSession(provider: AgentProvider, message: string): boolean {
  return provider === "claude" && reportsMissingClaudeSession(message);
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/thread-items-parity-e2e");

function libraryFile(): "openbot_thread_items.dll" | "libopenbot_thread_items.dylib" | "libopenbot_thread_items.so" {
  if (process.platform === "win32") return "openbot_thread_items.dll";
  if (process.platform === "darwin") return "libopenbot_thread_items.dylib";
  return "libopenbot_thread_items.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, string>> = {
  "plain-error":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "null-error":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "string-error":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "warning-skills":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "warning-features":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "warning-case-differs":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "warning-none":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "live-search-exact":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "live-search-truncated":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "archived-lower":
    '{"archived":true,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "archived-upper":
    '{"archived":true,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "archived-word-tail":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "missing-rollout-pattern":
    '{"archived":false,"missingRollout":true,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "missing-rollout-not-loaded":
    '{"archived":false,"missingRollout":true,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "missing-rollout-wrong-code":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "pending-materialize":
    '{"archived":false,"missingRollout":false,"rolloutPending":true,"turnNotRunning":false,"threadInUse":false}',
  "pending-list-turns":
    '{"archived":false,"missingRollout":false,"rolloutPending":true,"turnNotRunning":false,"threadInUse":false}',
  "pending-other-method":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "pending-wrong-code":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "turn-not-found-start":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":true,"threadInUse":false}',
  "turn-not-found-mid":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "turn-no-active":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":true,"threadInUse":false}',
  "compaction-refusal":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "compaction-wrong-code":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "thread-in-use":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":true}',
  "thread-in-use-wrong-code":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "context-overflow-message":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "context-overflow-upper":
    '{"archived":false,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "archived-non-ascii-gate":
    '{"archived":true,"missingRollout":false,"rolloutPending":false,"turnNotRunning":false,"threadInUse":false}',
  "session-request-error": "false",
  "session-claude-missing": "true",
  "session-claude-error-pi-provider": "false",
  "session-pi-missing-claude": "false",
  "session-pi-missing-codex": "true",
  "session-codex-not-found": "true",
  "session-codex-error-claude-provider": "false",
  "session-grok-excluded": "true",
  "session-opencode-excluded": "true",
  "session-pi-not-found": "false",
  "session-pi-reversed": "false",
  "session-pi-does-not-exist": "false",
  "session-muse-regex": "false",
  "session-string-cause": "false",
  "session-unrelated": "false",
  "session-non-ascii-gate": "false",
  "tool-failed-status": '{"failed":true,"isTool":true,"account":null}',
  "tool-declined-status": '{"failed":true,"isTool":true,"account":null}',
  "tool-exit-nonzero": '{"failed":true,"isTool":true,"account":null}',
  "tool-exit-zero": '{"failed":false,"isTool":true,"account":null}',
  "tool-running": '{"failed":false,"isTool":true,"account":null}',
  "tool-websearch": '{"failed":false,"isTool":true,"account":null}',
  "tool-filechange": '{"failed":false,"isTool":true,"account":null}',
  "tool-agent-message": '{"failed":false,"isTool":false,"account":null}',
  "tool-exit-string": '{"failed":false,"isTool":true,"account":null}',
  "tool-account-custom": '{"failed":false,"isTool":false,"account":"acct-9"}',
  "tool-account-empty": '{"failed":false,"isTool":false,"account":null}',
  "tool-account-default": '{"failed":false,"isTool":false,"account":null}',
  "tool-non-ascii-type-gate": '{"failed":false,"isTool":true,"account":null}',
  "usage-codex-command-failed": '{"kind":"command","failed":true}',
  "usage-codex-web-search": '{"kind":"web_search","failed":false}',
  "usage-agent-message-null": "null",
  "usage-mcp-call": '{"kind":"mcp","server":"srv","tool":"read","failed":false}',
  "usage-mcp-call-empty-server": '{"kind":"mcp","tool":"read","failed":false}',
  "usage-dynamic-namespaced": '{"kind":"mcp","server":"openbot","tool":"send_message","failed":false}',
  "usage-dynamic-plain": '{"kind":"other","failed":false}',
  "usage-toolcall-acp-kind": '{"kind":"command","failed":false}',
  "usage-toolcall-acp-unknown": '{"kind":"other","failed":false}',
  "usage-toolcall-claude-bash": '{"kind":"command","failed":false}',
  "usage-toolcall-claude-read": '{"kind":"file_read","failed":true}',
  "usage-toolcall-mcp-name": '{"kind":"mcp","server":"srv","tool":"read_file","failed":false}',
  "usage-toolcall-mcp-double": '{"kind":"mcp","failed":false}',
  "usage-toolcall-plain-name": '{"kind":"other","failed":false}',
  "usage-acp-bridged-server-tool": '{"kind":"mcp","server":"openbot","tool":"send_message","failed":false}',
  "usage-acp-openbot-tool-call": '{"kind":"command","failed":false}',
  "names-dynamic-send": '{"openBot":"send_message","progress":"Coordinating with another agent…"}',
  "names-toolcall-openbot-mcp": '{"openBot":"send_message","progress":"Coordinating with another agent…"}',
  "names-toolcall-browser-mcp": '{"openBot":null,"progress":"Reading the web page…"}',
  "names-browser-click": '{"openBot":"click","progress":"Clicking on the web page…"}',
  "names-mcp-openbot-server": '{"openBot":"send_message","progress":"Coordinating with another agent…"}',
  "names-mcp-other-server": '{"openBot":null,"progress":"Working through the next tool-assisted step…"}',
  "names-agent-message": '{"openBot":null,"progress":null}',
  "names-bridged-openbot": '{"openBot":null,"progress":"Working through the next tool-assisted step…"}',
  "names-acp-bridged": '{"openBot":"send_message","progress":"Coordinating with another agent…"}',
  "trace-command-only": '{"command":"ls -la","recipientAgentIds":null}',
  "trace-send-recipients": '{"command":null,"recipientAgentIds":["a1","b2"]}',
  "trace-bridged-recipients": '{"command":null,"recipientAgentIds":null}',
  "trace-string-arguments": '{"command":null,"recipientAgentIds":["s1"]}',
  "trace-invalid-json": '{"command":null,"recipientAgentIds":null}',
  "trace-recipient-filtering": '{"command":null,"recipientAgentIds":["ok-1","ok-2"]}',
  "trace-recipient-many":
    '{"command":null,"recipientAgentIds":["agent-0","agent-1","agent-2","agent-3","agent-4","agent-5","agent-6","agent-7","agent-8","agent-9","agent-10","agent-11","agent-12","agent-13","agent-14","agent-15","agent-16","agent-17","agent-18","agent-19","agent-20","agent-21","agent-22","agent-23","agent-24","agent-25","agent-26","agent-27","agent-28","agent-29"]}',
  "trace-non-send-recipients": '{"command":null,"recipientAgentIds":null}',
  "trace-astral-gate": '{"command":null,"recipientAgentIds":["🚀-1"]}',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

interface ParityCase {
  readonly name: string;
  readonly error: unknown;
  readonly message: string;
}

function observe({ error }: ParityCase): object {
  return {
    archived: isArchivedThreadError(error),
    missingRollout: isCodexMissingRollout(error),
    rolloutPending: isCodexRolloutPending(error),
    turnNotRunning: isCodexTurnNotRunning(error),
    threadInUse: isCodexThreadInUse(error),
  };
}

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: outcome(run) === EXPECTED[name] });
}

function app(message: string, code: number, data?: unknown): AppServerError {
  return new AppServerError(message, code, data);
}

const LIVE_SEARCH =
  "Configured value for `web_search_mode` is disallowed by requirements; falling back to required value Live.";

const CASES: readonly ParityCase[] = [
  { name: "plain-error", error: new Error("boom"), message: "boom" },
  { name: "null-error", error: null, message: "" },
  { name: "string-error", error: "boom", message: "boom" },
  { name: "warning-skills", error: app("x", -1), message: "Skill descriptions were shortened to fit the prompt" },
  { name: "warning-features", error: app("x", -1), message: "`[features].multi_agent` is deprecated. Use x" },
  { name: "warning-case-differs", error: app("x", -1), message: "skill descriptions were shortened to fit" },
  { name: "warning-none", error: app("x", -1), message: "All good" },
  { name: "live-search-exact", error: app("x", -1), message: `${LIVE_SEARCH} Details` },
  { name: "live-search-truncated", error: app("x", -1), message: LIVE_SEARCH.slice(0, -1) },
  { name: "archived-lower", error: app("thread is archived now", -32600), message: "thread is archived now" },
  { name: "archived-upper", error: app("IS ARCHIVED", -32600), message: "IS ARCHIVED" },
  { name: "archived-word-tail", error: app("is archivedd", -32600), message: "is archivedd" },
  {
    name: "missing-rollout-pattern",
    error: app("invalid paginated history lineage for abc: missing source rollout", -32600),
    message: "invalid paginated history lineage for abc: missing source rollout",
  },
  {
    name: "missing-rollout-not-loaded",
    error: app("thread not loaded: abc", -32600),
    message: "thread not loaded: abc",
  },
  {
    name: "missing-rollout-wrong-code",
    error: app("thread not loaded: abc", -32601),
    message: "thread not loaded: abc",
  },
  {
    name: "pending-materialize",
    error: app("thread x is not materialized yet", -32600),
    message: "thread x is not materialized yet",
  },
  {
    name: "pending-list-turns",
    error: app("list_turns is not supported yet", -32601),
    message: "list_turns is not supported yet",
  },
  {
    name: "pending-other-method",
    error: app("other is not supported yet", -32601),
    message: "other is not supported yet",
  },
  {
    name: "pending-wrong-code",
    error: app("list_turns is not supported yet", -32600),
    message: "list_turns is not supported yet",
  },
  { name: "turn-not-found-start", error: app("Thread Not Found: abc", -32600), message: "Thread Not Found: abc" },
  {
    name: "turn-not-found-mid",
    error: app("prefix thread not found: abc", -32600),
    message: "prefix thread not found: abc",
  },
  { name: "turn-no-active", error: app("no active turn to interrupt", -32600), message: "no active turn to interrupt" },
  {
    name: "compaction-refusal",
    error: app("failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }", -32603),
    message: "failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }",
  },
  {
    name: "compaction-wrong-code",
    error: app("failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }", -32600),
    message: "failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }",
  },
  {
    name: "thread-in-use",
    error: app("thread already has an active writer", -32600),
    message: "thread already has an active writer",
  },
  {
    name: "thread-in-use-wrong-code",
    error: app("thread already has an active writer", -32603),
    message: "thread already has an active writer",
  },
  {
    name: "context-overflow-message",
    error: app("x", -1),
    message: "I ran out of room in the model's context window",
  },
  { name: "context-overflow-upper", error: app("x", -1), message: "RAN OUT OF ROOM IN THE MODEL'S CONTEXT WINDOW" },
  { name: "archived-non-ascii-gate", error: app("café is archived", -32600), message: "café is archived" },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_THREAD_ITEMS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `thread items library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry.name, () => observe(entry));

  const sessionCases: readonly {
    readonly name: string;
    readonly error: unknown;
    readonly provider: Parameters<typeof isMissingProviderSessionError>[1];
  }[] = [
    { name: "session-request-error", error: new RequestError(-32600, "session not found"), provider: "codex" },
    { name: "session-claude-missing", error: new MissingClaudeSessionError("t1"), provider: "claude" },
    { name: "session-claude-error-pi-provider", error: new MissingClaudeSessionError("t1"), provider: "pi" },
    { name: "session-pi-missing-claude", error: new MissingPiSessionError(), provider: "claude" },
    { name: "session-pi-missing-codex", error: new MissingPiSessionError(), provider: "codex" },
    { name: "session-codex-not-found", error: app("thread not found: abc", -32600), provider: "codex" },
    { name: "session-codex-error-claude-provider", error: app("thread not found: abc", -32600), provider: "claude" },
    { name: "session-grok-excluded", error: new Error("unknown grok session"), provider: "grok" },
    { name: "session-opencode-excluded", error: new Error("session not found"), provider: "opencode" },
    { name: "session-pi-not-found", error: new Error("Session XYZ not found"), provider: "pi" },
    { name: "session-pi-reversed", error: new Error("not found: session xyz"), provider: "pi" },
    { name: "session-pi-does-not-exist", error: new Error("session does not exist"), provider: "pi" },
    { name: "session-muse-regex", error: new Error("unknown session"), provider: "muse" },
    { name: "session-string-cause", error: "session not found", provider: "pi" },
    { name: "session-unrelated", error: new Error("unrelated failure"), provider: "pi" },
    { name: "session-non-ascii-gate", error: new Error("café session not found"), provider: "pi" },
  ];
  for (const entry of sessionCases) {
    compare(entry.name, () => isMissingProviderSessionError(entry.error, entry.provider));
  }

  const toolCases: readonly {
    readonly name: string;
    readonly item: Parameters<typeof toolFailed>[0];
    readonly accountId?: string;
  }[] = [
    { name: "tool-failed-status", item: { type: "dynamicToolCall", status: "failed" } },
    { name: "tool-declined-status", item: { type: "commandExecution", status: "declined" } },
    { name: "tool-exit-nonzero", item: { type: "commandExecution", status: "completed", exitCode: 2 } },
    { name: "tool-exit-zero", item: { type: "commandExecution", status: "completed", exitCode: 0 } },
    { name: "tool-running", item: { type: "dynamicToolCall", status: "running" } },
    { name: "tool-websearch", item: { type: "webSearch" } },
    { name: "tool-filechange", item: { type: "fileChange" } },
    { name: "tool-agent-message", item: { type: "agentMessage", status: "completed" } },
    { name: "tool-exit-string", item: { type: "dynamicToolCall", exitCode: "1" } },
    { name: "tool-account-custom", item: { type: "agentMessage" }, accountId: "acct-9" },
    { name: "tool-account-empty", item: { type: "agentMessage" }, accountId: "" },
    { name: "tool-account-default", item: { type: "agentMessage" }, accountId: "default" },
    { name: "tool-non-ascii-type-gate", item: { type: "caféToolCall" } },
  ];
  for (const entry of toolCases) {
    compare(entry.name, () => ({
      failed: toolFailed(entry.item),
      isTool: isToolItem(entry.item),
      account: agentProviderAccount({ providerAccountId: entry.accountId }),
    }));
  }

  const usageCases: readonly { readonly name: string; readonly item: Parameters<typeof toolUsage>[0] }[] = [
    { name: "usage-codex-command-failed", item: { type: "commandExecution", status: "failed" } },
    { name: "usage-codex-web-search", item: { type: "webSearch", status: "completed" } },
    { name: "usage-agent-message-null", item: { type: "agentMessage", status: "completed" } },
    { name: "usage-mcp-call", item: { type: "mcpToolCall", server: "srv", tool: "read", status: "completed" } },
    { name: "usage-mcp-call-empty-server", item: { type: "mcpToolCall", server: "", tool: "read" } },
    { name: "usage-dynamic-namespaced", item: { type: "dynamicToolCall", namespace: "openbot", tool: "send_message" } },
    { name: "usage-dynamic-plain", item: { type: "dynamicToolCall", tool: "local" } },
    { name: "usage-toolcall-acp-kind", item: { type: "toolCall", toolKind: "execute" } },
    { name: "usage-toolcall-acp-unknown", item: { type: "toolCall", toolKind: "unknown_kind" } },
    { name: "usage-toolcall-claude-bash", item: { type: "toolCall", name: "Bash" } },
    { name: "usage-toolcall-claude-read", item: { type: "toolCall", name: "Read", status: "failed" } },
    { name: "usage-toolcall-mcp-name", item: { type: "toolCall", name: "mcp__srv__read_file" } },
    { name: "usage-toolcall-mcp-double", item: { type: "toolCall", name: "mcp__srv__a__b" } },
    { name: "usage-toolcall-plain-name", item: { type: "toolCall", name: "something" } },
    {
      name: "usage-acp-bridged-server-tool",
      item: {
        type: "toolCall",
        toolKind: "execute",
        name: "Run something",
        arguments: { ServerName: "openbot", ToolName: "send_message" },
      },
    },
    {
      name: "usage-acp-openbot-tool-call",
      item: {
        type: "toolCall",
        toolKind: "execute",
        name: "Run mcp_openbot_tool_call?",
        arguments: { name: "send_message" },
      },
    },
  ];
  for (const entry of usageCases) {
    compare(entry.name, () => toolUsage(entry.item));
  }

  const nameCases: readonly { readonly name: string; readonly item: Parameters<typeof openBotTool>[0] }[] = [
    { name: "names-dynamic-send", item: { type: "dynamicToolCall", namespace: "openbot", tool: "send_message" } },
    { name: "names-toolcall-openbot-mcp", item: { type: "toolCall", name: "mcp__openbot__send_message" } },
    { name: "names-toolcall-browser-mcp", item: { type: "toolCall", name: "mcp__openbot_browser__snapshot" } },
    { name: "names-browser-click", item: { type: "dynamicToolCall", namespace: "openbot_browser", tool: "click" } },
    { name: "names-mcp-openbot-server", item: { type: "mcpToolCall", server: "openbot", tool: "send_message" } },
    { name: "names-mcp-other-server", item: { type: "mcpToolCall", server: "other", tool: "x" } },
    { name: "names-agent-message", item: { type: "agentMessage" } },
    {
      name: "names-bridged-openbot",
      item: { type: "dynamicToolCall", tool: "mcp__openbot__tool_call", arguments: { name: "list_channels" } },
    },
    {
      name: "names-acp-bridged",
      item: {
        type: "toolCall",
        toolKind: "execute",
        name: "Run something",
        arguments: { ServerName: "openbot", ToolName: "send_message" },
      },
    },
  ];
  for (const entry of nameCases) {
    compare(entry.name, () => ({
      openBot: openBotTool(entry.item),
      progress: toolProgressText(entry.item, false),
    }));
  }

  const traceCases: readonly { readonly name: string; readonly item: Parameters<typeof toolTraceDetail>[0] }[] = [
    { name: "trace-command-only", item: { type: "commandExecution", command: "ls -la" } },
    {
      name: "trace-send-recipients",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "send_message",
        arguments: { recipientAgentIds: ["a1", "b2"] },
      },
    },
    {
      name: "trace-bridged-recipients",
      item: {
        type: "dynamicToolCall",
        tool: "mcp__openbot__tool_call",
        arguments: { name: "send_message", arguments: { recipientAgentIds: ["x1"] } },
      },
    },
    {
      name: "trace-string-arguments",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "send_message",
        arguments: JSON.stringify({ recipientAgentIds: ["s1"] }),
      },
    },
    {
      name: "trace-invalid-json",
      item: { type: "dynamicToolCall", namespace: "openbot", tool: "send_message", arguments: "{not json" },
    },
    {
      name: "trace-recipient-filtering",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "send_message",
        arguments: { recipientAgentIds: ["", "ok-1", 42, "x".repeat(300), null, "ok-2"] },
      },
    },
    {
      name: "trace-recipient-many",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "send_message",
        arguments: {
          recipientAgentIds: Array.from({ length: 30 }, (_, index) => `agent-${index}`),
        },
      },
    },
    {
      name: "trace-non-send-recipients",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "list_channels",
        arguments: { recipientAgentIds: ["a1"] },
      },
    },
    {
      name: "trace-astral-gate",
      item: {
        type: "dynamicToolCall",
        namespace: "openbot",
        tool: "send_message",
        arguments: { recipientAgentIds: ["\u{1F680}-1"] },
      },
    },
  ];
  for (const entry of traceCases) {
    compare(entry.name, () => toolTraceDetail(entry.item));
  }

  const missing = "No conversation found with session ID sample";
  for (const provider of ["claude", "antigravity", "codex"] as const) {
    const expected = provider === "claude";
    results.push({
      name: `missing-conversation-${provider}`,
      pass:
        isMissingClaudeSession(provider, missing) === expected &&
        (refusedSessionFailure(provider, missing) !== null) === expected &&
        !isMissingClaudeSession(provider, "Conversation ready"),
    });
  }

  const shell = { type: "commandExecution" };
  const message = { type: "toolCall", name: "Read" };
  const keep = (text: string) => text;
  const pair = "👍".repeat(5000);
  results.push({
    name: "result-text-unicode",
    pass:
      boundedResultText(message, ["\u00a0Canción “sí” e\u0301 👍\ufeff"], keep) === "Canción “sí” e\u0301 👍" &&
      boundedResultText(message, ["ñ".repeat(500)], keep) === "ñ".repeat(500) &&
      boundedResultText(message, [pair], keep) === `${"👍".repeat(249)}…` &&
      boundedResultText(shell, [`${pair}a`], keep) === `…${"👍".repeat(249)}a` &&
      boundedResultText(shell, ["año \ud83d"], keep) === "año \ufffd" &&
      boundedResultText(shell, [" null "], keep) === "null" &&
      boundedResultText(shell, ["  "], keep) === null,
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
