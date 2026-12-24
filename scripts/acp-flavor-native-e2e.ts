import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { type PromptResponse, RequestError } from "@agentclientprotocol/sdk";
import { sourceText } from "@openbot/i18n/source";
import {
  type AcpFlavor,
  CLINE_ACP_FLAVOR,
  COPILOT_ACP_FLAVOR,
  CURSOR_ACP_FLAVOR,
  customAgentFlavor,
  DEVIN_ACP_FLAVOR,
  GROK_ACP_FLAVOR,
  HERMES_ACP_FLAVOR,
  KIMI_ACP_FLAVOR,
  MISTRAL_ACP_FLAVOR,
  shownFailureDetail,
} from "../src/backend/acp-flavor";

const OUT = resolve(import.meta.dirname, "../.openbot-build/acp-flavor-native-e2e");

function libraryFile(): "openbot_acp_flavor.dll" | "libopenbot_acp_flavor.dylib" | "libopenbot_acp_flavor.so" {
  if (process.platform === "win32") return "openbot_acp_flavor.dll";
  if (process.platform === "darwin") return "libopenbot_acp_flavor.dylib";
  return "libopenbot_acp_flavor.so";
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

function turnFailure(flavor: AcpFlavor, error: unknown, detail: string, answer: string): string {
  return (
    flavor.turnFailure?.(
      error,
      detail,
      (text) => text,
      () => undefined,
      null,
      null,
      false,
      () => false,
      "Label",
      () => null,
      () => false,
      answer,
    ) ?? "NO_FLAVOR"
  );
}

const CASES: readonly DecodeCase[] = [
  {
    name: "cline-not-found-hit",
    run: () =>
      outcome(() => CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "session not found: s1" }), "s1")),
  },
  {
    name: "cline-not-found-miss",
    run: () => outcome(() => CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "other" }), "s1")),
  },
  {
    name: "cline-not-found-other-code",
    run: () => outcome(() => CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32600, "x"), "s1")),
  },
  {
    name: "cursor-not-found",
    run: () =>
      outcome(() => CURSOR_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { message: 'Session "s9" not found' }), "s9")),
  },
  {
    name: "cursor-signin",
    run: () =>
      outcome(() =>
        CURSOR_ACP_FLAVOR.signInUnusable?.(err(-32603, "x", { message: "Failed to initialize session services" })),
      ),
  },
  {
    name: "cursor-turn-failure-stream",
    run: () =>
      outcome(() =>
        turnFailure(CURSOR_ACP_FLAVOR, err(-32603, "RetriableError: [unavailable] boom"), "detail-text", ""),
      ),
  },
  {
    name: "cursor-turn-failure-plain",
    run: () => outcome(() => turnFailure(CURSOR_ACP_FLAVOR, new Error("plain"), "detail-text", "")),
  },
  {
    name: "cursor-failure-cause",
    run: () => outcome(() => CURSOR_ACP_FLAVOR.failureCause?.(err(-32603, "RetriableError: [aborted] x"), "", null)),
  },
  {
    name: "kimi-not-found-by-session-id-field",
    run: () => outcome(() => KIMI_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { sessionId: "s7" }), "s7")),
  },
  {
    name: "kimi-not-found-by-session-id-text",
    run: () =>
      outcome(() => KIMI_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { session_id: "Session not found" }), "zzz")),
  },
  {
    name: "kimi-model-unsaved",
    run: () =>
      outcome(() =>
        KIMI_ACP_FLAVOR.modelSetUnsaved?.(err(-32603, "x", { details: "cannot write config.toml please" })),
      ),
  },
  {
    name: "kimi-stale",
    run: () => outcome(() => KIMI_ACP_FLAVOR.staleSession?.(err(-32600, "x", { code: "session.stale" }))),
  },
  {
    name: "kimi-unknown-restore",
    run: () =>
      outcome(() =>
        KIMI_ACP_FLAVOR.restoreFailure?.(err(-32602, "Unknown sessionId abc", { sessionId: "s1" }), "load"),
      ),
  },
  {
    name: "devin-not-found",
    run: () =>
      outcome(() =>
        DEVIN_ACP_FLAVOR.sessionNotFound?.(err(-32016, "x", { "cognition.ai/errorKind": "session_not_found" }), "s1"),
      ),
  },
  {
    name: "mistral-not-found",
    run: () => outcome(() => MISTRAL_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { session_id: "s3" }), "s3")),
  },
  {
    name: "mistral-config-unsaved",
    run: () => outcome(() => MISTRAL_ACP_FLAVOR.configSetUnsaved?.(err(-32602, "cannot write config file now"))),
  },
  {
    name: "copilot-reply-error",
    run: () =>
      outcome(() =>
        COPILOT_ACP_FLAVOR.replyEvent?.("github.com/copilot/sessionEvent", {
          sessionId: "s1",
          type: "session.error",
          data: { message: "boom" },
        }),
      ),
  },
  {
    name: "copilot-reply-retry-info",
    run: () =>
      outcome(() =>
        COPILOT_ACP_FLAVOR.replyEvent?.("_github.com/copilot/sessionEvent", {
          sessionId: "s1",
          type: "session.info",
          data: { message: "retrying", infoType: "model_retry" },
        }),
      ),
  },
  {
    name: "copilot-reply-agent-id-skipped",
    run: () =>
      outcome(() =>
        COPILOT_ACP_FLAVOR.replyEvent?.("github.com/copilot/sessionEvent", {
          sessionId: "s1",
          type: "session.error",
          data: { message: "boom" },
          agentId: "sub",
        }),
      ),
  },
  {
    name: "copilot-turn-failure-quota",
    run: () => outcome(() => turnFailure(COPILOT_ACP_FLAVOR, new Error("x"), "Add a payment method to continue.", "")),
  },
  {
    name: "copilot-turn-failure-thinking",
    run: () =>
      outcome(() =>
        turnFailure(COPILOT_ACP_FLAVOR, new Error("x"), '"thinking.type.enabled" is not supported for this model', ""),
      ),
  },
  {
    name: "copilot-failure-cause",
    run: () =>
      outcome(() =>
        COPILOT_ACP_FLAVOR.failureCause?.(new Error("you have exceeded your monthly quota today"), "", null),
      ),
  },
  {
    name: "copilot-signin-unusable",
    run: () =>
      outcome(() => COPILOT_ACP_FLAVOR.signInUnusable?.(err(-32603, "not authorized to use this Copilot feature"))),
  },
  {
    name: "grok-mcp-failure-detail",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.mcpServerFailure?.("x.ai/mcp/server_status", {
          status: "unavailable",
          reason: "handshake_failed",
          sessionId: "s1",
          name: "srv",
          detail: "  connection refused  ",
        }),
      ),
  },
  {
    name: "grok-mcp-failure-no-detail",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.mcpServerFailure?.("x.ai/mcp/server_status", {
          status: "unavailable",
          reason: "handshake_failed",
          sessionId: "s1",
          name: "srv",
          detail: "   ",
        }),
      ),
  },
  {
    name: "grok-retry-notice-http",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.retryNotice?.("_x.ai/session_notification", {
          sessionId: "s1",
          update: { sessionUpdate: "retry_state", type: "retrying", error_type: "http", attempt: 2, max_retries: 5 },
        }),
      ),
  },
  {
    name: "grok-retry-notice-api",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.retryNotice?.("x.ai/session_notification", {
          sessionId: "s1",
          update: { sessionUpdate: "retry_state", type: "retrying", error_type: "api", attempt: 1, max_retries: 3 },
        }),
      ),
  },
  {
    name: "grok-retry-notice-unknown-type",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.retryNotice?.("x.ai/session_notification", {
          sessionId: "s1",
          update: { sessionUpdate: "retry_state", type: "retrying", error_type: "weird", attempt: 1, max_retries: 3 },
        }),
      ),
  },
  {
    name: "grok-compaction-running",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.compactionNotice?.("x.ai/session_notification", {
          sessionId: "s1",
          update: { sessionUpdate: "auto_compact_started" },
        }),
      ),
  },
  {
    name: "grok-compaction-cancelled",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.compactionNotice?.("x.ai/session_notification", {
          sessionId: "s1",
          update: { sessionUpdate: "auto_compact_cancelled" },
        }),
      ),
  },
  {
    name: "grok-turn-failure-non-sdk",
    run: () => outcome(() => turnFailure(GROK_ACP_FLAVOR, new Error("x"), "some detail", "")),
  },
  {
    name: "grok-plan-reply-approved",
    run: () =>
      outcome(() => GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], { q: ["Approve plan"] })),
  },
  {
    name: "grok-plan-reply-changes",
    run: () =>
      outcome(() =>
        GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], { q: ["Please change step 2"] }),
      ),
  },
  {
    name: "grok-plan-reply-missing",
    run: () => outcome(() => GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], {})),
  },
  {
    name: "vibe-retry-connection",
    run: () =>
      outcome(() => MISTRAL_ACP_FLAVOR.retryNotice?.("session/retrying", { sessionId: "s1", category: "connection" })),
  },
  {
    name: "vibe-retry-other-category",
    run: () =>
      outcome(() => MISTRAL_ACP_FLAVOR.retryNotice?.("_session/retrying", { sessionId: "s1", category: "busy" })),
  },
  {
    name: "hermes-gateway-lost",
    run: () =>
      outcome(() =>
        HERMES_ACP_FLAVOR.lostServerUntilRestart?.(err(-32603, "x", { details: "Gateway disconnected now" })),
      ),
  },
  {
    name: "hermes-gateway-boundary",
    run: () =>
      outcome(() =>
        HERMES_ACP_FLAVOR.lostServerUntilRestart?.(err(-32603, "x", { details: "Gateway disconnectedness" })),
      ),
  },
  {
    name: "hermes-refusal",
    run: () => outcome(() => HERMES_ACP_FLAVOR.refusesUntilRestart?.(err(-32603, "x", { details: "invalid_params" }))),
  },
  {
    name: "hermes-busy",
    run: () => outcome(() => HERMES_ACP_FLAVOR.sessionBusy?.(err(-32603, "x", { details: "session_busy" }))),
  },
  {
    name: "hermes-revision-conflict",
    run: () => outcome(() => HERMES_ACP_FLAVOR.configConflict?.(err(-32603, "x", { details: "revision_conflict" }))),
  },
  {
    name: "hermes-model-unresolved",
    run: () =>
      outcome(() => HERMES_ACP_FLAVOR.listedModelRefused?.(err(-32603, "x", { details: "model_resolution_failed" }))),
  },
  {
    name: "hermes-not-found",
    run: () => outcome(() => HERMES_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "not_found" }), "s1")),
  },
  {
    name: "hermes-turn-failure-admitted",
    run: () =>
      outcome(() =>
        turnFailure(
          HERMES_ACP_FLAVOR,
          err(-32603, "x", { details: "admitted_turn_failed", message: "Provider said: quota hit" }),
          "detail",
          "",
        ),
      ),
  },
  {
    name: "hermes-turn-failure-admitted-no-reason",
    run: () =>
      outcome(() =>
        turnFailure(HERMES_ACP_FLAVOR, err(-32603, "x", { details: "admitted_turn_failed" }), "detail", "plain answer"),
      ),
  },
  {
    name: "hermes-turn-failure-gateway",
    run: () =>
      outcome(() =>
        turnFailure(HERMES_ACP_FLAVOR, err(-32603, "x", { details: "Gateway disconnected" }), "detail", ""),
      ),
  },
  {
    name: "hermes-failure-cause-billing",
    run: () =>
      outcome(() =>
        HERMES_ACP_FLAVOR.failureCause?.(
          err(-32603, "x", { details: "admitted_turn_failed", failure_reason: "billing" }),
          "",
          null,
        ),
      ),
  },
  {
    name: "hermes-failure-cause-unmapped",
    run: () =>
      outcome(() =>
        HERMES_ACP_FLAVOR.failureCause?.(
          err(-32603, "x", { details: "admitted_turn_failed", failure_reason: "mystery" }),
          "no said here",
          null,
        ),
      ),
  },
  {
    name: "hermes-failure-cause-not-admitted",
    run: () => outcome(() => HERMES_ACP_FLAVOR.failureCause?.(new Error("x"), "answer", null)),
  },
  {
    name: "shown-detail-short",
    run: () => outcome(() => shownFailureDetail("short text")),
  },
  {
    name: "shown-detail-exact-limit",
    run: () => outcome(() => shownFailureDetail("a".repeat(200))),
  },
  {
    name: "shown-detail-over-limit",
    run: () => outcome(() => shownFailureDetail("b".repeat(250))),
  },
  {
    name: "shown-detail-astral",
    run: () => outcome(() => shownFailureDetail("😀".repeat(201))),
  },
  {
    name: "custom-flavor-omp-command",
    run: () =>
      outcome(() =>
        customAgentFlavor("C:\\tools\\omp.exe").sessionNotFound?.(
          err(-32603, "x", { details: "ACP session not found: s1" }),
          "s1",
        ),
      ),
  },
  {
    name: "agy-usage-cached-sum",
    run: () =>
      outcome(() =>
        customAgentFlavor("agy.exe").promptUsage?.({
          stopReason: "end_turn",
          usage: { inputTokens: 10, cachedReadTokens: 2, cachedWriteTokens: 3, outputTokens: 5, totalTokens: 15 },
        } satisfies PromptResponse),
      ),
  },
  {
    name: "agy-usage-missing",
    run: () =>
      outcome(() => customAgentFlavor("agy").promptUsage?.({ stopReason: "end_turn" } satisfies PromptResponse)),
  },
  {
    name: "custom-flavor-hermes-limit",
    run: () => outcome(() => customAgentFlavor("hermes").mcpServerLimit ?? null),
  },
  {
    name: "custom-flavor-agy-hidden-tools",
    run: () => outcome(() => customAgentFlavor("agy.exe").toolCallRunsHiddenMcpTools ?? null),
  },
  {
    name: "custom-still-active-message",
    run: () =>
      outcome(() =>
        customAgentFlavor("unknownagent").sessionStillActive?.(err(-32602, "the Session is Already Active now")),
      ),
  },
  {
    name: "custom-still-active-refused",
    run: () =>
      outcome(() =>
        customAgentFlavor("unknownagent").sessionStillActive?.(err(-32901, "x", { reason: "session_already_open" })),
      ),
  },
  {
    name: "custom-refusal-turn",
    run: () => outcome(() => turnFailure(customAgentFlavor("unknownagent"), "refusal", "detail-x", "")),
  },
  {
    name: "custom-refusal-cause",
    run: () => outcome(() => customAgentFlavor("unknownagent").failureCause?.("refusal", "", null)),
  },
  {
    name: "custom-empty-answer-failure",
    run: () =>
      outcome(() =>
        customAgentFlavor("omp").emptyAnswerFailure?.(
          { reasoned: false, answered: false, showedPlanOrCompaction: false },
          "OmpLabel",
        ),
      ),
  },
  {
    name: "kimi-task-starts",
    run: () => outcome(() => KIMI_ACP_FLAVOR.unsentTaskTurns?.startsTask("42:call", { run_in_background: true })),
  },
  {
    name: "kimi-task-starts-task-id",
    run: () => outcome(() => KIMI_ACP_FLAVOR.unsentTaskTurns?.startsTask("7:call", { task_id: "t1" })),
  },
  {
    name: "kimi-task-key",
    run: () => outcome(() => KIMI_ACP_FLAVOR.unsentTaskTurns?.toolCallKey("42:call")),
  },
  {
    name: "kimi-task-key-plain",
    run: () => outcome(() => KIMI_ACP_FLAVOR.unsentTaskTurns?.toolCallKey("call")),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "cline-not-found-hit": {"value": true},
  "cline-not-found-miss": {"value": false},
  "cline-not-found-other-code": {"value": null},
  "cursor-not-found": {"value": true},
  "cursor-signin": { value: sourceText("error.provider.cursorSignInUnusable") },
  "cursor-turn-failure-stream": { value: sourceText("error.provider.acpServerLost", { provider: "Cursor" }) },
  "cursor-turn-failure-plain": { value: "detail-text" },
  "cursor-failure-cause": { value: "network" },
  "kimi-not-found-by-session-id-field": {"value": true},
  "kimi-not-found-by-session-id-text": {"value": true},
  "kimi-model-unsaved": { value: true },
  "kimi-stale": { value: true },
  "kimi-unknown-restore": { value: "confirm-missing" },
  "devin-not-found": {"value": true},
  "mistral-not-found": {"value": true},
  "mistral-config-unsaved": {"value": true},
  "copilot-reply-error": {"value": {"sessionId": "s1", "reply": "Error: boom", "failure": "boom"}},
  "copilot-reply-retry-info": {"value": {"sessionId": "s1", "reply": "Info: retrying", "failure": null}},
  "copilot-reply-agent-id-skipped": {"value": null},
  "copilot-turn-failure-quota": {"value": "GitHub Copilot says that your plan is used up. Choose another model, or upgrade your GitHub Copilot plan."},
  "copilot-turn-failure-thinking": {"value": "GitHub Copilot could not use this model: the model did not accept its thinking setting. Select a different model for this agent, then send your message again."},
  "copilot-failure-cause": {"value": "usage_limit"},
  "copilot-signin-unusable": {"value": "GitHub does not let this account use the Copilot CLI. Signing in again does not help. Ask the administrator of your GitHub organization to turn on the Copilot CLI policy, or check your Copilot plan."},
  "grok-mcp-failure-detail": {"value": {"sessionId": "s1", "name": "srv", "reason": "connection refused"}},
  "grok-mcp-failure-no-detail": {"value": {"sessionId": "s1", "name": "srv", "reason": "handshake_failed"}},
  "grok-retry-notice-http": {"value": {"sessionId": "s1", "attempts": {"attempt": 2, "maxAttempts": 5}, "unreachable": true}},
  "grok-retry-notice-api": {"value": {"sessionId": "s1", "attempts": {"attempt": 1, "maxAttempts": 3}, "unreachable": false}},
  "grok-retry-notice-unknown-type": {"value": null},
  "grok-compaction-running": {"value": {"sessionId": "s1", "status": "running"}},
  "grok-compaction-cancelled": {"value": {"sessionId": "s1", "status": "failed"}},
  "grok-turn-failure-non-sdk": {"value": "some detail"},
  "grok-plan-reply-approved": {"value": {"outcome": "request_changes", "feedback": "Approve plan"}},
  "grok-plan-reply-changes": {"value": {"outcome": "request_changes", "feedback": "Please change step 2"}},
  "grok-plan-reply-missing": {"value": {"outcome": "abandoned", "feedback": "The user did not answer the plan approval, so plan mode is off. Do not edit files yet. Show the plan to the user and wait for their reply."}},
  "vibe-retry-connection": {"value": {"sessionId": "s1", "attempts": null, "unreachable": true}},
  "vibe-retry-other-category": {"value": {"sessionId": "s1", "attempts": null, "unreachable": false}},
  "hermes-gateway-lost": {"value": true},
  "hermes-gateway-boundary": {"value": false},
  "hermes-refusal": {"value": true},
  "hermes-busy": {"value": true},
  "hermes-revision-conflict": {"value": true},
  "hermes-model-unresolved": {"value": true},
  "hermes-not-found": {"value": true},
  "hermes-turn-failure-admitted": {"value": "Hermes could not finish this turn because its model provider returned an error. Do what the provider's message below says, or select a different model for this agent, then send your message again.\nquota hit"},
  "hermes-turn-failure-admitted-no-reason": {"value": "Hermes could not finish this turn. If its reply gives a reason, do what it says. If not, an MCP server of this agent can be unavailable: check it in Marketplace, Apps, then send your message again."},
  "hermes-turn-failure-gateway": {"value": "Hermes lost its connection during this message, so it does not know if the work finished. Check what the agent did before you send the message again."},
  "hermes-failure-cause-billing": {"value": "billing"},
  "hermes-failure-cause-unmapped": {"value": null},
  "hermes-failure-cause-not-admitted": {"value": null},
  "shown-detail-short": {"value": "short text"},
  "shown-detail-exact-limit": { value: "a".repeat(200) },
  "shown-detail-over-limit": { value: `${"b".repeat(199)}…` },
  "shown-detail-astral": { value: `${"😀".repeat(199)}…` },
  "custom-flavor-omp-command": {"value": true},
  "agy-usage-cached-sum": {"value": {"inputTokens": 15, "cachedReadTokens": 2, "cachedWriteTokens": 3, "outputTokens": 5, "totalTokens": 15}},
  "agy-usage-missing": {"value": null},
  "custom-flavor-hermes-limit": {"value": 16},
  "custom-flavor-agy-hidden-tools": {"value": true},
  "custom-still-active-message": {"value": true},
  "custom-still-active-refused": {"value": true},
  "custom-refusal-turn": {"value": "Label stopped without an answer. Send the message again."},
  "custom-refusal-cause": {"value": "unknown"},
  "custom-empty-answer-failure": {"value": "OmpLabel ended the turn with no answer. Send the message again, or start a new chat."},
  "kimi-task-starts": { value: true },
  "kimi-task-starts-task-id": { value: true },
  "kimi-task-key": { value: "call" },
  "kimi-task-key-plain": { value: "call" },
};

function compare(entry: DecodeCase): void {
  let pass = true;
  try {
    assert.ok(Object.hasOwn(EXPECTED, entry.name));
    assert.deepStrictEqual(entry.run(), EXPECTED[entry.name]);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ACP_FLAVOR_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `acp flavor library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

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
