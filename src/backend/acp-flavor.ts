import { RequestError } from "@agentclientprotocol/sdk";
import { agentProviderName } from "@openbot/contracts/agent-providers";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText, sourceTextByKey } from "@openbot/i18n/source";
import { classifyFailure } from "@openbot/telemetry";
import type { AcpFlavor } from "./acp-flavor-types";
import { PLAN_APPROVE, PLAN_STOP, PLAN_UNANSWERED, planApprovalQuestion } from "./agent/plan-approval";
import { isPlanLimitDiagnostic } from "./agent/provider-diagnostics";
import { grokMediaItem, grokMediaKind, grokMediaToolKind } from "./grok-media";
import { grokMcpServerName } from "./mcp-provider-shapes";
import { isPlainJsonValue } from "./native-guards";
import { nativeLibrary } from "./native-request";
import { isRecord } from "./protocol";
import { acpPreset, providerList } from "./provider-catalog";

export type { AcpCustomEndpoint, AcpFlavor, AcpRetryNotice } from "./acp-flavor-types";
export const PARTIAL_LIST_RECHECK_MS = 5000;

export interface TextPlan {
  readonly key: string | null;
  readonly params?: Record<string, string>;
  readonly text?: string | null;
}

export const planText = ({ key, params, text }: TextPlan) =>
  key === null ? (text ?? "") : sourceTextByKey(key, params);

type Callback = (...args: never[]) => unknown;

const native = nativeLibrary("acp-flavor");

function errorFields(error: unknown) {
  const { code, message, data }: DynamicRecord = isRecord(error) ? error : {};
  return {
    isRequestError: error instanceof RequestError,
    errorIsRecord: isRecord(error),
    isError: error instanceof Error,
    code,
    message,
    data,
    dataPlain: isPlainJsonValue(data ?? null),
    dataJson: JSON.stringify(data),
    raw: String(error),
  };
}

function callback(name: string, ...args: unknown[]) {
  const value = native.answer("flavorCallback", { name, args });
  return isRecord(value) && "$undefined" in value ? undefined : value;
}

const errorCallback = (name: string, error?: unknown, ...args: unknown[]) =>
  callback(name, { $error: errorFields(error) }, ...args);

const isAdmitted = (error: unknown): error is { data: DynamicRecord } =>
  native.answer("errorPredicate", { kind: "hermesAdmitted", ...errorFields(error) });

function hermesReason(dataMessage: unknown, answer: string): string | null {
  const { value, planCandidate } = native.request<Record<string, string | null>>("hermesProviderReason", {
    dataMessage,
    answer,
  });
  return value ?? (planCandidate && isPlanLimitDiagnostic(planCandidate) ? planCandidate : null);
}

function hermesTurnFailure(error: unknown, detail: string, redact: (text: string) => string, answer: string): string {
  if (isAdmitted(error)) {
    const reason = hermesReason(error.data.message, answer);
    if (!reason) return sourceText("error.provider.hermesTurnFailed");
    return sourceText("error.provider.hermesProviderFailed", { detail: shownFailureDetail(redact(reason)) });
  }
  if (errorCallback("hermesGatewayLost", error)) return sourceText("error.provider.hermesConnectionLost");
  return errorCallback("hermesRefusal", error) ? sourceText("error.provider.hermesRefused") : detail;
}

function hermesFailureCause(error: unknown, answer: string) {
  if (!isAdmitted(error)) return null;
  const reasonText = hermesReason(error.data.message, answer);
  return native.answer("hermesFailureCause", {
    admitted: true,
    failureReason: error.data.failure_reason,
    reasonText,
    planLimit: reasonText !== null && isPlanLimitDiagnostic(reasonText),
    classified: reasonText === null ? "unknown" : classifyFailure(reasonText),
  });
}

const refusalText = (error: unknown, detail: string, provider: string) =>
  error === "refusal" ? sourceText("error.provider.acpRefusedNoReason", { provider }) : detail;
const emptyAnswer = (answered: boolean, provider: string) =>
  answered ? null : sourceText("error.provider.acpNoAnswer", { provider });

const callbacks: Record<string, Callback> = {
  grokMediaKind,
  grokMediaItem,
  grokMediaToolKind,
  grokMcpServerName,
  hermesFailureCauseFlavor: hermesFailureCause,
  copilotFailureCause: (error) => errorCallback("copilotFailureCause", error),
  customFailureCause: (error) => callback("customFailureCause", error),
  copilotTurnFailure: (_error, detail: string) =>
    native.answer("copilotTurnFailure", {
      detail,
      planText: sourceText("error.provider.acpPlanUsedUp", { provider: agentProviderName("copilot") }),
      incompleteText: sourceText("error.provider.copilotAnswerIncomplete"),
      thinkingText: sourceText("error.provider.copilotThinkingRejected"),
    }),
  copilotSignInUnusable: (error) =>
    errorCallback("copilotSignIn", error) ? sourceText("error.provider.copilotAccountRefused") : null,
  cursorSignInUnusable: (error) =>
    errorCallback("cursorSignIn", error) ? sourceText("error.provider.cursorSignInUnusable") : null,
  cursorNoModels: () => sourceText("error.provider.cursorNoModels"),
  cursorTurnFailure: (error, detail: string) =>
    errorCallback("cursorFailureCause", error)
      ? sourceText("error.provider.acpServerLost", { provider: agentProviderName("cursor") })
      : detail,
  grokTurnFailure: (error: unknown, detail: string) =>
    native.answer("grokTurnFailure", {
      isRequestError: error instanceof RequestError,
      cause: classifyFailure(detail),
      detail,
      connText: sourceText("error.provider.grokConnectionFailed"),
      svcText: sourceText("error.provider.grokServiceFailure"),
    }),
  grokPlanApprovalQuestions: (params: DynamicRecord) => [planApprovalQuestion(params.planContent)],
  grokPlanApprovalReply: (questions, answers) =>
    native.answer("grokPlanApprovalReply", {
      questions,
      answers,
      unanswered: PLAN_UNANSWERED,
      approve: PLAN_APPROVE,
      stop: PLAN_STOP,
    }),
  devinPromptRun: (response) => native.select("nullableText", { op: "promptRunMeta", response }) ?? undefined,
  hermesLoadMissing: ({ modes }: { modes?: unknown }) => modes == null,
  noAnswerShowed: (turn: { showedPlanOrCompaction: boolean }, label) => emptyAnswer(turn.showedPlanOrCompaction, label),
  customEmptyAnswer: (turn: { answered: boolean }, label) => emptyAnswer(turn.answered, label),
  hermesTurnFailureFlavor: (error, detail, redact, _d, _e, _f, _g, _h, _i, _j, _k, answer) =>
    hermesTurnFailure(error, detail, redact, answer),
  customTurnFailure: (error, detail, _c, _d, _e, _f, _g, _h, label) => refusalText(error, detail, label),
  customHermesTurnFailure: (error, detail, redact, _d, _e, _f, _g, _h, label, _i, _j, answer) =>
    refusalText(error, hermesTurnFailure(error, detail, redact, answer), label),
  customHermesFailureCause: (error: unknown, answer: string) =>
    error === "refusal" ? "unknown" : hermesFailureCause(error, answer),
};

const withoutError = new Set([
  "antigravityPromptUsage",
  "copilotReplyEvent",
  "grokCompactionNotice",
  "grokMcpServerFailure",
  "grokPromptUsage",
  "grokRetryNotice",
  "grokUserQuestionsReply",
  "hermesDiscard",
  "kimiStartsTask",
  "kimiToolCallKey",
  "vibeRetryNotice",
]);

function revive(_key: string, value: unknown) {
  if (!isRecord(value)) return value;
  const { $fn: name, $rx: pattern } = value;
  if (typeof name === "string")
    return callbacks[name] ?? (withoutError.has(name) ? callback : errorCallback).bind(null, name);
  return Array.isArray(pattern) ? new RegExp(pattern[0], pattern[1]) : value;
}

interface Recipe {
  readonly preset: Parameters<typeof acpPreset>[0] | null;
  readonly customBase: boolean;
  readonly fields: AcpFlavor;
}

function build(op: string, request: object): AcpFlavor {
  const { preset, customBase, fields }: Recipe = JSON.parse(JSON.stringify(native.answer(op, request)), revive);
  return { ...(customBase && CUSTOM_ACP_FLAVOR), ...(preset && acpPreset(preset)), ...fields };
}

const recipe = (name: string) => build("flavorRecipe", { name });
const CUSTOM_ACP_FLAVOR: AcpFlavor = recipe("custom");
export const CLINE_ACP_FLAVOR = recipe("cline");
export const COPILOT_ACP_FLAVOR = recipe("copilot");
export const GROK_ACP_FLAVOR = recipe("grok");
export const HERMES_ACP_FLAVOR = recipe("hermes");
export const CURSOR_ACP_FLAVOR = recipe("cursor");
export const KIMI_ACP_FLAVOR = recipe("kimi");
export const KIMI_CLI_ACP_FLAVOR = recipe("kimiCli");
export const DEVIN_ACP_FLAVOR = recipe("devin");
export const MISTRAL_ACP_FLAVOR = recipe("mistral");

const customFlavors = new Map<string, AcpFlavor>();

export function customAgentFlavor(command: string): AcpFlavor {
  const known = customFlavors.get(command);
  if (known) return known;
  const antigravityCommands = providerList("customAntigravityCommands");
  const flavor = build("flavorForCommand", { command, antigravityCommands });
  customFlavors.set(command, flavor);
  return flavor;
}

export const shownFailureDetail = (text: string): string => native.answer("shownFailureDetail", { text });
