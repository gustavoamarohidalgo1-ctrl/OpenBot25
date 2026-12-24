import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { type ConnectionIdentity, MessagingAdapterError, MessagingConnectionError } from "../messaging-types";
import { type SlackFailure, slackOutcomeNative } from "./slack-native";
import type { SlackRequests } from "./slack-native-types";
import type { SlackWebApiOptions } from "./slack-web-api-types";

const DEFAULT_ORIGIN = "https://slack.com";
const RATE_LIMIT_RETRIES = 3;
const RATE_LIMIT_NOTICE_MS = 5_000;

export class SlackApiError extends Error {
  constructor(
    readonly method: string,
    readonly code: string,
  ) {
    super(`Slack ${method} failed: ${code}`);
  }
}

function failureCause(failure: SlackFailure): Error {
  if (failure.tag === "auth") return new MessagingConnectionError("invalid_token");
  if (failure.tag === "api") return new SlackApiError(failure.method, failure.code);
  return new Error(failure.tag === "io" ? failure.message : "The native Slack read failed.");
}

export const slackRequest = <Value extends object>(
  method: keyof SlackRequests,
  request: unknown,
): Effect.Effect<Value, MessagingAdapterError> =>
  slackOutcomeNative<Value>(method, request).pipe(
    Effect.flatMap((outcome: (Value & { readonly tag: "ok" }) | SlackFailure) =>
      outcome.tag === "ok"
        ? Effect.succeed(outcome)
        : Effect.fail(new MessagingAdapterError({ cause: failureCause(outcome) })),
    ),
  );

export class SlackWebApi {
  readonly #token: string;
  readonly #origin: string;
  readonly #rateLimited: SlackWebApiOptions["rateLimited"];

  constructor({ token, origin = DEFAULT_ORIGIN, rateLimited }: SlackWebApiOptions) {
    this.#token = token;
    this.#origin = origin;
    this.#rateLimited = rateLimited;
  }

  #noticeWaits(waitsMs: readonly number[]): void {
    for (const waitMs of waitsMs)
      if (waitMs > RATE_LIMIT_NOTICE_MS) this.#rateLimited?.(new Date(Date.now() + waitMs).toISOString());
  }

  readonly call = Effect.fnUntraced(function* (
    this: SlackWebApi,
    method: string,
    params: DynamicRecord = {},
    { rateLimitRetries = RATE_LIMIT_RETRIES }: { rateLimitRetries?: number } = {},
  ) {
    const reply = yield* slackRequest<{ payload: DynamicRecord; rateLimitWaitsMs: number[] }>("apiCall", {
      token: this.#token,
      origin: this.#origin,
      method,
      params,
      rateLimitRetries,
    });
    this.#noticeWaits(reply.rateLimitWaitsMs);
    return reply.payload;
  });

  readonly identify = Effect.fnUntraced(function* (this: SlackWebApi, requiredScopes: readonly string[]) {
    const { value } = yield* slackRequest<{ value: { identity: ConnectionIdentity; rateLimitWaitsMs: number[] } }>(
      "identify",
      { token: this.#token, origin: this.#origin, requiredScopes, rateLimitRetries: RATE_LIMIT_RETRIES },
    );
    this.#noticeWaits(value.rateLimitWaitsMs);
    return value.identity;
  });

  download(url: string, destination: string, maxBytes: number): Effect.Effect<void, MessagingAdapterError> {
    const request = { token: this.#token, origin: this.#origin, url, destination, maxBytes };
    return slackRequest("downloadFile", request).pipe(Effect.asVoid);
  }
}
