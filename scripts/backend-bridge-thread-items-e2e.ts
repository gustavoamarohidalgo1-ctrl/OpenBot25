import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { isKeyOnlyProvider } from "@openbot/contracts/agent-providers";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { COMPUTER_USE_MCP_SERVER_NAME, DEFAULT_PROVIDER_ACCOUNT_ID } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { classifyFailure } from "@openbot/telemetry";
import {
  type AgentProvider,
  MissingClaudeSessionError,
  MissingPiSessionError,
  reportsMissingClaudeSession,
} from "../src/backend/agent-client";
import { agentKinds, agentTerms } from "../src/backend/agent/agent-catalog";
import { stepLabel } from "../src/backend/agent/step-labels";
import {
  isArchivedThreadError,
  isCodexMissingRollout,
  isCodexRolloutPending,
  isCodexThreadInUse,
  isCodexTurnNotRunning,
  isDynamicToolCall,
  isMissingProviderSessionError,
  isShellCommand,
  isToolItem,
  openBotTool,
  openCodeCompactionFailure,
  refusedSessionFailure,
  reportedError,
  resultParts,
  threadStartFailure,
  toThreadItem,
  toolActivity,
  toolCallName,
  toolEvidence,
  toolFailed,
  toolProgressText,
  toolTraceDetail,
  toolUsage,
} from "../src/backend/agent/thread-items";
import type { CodexFlags, RefusalFields } from "../src/backend/agent/thread-items-native-types";
import type { ModelWindow } from "../src/backend/agent/thread-items-types";
import { BUILTIN_TOOL_CATALOG } from "../src/backend/agent/tool-catalog";
import { AppServerError } from "../src/backend/codex-app-server-error";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { type ThreadItem, getString } from "../src/backend/protocol";
import { bridgeValue } from "../src/backend/rust-backend";

function bridgeThread<T>(op: string, payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}

const isClaudeContextOverflow = (provider: AgentProvider, message: string): boolean => bridgeThread<boolean>("threadItems.claudeContextOverflow", { provider, message, classify: classifyFailure(message) });

function errorShape(error: unknown): DynamicRecord {
  const app = error instanceof AppServerError;
  const code = app && typeof error.code === "number" && Number.isFinite(error.code) ? error.code : null;
  return { isAppServer: app, code, message: error instanceof Error ? error.message : "", dataType: app && isDynamicRecord(error.data) ? getString(error.data, "type") : null, provider: null, errorInfo: null, isError: error instanceof Error, isRequest: error instanceof RequestError, isClaudeMissing: error instanceof MissingClaudeSessionError, isPiMissing: error instanceof MissingPiSessionError, };
}

function codexFlags(error: unknown): CodexFlags {
  return bridgeThread<CodexFlags>("threadItems.codexFlags", { shape: errorShape(error) });
}

const isCodexCompactionRefusal = (error: unknown): boolean => codexFlags(error).compactionRefusal;

const isCodexContextOverflow = (provider: AgentProvider, message: string, errorInfo: string | null): boolean => bridgeThread<boolean>("threadItems.codexContextOverflow", { provider, message,
  errorInfo });

const codexMessageShape = (message: string) => ({ isAppServer: false, code: null, message, dataType: null, provider: null, errorInfo: null, });

const isCodexLiveSearchFallback = (message: string): boolean => bridgeThread<CodexFlags>("threadItems.codexFlags", { shape: codexMessageShape(message) }).liveSearchFallback;

const isNonActionableCodexWarning = (message: string): boolean => bridgeThread<CodexFlags>("threadItems.codexFlags", { shape: codexMessageShape(message) }).warning;

const isPiContextOverflow = (provider: AgentProvider, message: string): boolean => bridgeThread<boolean>("threadItems.piContextOverflow", { provider, message, classify: classifyFailure(message), isKeyOnly: isKeyOnlyProvider(provider) });

const isRejectedAntigravityRequest = (provider: AgentProvider, message: string): boolean => bridgeThread<boolean>("threadItems.antigravityMatch", { provider, message, kind: "invalid" });

const isUnreadableAntigravityHistory = (provider: AgentProvider, message: string): boolean => bridgeThread<boolean>("threadItems.antigravityMatch", { provider, message, kind: "history" });

const mayNotFitWindow = (modelWindow: ModelWindow): boolean => bridgeThread<boolean>("threadItems.mayNotFitWindow", { modelWindow });

const THREAD_CONTEXT = { catalog: BUILTIN_TOOL_CATALOG.map((entry) => ({ name: entry.name, namespace: entry.namespace, tool: entry.tool })), codexKinds: [...agentKinds("codexToolKinds").entries()], claudeKinds: [...agentKinds("claudeToolKinds").entries()], acpKinds: [...agentKinds("acpToolKinds").entries()], resultTextKeys: agentTerms("resultTextKeys"), readingOpenbotTools: agentTerms("readingOpenbotTools"), defaultAccountId: DEFAULT_PROVIDER_ACCOUNT_ID, identifierLimit: INPUT_LIMITS.identifier, recipientsLimit: INPUT_LIMITS.messageRecipients, computerUseName: COMPUTER_USE_MCP_SERVER_NAME, sessionMessages: Object.fromEntries([...agentKinds("sessionMessage")].map(([value, key]) => [value, sourceText(key)])), sessionProviderMessages: Object.fromEntries([...agentKinds("sessionProviderMessage")].map(([value, key]) => [value, sourceText(key, { provider: "{provider}" })])), browserStatus: Object.fromEntries([...agentKinds("browserStatus")].map(([value, key]) => [value, sourceText(key)])), browserAction: Object.fromEntries([...agentKinds("browserAction")].map(([value, key]) => [value, sourceText(key)])), toolProgressTexts: { ...Object.fromEntries([...agentKinds("toolProgress")].map(([value, key]) => [value, sourceText(key)])), resultProgress: sourceText("status.agent.toolResultReviewing"), skillUsing: sourceText("status.agent.skillUsing", { name: "{name}" }), browserActing: sourceText("status.agent.browserActing"), }, };

const messageRecipients = (item: ThreadItem): string[] => bridgeThread<string[]>("threadItems.messageRecipients", { item, context: THREAD_CONTEXT });

const UNKNOWN_MODEL_WINDOW: ModelWindow = { contextWindow: null, localServer: false };

const threadItemsOpenCodeCompactionFailure = (modelWindow: ModelWindow): string => bridgeThread<string>("threadItems.openCodeCompactionFailure", { modelWindow, smallText: sourceText("error.provider.opencodeContextTooSmall"), failedText: sourceText("error.provider.opencodeCompactionFailed") });

function refusalDecision(fields: RefusalFields, modelWindow: ModelWindow): string | null {
  const kind = bridgeThread<string>("threadItems.refusedKindCode", { fields });
  if (kind === "none")
    return null;
  if (kind === "openCodeCompactionFailure")
    return threadItemsOpenCodeCompactionFailure(modelWindow);
  return requireNative(bridgeThread<string | null>("threadItems.refusalMessage", { kind, provider: fields.provider, context: THREAD_CONTEXT }));
}

function refusalFields(provider: AgentProvider, message: string, imageLimitRepeated: boolean): RefusalFields {
  return bridgeThread<RefusalFields>("threadItems.refusedFields", { provider, message, imageLimitRepeated, isKeyOnly: isKeyOnlyProvider(provider), missingClaude: reportsMissingClaudeSession(message), classify: classifyFailure(message), });
}

const refusedSessionFailureDecision = (provider: AgentProvider, message: string, modelWindow: ModelWindow = UNKNOWN_MODEL_WINDOW, imageLimitRepeated = false): string | null => refusalDecision(refusalFields(provider, message, imageLimitRepeated), modelWindow);

type ToolProgressFields = NativeRecord<"ToolProgressFields">;

const toolProgressFields = (item: ThreadItem, completed: boolean): ToolProgressFields => bridgeThread<ToolProgressFields>("threadItems.toolProgressFields", { item, completed, label: stepLabel(item), context: THREAD_CONTEXT });

const out = join(import.meta.dirname, "..", ".openbot-build", "backend-bridge-thread-items-e2e");
mkdirSync(out, { recursive: true });

const cases: string[] = [];
const app = (message: string, code: number) => new AppServerError(message, code);

assert.equal(isNonActionableCodexWarning("Skill descriptions were shortened to fit the prompt"), true);
assert.equal(
  isCodexLiveSearchFallback(
    "Configured value for `web_search_mode` is disallowed by requirements; falling back to required value Live.",
  ),
  true,
);
assert.equal(isArchivedThreadError(app("thread is archived now", -32600)), true);
assert.equal(
  isCodexMissingRollout(app("invalid paginated history lineage for abc: missing source rollout", -32600)),
  true,
);
assert.equal(isCodexRolloutPending(app("thread x is not materialized yet", -32600)), true);
assert.equal(isCodexTurnNotRunning(app("thread not found: abc", -32600)), true);
assert.equal(
  isCodexCompactionRefusal(app("failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact }", -32603)),
  true,
);
assert.equal(isCodexThreadInUse(app("thread already has an active writer", -32600)), true);
assert.equal(isCodexContextOverflow("codex", "context window exceeded", "contextWindowExceeded"), true);
assert.equal(isClaudeContextOverflow("claude", "Prompt is too long"), true);
assert.equal(isPiContextOverflow("pi", "context length exceeded"), true);
cases.push("codex-verdicts");

const refusedSwitch = new Error("429 Rate limit · model not changed");
assert.deepEqual(threadStartFailure(refusedSwitch, "claude"), { compactionRefusal: false, missingSession: false });
assert.deepEqual(threadStartFailure(new MissingClaudeSessionError("sesión"), "claude"), {
  compactionRefusal: false,
  missingSession: true,
});
assert.deepEqual(
  threadStartFailure(
    app("failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact } · 例", -32603),
    "codex",
  ),
  { compactionRefusal: true, missingSession: false },
);
assert.equal(isCodexThreadInUse(app("sesión already has an active writer", -32600)), true);
assert.notEqual(refusedSessionFailure("codex", "例 · text content blocks must be non-empty"), null);
cases.push("provider-errors-with-unicode");

assert.equal(isRejectedAntigravityRequest("antigravity", "Request contains an invalid argument"), true);
assert.equal(isUnreadableAntigravityHistory("antigravity", "contains invalid UTF-8"), true);
assert.equal(isRejectedAntigravityRequest("mistral", "Request contains an invalid argument"), false);
cases.push("antigravity");

assert.equal(mayNotFitWindow({ contextWindow: 1_000, localServer: false }), true);
assert.ok(openCodeCompactionFailure({ contextWindow: 1_000, localServer: false }).length > 0);
assert.equal(
  isDynamicToolCall({ threadId: "t", turnId: "u", callId: "c", namespace: null, tool: "read", arguments: {} }),
  true,
);
assert.deepEqual(toThreadItem({ type: "agentMessage", text: "hi" }), { type: "agentMessage", text: "hi" });
cases.push("tool-item");

assert.equal(isMissingProviderSessionError(new MissingClaudeSessionError("t1"), "claude"), true);
assert.equal(isMissingProviderSessionError(new MissingPiSessionError(), "pi"), true);
assert.equal(isMissingProviderSessionError(app("thread not found: abc", -32600), "codex"), true);
assert.equal(isMissingProviderSessionError(new Error("unrelated failure"), "pi"), false);
cases.push("missing-session");

assert.notEqual(refusedSessionFailure("codex", "text content blocks must be non-empty"), null);
assert.notEqual(refusedSessionFailureDecision("codex", "text content blocks must be non-empty"), null);
assert.equal(refusedSessionFailure("codex", "Conversation ready"), null);
cases.push("refusal");

assert.deepEqual(resultParts({ text: "  hello  ", error: " boom " }, 0), ["boom"]);
assert.equal(reportedError("plain text"), "plain text");
assert.equal(reportedError('{"error":"boom"}'), '{"error":"boom"}');
cases.push("result-text");

const command = { type: "commandExecution", status: "failed", command: "ls", cwd: "/tmp" } as const;
assert.deepEqual(toolUsage(command), { kind: "command", failed: true });
assert.equal(toolFailed(command), true);
assert.equal(toolFailed({ type: "commandExecution", exitCode: "1" }), false);
assert.equal(toolFailed({ type: "commandExecution", exitCode: 1 }), true);
assert.equal(isToolItem({ type: "caféToolCall" }), true);
assert.equal(isToolItem(command), true);
assert.equal(isShellCommand(command), true);
assert.ok((toolEvidence(command)?.length ?? 0) > 0);
assert.equal(toolCallName({ type: "toolCall", name: "mcp__srv__read_file" }), "srv.read_file");
const sendItem = {
  type: "dynamicToolCall",
  namespace: "openbot",
  tool: "send_message",
  arguments: { recipientAgentIds: ["a1", "b2"] },
} as const;
assert.equal(openBotTool(sendItem), "send_message");
assert.deepEqual(messageRecipients(sendItem), []);
assert.deepEqual(toolTraceDetail(sendItem), { command: null, recipientAgentIds: ["a1", "b2"] });
const fullId = "🚀".repeat(INPUT_LIMITS.identifier / 2);
assert.deepEqual(
  toolTraceDetail({ ...sendItem, arguments: { recipientAgentIds: ["🚀-1", fullId, `${fullId}x`] } }).recipientAgentIds,
  ["🚀-1", fullId],
);
const progress = toolProgressFields(sendItem, false);
assert.equal(progress.openBot, "send_message");
assert.equal(progress.isToolItem, true);
assert.notEqual(toolProgressText(sendItem, false), null);
assert.equal(toolActivity(sendItem, false), "delegating");
const browser = { type: "dynamicToolCall", namespace: "openbot_browser", tool: "navigate" } as const;
assert.equal(toolActivity(browser, false), "browsing");
cases.push("tool-helpers");
writeFileSync(join(out, "report.json"), `${JSON.stringify({ ok: true, cases }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: true, cases })}\n`);
