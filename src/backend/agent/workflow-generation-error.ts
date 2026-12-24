import { isFixedSourceText, sourceText } from "@openbot/i18n/source";
import { redactText } from "@openbot/logging";
import { classifyFailure } from "@openbot/telemetry";
import type { AgentProvider } from "../agent-client";
import { nativeAdapter, requireNative } from "../native-request";
import { agentChoice } from "./agent-catalog";
import { isSpentBalanceDiagnostic } from "./provider-diagnostics";
import { providerLabel } from "./thread-items";

const REASON_LIMIT = 300;
const operations = nativeAdapter("agent/workflow-generation-error").required;

function workflowErrorText(code: string, provider: AgentProvider, reason: string | null = null): string {
  if (code === "signInExpired") return sourceText("error.provider.signInExpired", { provider: providerLabel(provider) });
  const message = agentChoice("workflowMessage", code);
  if (message) return sourceText(message);
  const detailed = reason === null ? undefined : agentChoice("workflowReason", code);
  return requireNative(detailed && sourceText(detailed, { reason: reason ?? "" }));
}

const errorParts = (value: unknown) => {
  const error = value instanceof Error ? value : null;
  const cause = error?.cause instanceof Error ? error.cause : null;
  return {
    cause,
    message: error?.message ?? null,
    causeClassified: cause ? classifyFailure(cause) : "unknown",
    failureClassified: classifyFailure(error),
  };
};

export function workflowGenerationError(
  value: unknown,
  provider: AgentProvider,
  redact: (text: string) => string = redactText,
): string {
  const { cause, ...parts } = errorParts(value);
  const reason =
    parts.message === sourceText("error.agent.profileFailed") ? providerReason(redact(cause?.message ?? "")) : null;
  const code = operations.generationError({
    ...parts,
    imageUnsupportedMessage: sourceText("error.workflow.modelImageUnsupported"),
    imageTypeMessage: sourceText("error.workflow.modelImageType"),
    profileToolUseMessage: sourceText("error.agent.profileToolUse"),
    hasCause: cause !== null,
    spentBalance: cause !== null && isSpentBalanceDiagnostic(cause.message),
    reason,
    providerLabelText: providerLabel(provider),
  });
  if (code === "passthrough") return requireNative(parts.message ?? undefined);
  return code === "timedOut"
    ? sourceText("error.workflow.modelTimedOut")
    : workflowErrorText(code, provider, reason);
}

export function workflowMediaError(value: unknown, provider: AgentProvider): string {
  const { cause: _cause, ...parts } = errorParts(value);
  const code = operations.mediaError({
    ...parts,
    profileTimedOutMessage: sourceText("error.agent.profileTimedOut"),
    providerLabelText: providerLabel(provider),
  });
  return code === "timedOut" ? sourceText("error.workflow.mediaFailed") : workflowErrorText(code, provider);
}

export function workflowMediaAnswerError(answer: string): string {
  const result = operations.mediaAnswer(redactText(answer));
  return result.kind === "failed"
    ? sourceText("error.workflow.mediaFailed")
    : sourceText("error.workflow.mediaNotMade", { answer: result.text });
}

function providerReason(redacted: string): string | null {
  const shown = redacted
    .replace(/\s+/gu, " ")
    .trim()
    .replace(/^(?:[A-Za-z]*Error:\s*)+/u, "");
  const result = operations.providerReason({ redacted, isFixed: isFixedSourceText(shown), limit: REASON_LIMIT });
  return "kind" in result ? null : result.value;
}
