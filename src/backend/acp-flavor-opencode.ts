import { RequestError } from "@agentclientprotocol/sdk";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import type { CauseCode } from "@openbot/telemetry";
import { createOpenBotLogger } from "@openbot/logging";
import { type AcpFlavor, planText, type TextPlan } from "./acp-flavor";
import * as diagnostics from "./agent/provider-diagnostics";
import { nativeLibrary } from "./native-request";
import type { NativeRecord } from "./native-protocol-types";
import { getString, isRecord } from "./protocol";
import { acpPreset } from "./provider-catalog";

type FailurePlan = TextPlan & {
  readonly log: { warn: boolean; message: string; detail: boolean; reason: boolean } | null;
};
type TurnFailure = NonNullable<AcpFlavor["turnFailure"]>;

const logger = createOpenBotLogger("acp-client");
const native = nativeLibrary("acp-flavor-opencode");
const { answer } = native;

export const OPENCODE_INTERNAL_FAILURE = "Internal error: Internal service failure";

function errorFields(error: unknown) {
  const isRequestError = error instanceof RequestError;
  const { code, message, data }: DynamicRecord = isRequestError && isRecord(error) ? error : {};
  const errorName = getString(data, "errorName");
  return {
    isRequestError,
    code: Number.isFinite(code) ? code : null,
    message,
    data,
    errorName,
    isRefusal: error === "refusal",
  };
}

const errorFlags = (error: unknown) =>
  native.request<NativeRecord<"OpenCodeErrorFlags">>("errorFlags", errorFields(error));
export const isOpenCodeStarting = (error: unknown): boolean => errorFlags(error).starting;
export const isOpenCodeInternalFailure = (error: unknown): boolean => errorFlags(error).internalFailure;

function requestFailure(...[error, detail, redact, log, , endpoint]: Parameters<TurnFailure>): string {
  const fields = errorFields(error);
  const internal = fields.isRequestError && fields.code === -32603;
  const reason = internal ? String(fields.message).replace(/^Internal error:\s*/u, "") : "";
  const redactedReason = redact(reason);
  const plan = native.request<FailurePlan>("requestFailurePlan", {
    ...fields,
    detail,
    reason,
    redactedReason,
    endpoint,
    usageLimit: internal && diagnostics.isUsageLimitDiagnostic(reason),
    imageDiagnostic:
      internal &&
      (diagnostics.isImageTooSmallDiagnostic(reason) ||
        diagnostics.isImageTooLargeDiagnostic(reason) ||
        diagnostics.isImageCountDiagnostic(reason)),
    unreadable: internal && diagnostics.isUnreadableContentDiagnostic(reason),
    contextTooSmall: internal && diagnostics.isContextTooSmallFailure(reason),
    bodyLimit: internal && diagnostics.isRequestBodyLimitDiagnostic(reason),
  });
  if (plan.log?.warn)
    logger.warn(
      plan.log.message,
      plan.log.detail ? { detail } : plan.log.reason ? { reason: redactedReason } : undefined,
    );
  else if (plan.log) log(plan.log.message);
  return planText(plan);
}

const turnFailure: TurnFailure = (...input) => {
  const [error, detail, , , model, endpoint, savedKey, providerKeyStored, , refusalStatus, savedKeyShadowed] = input;
  const provider = model?.includes("/") ? model.slice(0, model.indexOf("/")) : "";
  const refused =
    answer<TextPlan | null>("authRequiredPlan", {
      ...errorFields(error),
      endpoint,
      model,
      savedKey,
      refusalStatus: refusalStatus(),
      savedKeyShadowed: savedKeyShadowed(),
      provider,
      providerKeyStored: provider ? providerKeyStored(provider) : false,
    }) ?? answer<TextPlan | null>("credentialsRejectedPlan", { detail });
  if (refused) return planText(refused);
  const flags = errorFlags(error);
  if (flags.eventTooLarge) return sourceText("error.provider.opencodeEventTooLarge");
  if (flags.serviceFailure || flags.internalFailure || flags.serverLost)
    return sourceText("error.provider.opencodeServiceFailure");
  if (endpoint && flags.reasoningEffortRefusal) {
    logger.warn("A custom endpoint refused the reasoning effort.", { detail });
    return sourceText("error.provider.customEndpointEffortRefused", { provider: endpoint.name });
  }
  return requestFailure(...input);
};

export const OPENCODE_ACP_FLAVOR: AcpFlavor = {
  ...acpPreset("opencode"),
  sessionNotFound: ({ code, message, data }, sessionId) =>
    answer<boolean | null>("sessionNotFound", { code, message, data, sessionId }),
  turnFailure,
  failureCause: (error, _answer, endpoint) =>
    answer<CauseCode | null>("failureCauseResult", { ...errorFields(error), endpoint }),
  serverLost: (error) => errorFlags(error).serverLost,
  emptyAnswerFailure: ({ reasoned }) =>
    sourceText(reasoned ? "error.provider.opencodeReasoningWithoutAnswer" : "error.provider.opencodeNoAnswer"),
  textToolCallFailure: (text) =>
    answer("textToolCallFailure", { answer: text }) ? sourceText("error.provider.opencodeToolCallsAsText") : null,
  stillStarting: isOpenCodeStarting,
  restoreFailure: (error, method) =>
    answer<"wait-for-start" | "list-sessions" | null>("restoreFailure", { ...errorFields(error), method }),
  modelNotOffered: ({ code, data }) => code === -32602 && isRecord(data) && typeof data.modelId === "string",
  contextCompaction: "handoff",
  modelRetryUpdate: (update) => answer("timeoutRetry", { update }),
  retryUpdate: (update) => answer("retryUpdate", { update }),
  attemptRetry: (update) => answer("attemptRetry", { update }),
  finishedCompaction: (update) => answer("finishedCompaction", { update }),
};
