import { toLogValue } from "@openbot/logging";
import { Effect, Result } from "effect";
import { runNativeProcess } from "../../native-process";
import { nativeTranslation, translationReply } from "../../native-translation";
import { messagingTranslationsNative } from "../messaging-catalog";
import { decodeChunks, decodeIds, replyAs } from "../translation-replies";
import type { SlackRouteDecision } from "./slack-events";
import type { SlackReadOutcome, SlackRequests } from "./slack-native-types";

const { resolveBinary, callNativeOnly, logger } = nativeTranslation(
  "slack",
  "Slack translation",
  "runs the translation",
  "Slack",
);
const translate = messagingTranslationsNative(callNativeOnly);

export const slackRouteNative = translate("slack.slackRoute", replyAs<SlackRouteDecision>);
export const slackPingedUsersNative = translate("slack.pingedUsers", decodeIds);
export const slackChunksNative = translate("slack.chunks", decodeChunks);

const API_DEADLINE_MS = 300_000;
const API_OUTPUT_LIMIT_BYTES = 32 * 1024 * 1024;

export type SlackFailure = Exclude<SlackReadOutcome<never>, { readonly tag: "ok" }>;

export const slackOutcomeNative = <Value extends object>(method: keyof SlackRequests, params: unknown) =>
  Effect.gen(function* () {
    type Outcome = (Value & { readonly tag: "ok" }) | SlackFailure;
    const failed = (message: string): Outcome => ({ tag: "io", message });
    const binaryPath = resolveBinary();
    if (!binaryPath) return failed("The native Slack read failed.");
    const output = yield* Effect.result(
      runNativeProcess({
        binaryPath,
        input: `${JSON.stringify({ id: 1, method, params })}\n`,
        deadlineMs: API_DEADLINE_MS,
        outputLimitBytes: API_OUTPUT_LIMIT_BYTES,
      }),
    );
    if (Result.isFailure(output)) {
      logger.warn("The native Slack Web API call failed.", binaryPath, toLogValue(output.failure));
      return failed(output.failure.message);
    }
    const reply = translationReply(output.success.stdout, replyAs<Outcome>);
    if (reply && "result" in reply && reply.result) return reply.result;
    logger.warn("The native Slack Web API call gave no valid reply.", binaryPath);
    return failed("Invalid native Slack reply.");
  });
