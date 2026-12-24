import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { SLACK_BOT_SCOPES } from "@openbot/contracts/slack-app";
import { sourceText } from "@openbot/i18n/source";
import { Deferred, Effect } from "effect";
import { nativeDocument, requireNative } from "../../native-request";
import { bridgeValue } from "../../rust-backend";
import type { MessagingAnswerFile } from "../messaging-threads";
import {
  type ContextEntry,
  type InboundFile,
  type MessageBody,
  type MessageTarget,
  type MessagingAdapter,
  type MessagingAdapterError,
  MessagingConnectionError,
  type MessagingDriver,
  type MessagingDriverOptions,
  type MessagingPlace,
  type StatusReaction,
} from "../messaging-types";
import type { SlackDriverOptions } from "./slack-driver-types";
import { SlackEventsTransport } from "./slack-events-transport";
import type { SlackAuthorInfo, SlackRequests } from "./slack-native-types";
import { SlackApiError, SlackWebApi, slackRequest } from "./slack-web-api";

const logic = <T>(op: string, fields: DynamicRecord): T =>
  requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `messagingDriverLogic.${op}`, ...fields }))),
  );

function isTemporary(cause: unknown): boolean {
  if (cause instanceof SlackApiError) return logic("slackTemporaryLookup", { kind: "api", code: cause.code });
  const kind = cause instanceof MessagingConnectionError ? "connection" : "other";
  return logic("slackTemporaryLookup", { kind, code: null });
}

class SlackAdapter implements MessagingAdapter {
  readonly platform = "slack" as const;
  readonly #api: SlackWebApi;
  readonly #account: { readonly token: string; readonly origin: string };
  readonly #names = new Map<string, Deferred.Deferred<string, MessagingAdapterError>>();
  readonly #places = new Map<string, Deferred.Deferred<string>>();
  #botUserId = "";

  constructor(token: string, { origin, rateLimited }: MessagingDriverOptions & { origin?: string | undefined }) {
    this.#api = new SlackWebApi({ token, origin, rateLimited });
    this.#account = { token, origin: origin ?? "https://slack.com" };
  }

  readonly #request = <Value>(
    method: keyof SlackRequests,
    kind: string,
    fields: DynamicRecord,
  ): Effect.Effect<Value, MessagingAdapterError> =>
    Effect.suspend(() =>
      slackRequest<{ value: Value }>(method, logic("slackNativeRequest", { kind, ...this.#account, ...fields })),
    ).pipe(Effect.map((reply: { value: Value }) => reply.value));

  readonly identify = Effect.fnUntraced(function* (this: SlackAdapter) {
    const identity = yield* this.#api.identify(SLACK_BOT_SCOPES);
    this.#botUserId = identity.botUserId;
    return identity;
  });

  post(target: MessageTarget, body: MessageBody) {
    return this.#request<string>("writePost", "post", { target, body });
  }

  edit(target: MessageTarget, messageId: string, body: MessageBody) {
    return this.#request<string>("writeEdit", "edit", { target, body, messageId });
  }

  remove(target: MessageTarget, messageId: string) {
    return this.#request("writeRemove", "remove", { target, messageId }).pipe(Effect.asVoid);
  }

  postPrivate(target: MessageTarget, userId: string, text: string) {
    return this.#request("writePostPrivate", "postPrivate", { target, userId, text }).pipe(Effect.asVoid);
  }

  react(target: MessageTarget, messageId: string, reaction: StatusReaction, on: boolean) {
    return this.#request("writeReact", "react", { target, messageId, reaction, on }).pipe(Effect.asVoid);
  }

  addEmoji(target: MessageTarget, messageId: string, emoji: string) {
    return this.#request("writeAddEmoji", "addEmoji", { target, messageId, emoji }).pipe(Effect.asVoid);
  }

  postAnswer(target: MessageTarget, markdown: string, replaceMessageId: string | null) {
    return this.#request<string>("writePostAnswer", "postAnswer", { target, markdown, replaceMessageId });
  }

  upload(target: MessageTarget, files: MessagingAnswerFile[]) {
    return this.#request<string[]>("writeUpload", "upload", { target, files }).pipe(
      Effect.map((skipped: string[]) => ({ skipped, firstId: null })),
    );
  }

  history(channelId: string, threadKey: string, afterId: string | null, beforeId: string) {
    const fields = { botUserId: this.#botUserId, channelId, threadKey, afterId, beforeId };
    return this.#request<ContextEntry[]>("readHistory", "history", fields);
  }

  recent(channelId: string, threadKey: string | null, limit: number) {
    const fields = { botUserId: this.#botUserId, channelId, threadKey, limit };
    return this.#request<ContextEntry[]>("readRecent", "recent", fields).pipe(
      Effect.map((messages: ContextEntry[]) => ({ messages })),
    );
  }

  download(file: InboundFile, destination: string, maxBytes: number) {
    return this.#api.download(file.url, destination, maxBytes);
  }

  readonly authorName = Effect.fnUntraced(function* (this: SlackAdapter, userId: string) {
    const cached = this.#names.get(userId);
    if (cached) return yield* Deferred.await(cached);
    const name = Deferred.makeUnsafe<string, MessagingAdapterError>();
    this.#names.set(userId, name);
    const forget = () => void this.#names.delete(userId);
    yield* Effect.forkDetach(
      slackRequest<{ value: SlackAuthorInfo }>("lookupAuthorName", { ...this.#account, userId }).pipe(
        Effect.map(({ value }: { value: SlackAuthorInfo }) => {
          if (value.temporary) forget();
          return value.name;
        }),
        Effect.catch((failure: MessagingAdapterError) => {
          const { cause } = failure;
          if (!(cause instanceof SlackApiError) || isTemporary(cause)) forget();
          return cause instanceof MessagingConnectionError ? Effect.fail(failure) : Effect.succeed(userId);
        }),
        Effect.flatMap((found: string) => Deferred.succeed(name, found)),
        Effect.catch((failure: MessagingAdapterError) => Deferred.fail(name, failure)),
        Effect.uninterruptible,
      ),
    );
    return yield* Deferred.await(name);
  });

  readonly placeName = Effect.fnUntraced(function* (this: SlackAdapter, channelId: string) {
    const cached = this.#places.get(channelId);
    if (cached) return yield* Deferred.await(cached);
    const name = Deferred.makeUnsafe<string>();
    this.#places.set(channelId, name);
    yield* Effect.forkDetach(
      this.#api.call("conversations.info", { channel: channelId }).pipe(
        Effect.map((payload: DynamicRecord) => logic<string>("slackPlaceName", { channelId, payload })),
        Effect.catch(({ cause }: MessagingAdapterError) => {
          if (isTemporary(cause)) this.#places.delete(channelId);
          return Effect.succeed(channelId);
        }),
        Effect.flatMap((found: string) => Deferred.succeed(name, found)),
        Effect.uninterruptible,
      ),
    );
    return yield* Deferred.await(name);
  });

  places() {
    return this.#request<MessagingPlace[]>("readPlaces", "places", {}).pipe(
      Effect.map((places: MessagingPlace[]) => ({ places })),
    );
  }

  place(placeId: string) {
    return this.#request<MessagingPlace | null>("readPlace", "place", { placeId });
  }

  joinPublicPlaces() {
    return this.#request("readJoinPublicPlaces", "joinPublicPlaces", {}).pipe(Effect.asVoid);
  }

  readonly joinPlace = Effect.fnUntraced(function* (this: SlackAdapter, platformChannelId: string) {
    const fields = { kind: "joinPlace", platformChannelId };
    const { method, params } = logic<{ method: string; params: DynamicRecord }>("slackFallback", fields);
    yield* this.#api.call(method, params).pipe(
      Effect.catch((failure: MessagingAdapterError) =>
        failure.cause instanceof SlackApiError ? Effect.void : Effect.fail(failure),
      ),
    );
  });

  mention(userId: string): string {
    return logic("slackMention", { userId });
  }
}

export const slackDriver = ({ origin, ingress }: SlackDriverOptions = {}): MessagingDriver => ({
  platform: "slack",
  requiredCredential: "botToken",
  createAdapter: (credentials, options) => new SlackAdapter(credentials.botToken ?? "", { ...options, origin }),
  createTransport(_credentials, identity) {
    if (!ingress) throw new Error(sourceText("error.messaging.unsupported"));
    return new SlackEventsTransport({ identity, ingress });
  },
});
