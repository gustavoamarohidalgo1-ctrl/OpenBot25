import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { sourceText } from "@openbot/i18n/source";
import {
  CLINE_ACP_FLAVOR,
  COPILOT_ACP_FLAVOR,
  CURSOR_ACP_FLAVOR,
  customAgentFlavor,
  DEVIN_ACP_FLAVOR,
  GROK_ACP_FLAVOR,
  HERMES_ACP_FLAVOR,
  KIMI_ACP_FLAVOR,
  KIMI_CLI_ACP_FLAVOR,
  MISTRAL_ACP_FLAVOR,
  shownFailureDetail,
} from "../src/backend/acp-flavor";
import { PLAN_APPROVE, PLAN_STOP, PLAN_UNANSWERED } from "../src/backend/agent/plan-approval";
import { nativeLibrary } from "../src/backend/native-request";

interface FlavorChoice {
  readonly preset: string | null;
  readonly customBase: boolean;
}

const callNative = nativeLibrary("acp-flavor");
const flavorRecipe = (name: string) => callNative.answer<FlavorChoice>("flavorRecipe", { name });
const flavorForCommand = (command: string) =>
  callNative.answer<FlavorChoice>("flavorForCommand", { command, antigravityCommands: ["agy", "antigravity"] });

const OUT = resolve(import.meta.dirname, "../.openbot-build/acp-flavor-focused-e2e");

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  let detail: string | undefined;
  try {
    run();
  } catch (error) {
    pass = false;
    detail = error instanceof Error ? `${error.message}\n${error.stack ?? ""}` : String(error);
  }
  results.push(detail ? { name, pass, detail } : { name, pass });
}

function err(code: number, message: string, data?: unknown): RequestError {
  return new RequestError(code, message, data);
}

function turnFailure(
  flavor: typeof HERMES_ACP_FLAVOR,
  error: unknown,
  detail: string,
  answer: string,
  redact: (text: string) => string = (text) => text,
): string {
  return (
    flavor.turnFailure?.(
      error,
      detail,
      redact,
      () => undefined,
      null,
      null,
      false,
      () => false,
      "Label",
      () => null,
      () => false,
      answer,
    ) ?? ""
  );
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });

  check("direct-native-library-call", () => {
    assert.equal(callNative.select("text", { op: "customAgentName", command: "C:\\tools\\OMP.EXE" }), "omp");
    assert.equal(callNative.answer("kimiToolCallKey", { toolCallId: "42:call" }), "call");
    assert.equal(callNative.answer("customAgentName", { command: "/bin/hermes.cmd" }), "hermes");
  });

  check("flavor-recipes-and-command-selection", () => {
    const recipe = flavorRecipe("copilot");
    assert.equal(recipe.preset, "copilot");
    assert.equal(recipe.customBase, false);
    assert.throws(() => flavorRecipe("missing-flavor"), { message: "Native operation is unavailable." });
    const selected = flavorForCommand("C:\\tools\\omp.exe");
    assert.equal(selected.preset, "omp");
    const agy = flavorForCommand("C:\\tools\\agy.exe");
    assert.equal(agy.preset, "customAntigravity");
    assert.equal(agy.customBase, true);
    const unknown = flavorForCommand("/usr/local/bin/other-agent");
    assert.equal(unknown.preset, null);
    assert.equal(unknown.customBase, false);
  });

  check("cline-flavor", () => {
    assert.equal(
      CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "session not found: s1" }), "s1"),
      true,
    );
    assert.equal(CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "other" }), "s1"), false);
    assert.equal(CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32600, "x"), "s1"), null);
    assert.deepEqual(CLINE_ACP_FLAVOR.subagentTools, ["spawn_agent"]);
  });

  check("copilot-flavor", () => {
    assert.equal(COPILOT_ACP_FLAVOR.planUsedUpChunk?.test("Add a payment method to continue."), true);
    assert.equal(
      turnFailure(COPILOT_ACP_FLAVOR, new Error("x"), "Add a payment method to continue.", ""),
      turnFailure(COPILOT_ACP_FLAVOR, new Error("x"), "Error: You have exceeded your monthly quota", ""),
    );
    assert.equal(
      COPILOT_ACP_FLAVOR.failureCause?.(new Error("you have exceeded your monthly quota today"), "", null),
      "usage_limit",
    );
    assert.notEqual(
      COPILOT_ACP_FLAVOR.signInUnusable?.(err(-32603, "not authorized to use this Copilot feature")),
      null,
    );
    assert.equal(COPILOT_ACP_FLAVOR.signInUnusable?.(err(-32603, "other")), null);
    assert.deepEqual(
      COPILOT_ACP_FLAVOR.replyEvent?.("github.com/copilot/sessionEvent", {
        sessionId: "s1",
        type: "session.error",
        data: { message: "boom" },
      }),
      { sessionId: "s1", reply: "Error: boom", failure: "boom" },
    );
    assert.deepEqual(
      COPILOT_ACP_FLAVOR.replyEvent?.("_github.com/copilot/sessionEvent", {
        sessionId: "s1",
        type: "session.info",
        data: { message: "retrying", infoType: "model_retry" },
      }),
      { sessionId: "s1", reply: "Info: retrying", failure: null },
    );
    assert.equal(
      COPILOT_ACP_FLAVOR.replyEvent?.("github.com/copilot/sessionEvent", {
        sessionId: "s1",
        type: "session.error",
        data: { message: "boom" },
        agentId: "sub",
      }),
      null,
    );
  });

  check("grok-flavor", () => {
    assert.equal(GROK_ACP_FLAVOR.emptyAnswerError?.test("empty response from model"), true);
    assert.equal(
      GROK_ACP_FLAVOR.emptyAnswerFailure?.({ reasoned: false, answered: false, showedPlanOrCompaction: true }, "Grok"),
      null,
    );
    assert.equal(
      typeof GROK_ACP_FLAVOR.emptyAnswerFailure?.(
        { reasoned: false, answered: false, showedPlanOrCompaction: false },
        "Grok",
      ),
      "string",
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.mcpServerFailure?.("x.ai/mcp/server_status", {
        status: "unavailable",
        reason: "handshake_failed",
        sessionId: "s1",
        name: "srv",
        detail: "  connection refused  ",
      }),
      { sessionId: "s1", name: "srv", reason: "connection refused" },
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.mcpServerFailure?.("x.ai/mcp/server_status", {
        status: "unavailable",
        reason: "handshake_failed",
        sessionId: "s1",
        name: "srv",
        detail: "   ",
      }),
      { sessionId: "s1", name: "srv", reason: "handshake_failed" },
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.userQuestions?.reply(
        [
          { id: "a", question: "First?" },
          { id: "b", question: "Second?" },
          { id: "c", question: "Skipped?" },
        ],
        { a: ["one"], b: ["two", "three"] },
      ),
      { outcome: "accepted", answers: { "First?": "one", "Second?": ["two", "three"] }, annotations: {} },
    );
    assert.deepEqual(GROK_ACP_FLAVOR.userQuestions?.reply([{ id: "a", question: "First?" }], {}), {
      outcome: "cancelled",
    });
    assert.deepEqual(GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], { q: [PLAN_APPROVE] }), {
      outcome: "approved",
    });
    assert.deepEqual(GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], { q: [PLAN_STOP] }), {
      outcome: "abandoned",
    });
    assert.deepEqual(
      GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], { q: [" Please change step 2 "] }),
      { outcome: "request_changes", feedback: "Please change step 2" },
    );
    assert.deepEqual(GROK_ACP_FLAVOR.planApproval?.reply([{ id: "q", question: "Plan?" }], {}), {
      outcome: "abandoned",
      feedback: PLAN_UNANSWERED,
    });
    assert.deepEqual(GROK_ACP_FLAVOR.planApproval?.reply([], {}), {
      outcome: "abandoned",
      feedback: PLAN_UNANSWERED,
    });
  });

  check("grok-notices", () => {
    assert.deepEqual(
      GROK_ACP_FLAVOR.retryNotice?.("_x.ai/session_notification", {
        sessionId: "s1",
        update: { sessionUpdate: "retry_state", type: "retrying", error_type: "http", attempt: 2, max_retries: 5 },
      }),
      { sessionId: "s1", attempts: { attempt: 2, maxAttempts: 5 }, unreachable: true },
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.retryNotice?.("x.ai/session_notification", {
        sessionId: "s1",
        update: { sessionUpdate: "retry_state", type: "retrying", error_type: "api", attempt: 1, max_retries: 3 },
      }),
      { sessionId: "s1", attempts: { attempt: 1, maxAttempts: 3 }, unreachable: false },
    );
    assert.equal(
      GROK_ACP_FLAVOR.retryNotice?.("x.ai/session_notification", {
        sessionId: "s1",
        update: { sessionUpdate: "retry_state", type: "retrying", error_type: "weird", attempt: 1, max_retries: 3 },
      }),
      null,
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.compactionNotice?.("x.ai/session_notification", {
        sessionId: "s1",
        update: { sessionUpdate: "auto_compact_started" },
      }),
      { sessionId: "s1", status: "running" },
    );
    assert.deepEqual(
      GROK_ACP_FLAVOR.compactionNotice?.("_x.ai/session_notification", {
        sessionId: "s1",
        update: { sessionUpdate: "auto_compact_cancelled" },
      }),
      { sessionId: "s1", status: "failed" },
    );
    assert.equal(turnFailure(GROK_ACP_FLAVOR, new Error("x"), "some detail", ""), "some detail");
    assert.equal(
      GROK_ACP_FLAVOR.restoreFailure?.(err(-32603, "x", { code: "FS_NOT_FOUND" }), "load"),
      "confirm-missing",
    );
    assert.equal(GROK_ACP_FLAVOR.restoreFailure?.(new Error("x"), "load"), null);
  });

  check("hermes-flavor", () => {
    assert.equal(HERMES_ACP_FLAVOR.lostTurns?.refusal.test("unknown_execution"), true);
    assert.equal(HERMES_ACP_FLAVOR.lostTurns?.unsent.test("(nothing was submitted)"), true);
    assert.deepEqual(HERMES_ACP_FLAVOR.lostTurns?.discard("s1"), ["sessions", "discard", "s1", "--yes"]);
    assert.equal(HERMES_ACP_FLAVOR.failureReport?.exec("Question\n\nProvider said: quota hit")?.[1], "quota hit");
    assert.equal(
      HERMES_ACP_FLAVOR.emptyReplyChunk?.test(
        "⚠️ No reply: scripted didn't produce a reply. Send `continue` to try again, or switch models with /model.",
      ),
      true,
    );
    assert.equal(HERMES_ACP_FLAVOR.loadInsteadOfResume?.missing({}), true);
    assert.equal(
      HERMES_ACP_FLAVOR.loadInsteadOfResume?.missing({ modes: { currentModeId: "default", availableModes: [] } }),
      false,
    );
    assert.equal(
      HERMES_ACP_FLAVOR.lostServerUntilRestart?.(err(-32603, "x", { details: "Gateway disconnected now" })),
      true,
    );
    assert.equal(
      HERMES_ACP_FLAVOR.lostServerUntilRestart?.(err(-32603, "x", { details: "Gateway disconnectedness" })),
      false,
    );
    assert.equal(HERMES_ACP_FLAVOR.refusesUntilRestart?.(err(-32603, "x", { details: "invalid_params" })), true);
    assert.equal(HERMES_ACP_FLAVOR.sessionBusy?.(err(-32603, "x", { details: "session_busy" })), true);
    assert.equal(HERMES_ACP_FLAVOR.configConflict?.(err(-32603, "x", { details: "revision_conflict" })), true);
    assert.equal(
      HERMES_ACP_FLAVOR.listedModelRefused?.(err(-32603, "x", { details: "model_resolution_failed" })),
      true,
    );
    assert.equal(HERMES_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "not_found" }), "s1"), true);
    const admitted = err(-32603, "x", { details: "admitted_turn_failed", message: "Provider said: quota hit" });
    assert.match(
      turnFailure(HERMES_ACP_FLAVOR, admitted, "detail", "", (text) => `[${text}]`),
      /\[quota hit\]/,
    );
    assert.notEqual(turnFailure(HERMES_ACP_FLAVOR, admitted, "detail", "plain answer"), "");
    assert.notEqual(
      turnFailure(HERMES_ACP_FLAVOR, err(-32603, "x", { details: "Gateway disconnected" }), "detail", ""),
      "detail",
    );
    assert.equal(
      HERMES_ACP_FLAVOR.failureCause?.(
        err(-32603, "x", { details: "admitted_turn_failed", failure_reason: "billing" }),
        "",
        null,
      ),
      "billing",
    );
    assert.equal(HERMES_ACP_FLAVOR.failureCause?.(new Error("x"), "answer", null), null);
    assert.deepEqual(HERMES_ACP_FLAVOR.subagentTools, ["delegate_task"]);
  });

  check("other-built-in-flavors", () => {
    assert.equal(
      CURSOR_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { message: 'Session "s9" not found' }), "s9"),
      true,
    );
    assert.equal(KIMI_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { sessionId: "s7" }), "s7"), true);
    assert.equal(KIMI_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { session_id: "Session not found" }), "zzz"), true);
    assert.equal(KIMI_CLI_ACP_FLAVOR.toolNameInTitle, true);
    assert.equal(
      DEVIN_ACP_FLAVOR.sessionNotFound?.(err(-32016, "x", { "cognition.ai/errorKind": "session_not_found" }), "s1"),
      true,
    );
    assert.equal(DEVIN_ACP_FLAVOR.emptyAnswerError?.test("The model ended its turn without a response"), true);
    assert.equal(
      DEVIN_ACP_FLAVOR.promptRun?.({ stopReason: "end_turn", _meta: { "cognition.ai/userMessageId": "run-1" } }),
      "run-1",
    );
    assert.equal(MISTRAL_ACP_FLAVOR.sessionNotFound?.(err(-32602, "x", { session_id: "s3" }), "s3"), true);
    assert.equal(MISTRAL_ACP_FLAVOR.configSetUnsaved?.(err(-32602, "cannot write config file now")), true);
    assert.deepEqual(
      MISTRAL_ACP_FLAVOR.retryNotice?.("session/retrying", { sessionId: "s1", category: "connection" }),
      { sessionId: "s1", attempts: null, unreachable: true },
    );
  });

  check("custom-flavors", () => {
    assert.equal(
      customAgentFlavor("C:\\tools\\omp.exe").sessionNotFound?.(
        err(-32603, "x", { details: "ACP session not found: s1" }),
        "s1",
      ),
      true,
    );
    assert.equal(
      customAgentFlavor("unknownagent").sessionStillActive?.(err(-32602, "the Session is Already Active now")),
      true,
    );
    assert.equal(
      customAgentFlavor("unknownagent").sessionStillActive?.(err(-32901, "x", { reason: "session_already_open" })),
      true,
    );
    assert.equal(
      turnFailure(customAgentFlavor("unknownagent"), "refusal", "detail-x", ""),
      sourceText("error.provider.acpRefusedNoReason", { provider: "Label" }),
    );
    assert.equal(turnFailure(customAgentFlavor("unknownagent"), new Error("boom"), "detail-x", ""), "detail-x");
    assert.equal(customAgentFlavor("unknownagent").failureCause?.("refusal", "", null), "unknown");
    assert.notEqual(
      customAgentFlavor("omp").emptyAnswerFailure?.(
        { reasoned: false, answered: false, showedPlanOrCompaction: false },
        "OmpLabel",
      ),
      null,
    );
    assert.equal(customAgentFlavor("hermes").mcpServerLimit, 16);
    assert.equal(customAgentFlavor("kiro-cli").modelConfigId, "model");
    assert.equal(customAgentFlavor("opencode").openCodeExecute, true);
    assert.equal(customAgentFlavor("devin").compactsItself, true);
    assert.equal(customAgentFlavor("kimi").staleSession?.(err(-32600, "x", { code: "session.stale" })), true);
    assert.deepEqual(
      customAgentFlavor("kimi").unsentTaskTurns?.startsTask("42:call", { run_in_background: true }),
      true,
    );
    assert.equal(customAgentFlavor("kimi").unsentTaskTurns?.toolCallKey("42:call"), "call");
    assert.equal(
      customAgentFlavor("hermes").lostServerUntilRestart?.(err(-32603, "x", { details: "Gateway disconnected" })),
      true,
    );
  });

  check("antigravity-prompt-usage", () => {
    assert.equal(
      customAgentFlavor("agy.exe").promptUsage?.({
        stopReason: "end_turn",
        usage: { inputTokens: 10, cachedReadTokens: 2, cachedWriteTokens: 3, outputTokens: 5, totalTokens: 15 },
      })?.inputTokens,
      15,
    );
    assert.equal(customAgentFlavor("agy.exe").promptUsage?.({ stopReason: "end_turn" }) ?? null, null);
    assert.equal(
      customAgentFlavor("agy.exe").promptUsage?.({
        stopReason: "end_turn",
        usage: { inputTokens: 4, totalTokens: 4, outputTokens: 0 },
      })?.inputTokens,
      4,
    );
  });

  check("shown-failure-detail", () => {
    assert.equal(shownFailureDetail("short text"), "short text");
    assert.equal(shownFailureDetail("a".repeat(200)), "a".repeat(200));
    assert.equal(shownFailureDetail("b".repeat(250)), `${"b".repeat(199)}…`);
    assert.equal(shownFailureDetail("😀".repeat(201)), `${"😀".repeat(199)}…`);
  });

  check("error-predicates", () => {
    assert.equal(
      CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "session not found: s1" }), "s1"),
      true,
    );
    assert.equal(
      turnFailure(HERMES_ACP_FLAVOR, err(-32603, "x", { details: "admitted_turn_failed" }), "detail", ""),
      sourceText("error.provider.hermesTurnFailed"),
    );
    assert.equal(HERMES_ACP_FLAVOR.sessionBusy?.(err(-32603, "x", { details: "session_busy" })), true);
    assert.equal(
      CLINE_ACP_FLAVOR.sessionNotFound?.(err(-32603, "x", { details: "session not found: s1" }), "s1"),
      true,
    );
    assert.equal(customAgentFlavor("omp").mcpServerLimit, undefined);
    assert.equal(
      customAgentFlavor("omp").sessionNotFound?.(err(-32603, "x", { details: "ACP session not found: s1" }), "s1"),
      true,
    );
  });

  const failed = results.filter((entry) => !entry.pass);
  const report = {
    ok: failed.length === 0,
    total: results.length,
    failed: failed.length,
    results,
  };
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
