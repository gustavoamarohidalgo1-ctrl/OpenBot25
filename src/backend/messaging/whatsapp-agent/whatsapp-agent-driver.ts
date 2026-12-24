import type {
  MediaType,
  MenuPost,
  OutboundFile,
  WhatsAppAgentRuntimeOptions,
  WhatsAppAgentStatePatch,
} from "./whatsapp-agent-driver-types";

export type { WhatsAppAgentStatePatch } from "./whatsapp-agent-driver-types";


import { stat } from "node:fs/promises";
import { extname } from "node:path";
import type { MessagingConnectionState } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { Effect, Fiber, Result } from "effect";
import catalog from "../../../../native/openbot-native/messages.json";
import type { MessagingRulesContract } from "../../messaging-rust-contract";
import { nativeLibrary, requireNative, requireTruthyNative } from "../../native-request";
import { bridgeValue } from "../../rust-backend";
import { rustLogic } from "../../rust-logic";
import { attachmentType } from "../messaging-catalog";
import { chunkMarkdown } from "../messaging-chunks";
import type { MessagingAnswerFile } from "../messaging-threads";
import * as n0 from "../messaging-types";

import { whatsAppTextNative } from "../whatsapp/whatsapp-native";
import { WHATSAPP_TEXT_LIMIT } from "../whatsapp/whatsapp-render";
import * as n1 from "./whatsapp-agent-api";

const rules = rustLogic<MessagingRulesContract>("messagingRules");
const WHATSAPP_AGENT_THREAD = "dm";
const ANSWER_AFTER_MS = 24 * 60 * 60_000;
const OWNER_UNKNOWN_NOTE =
  "The WhatsApp agent chat is listed after the user sends it a first message in WhatsApp. Tell the user to write to the agent in WhatsApp once.";
const HISTORY_NOTE =
  "WhatsApp gives OpenBot no history of the agent chat. OpenBot has only the messages of this chat that it saw since it started.";
const MEDIA_EXTENSIONS: Record<string, string> = catalog.extensions;
const native = nativeLibrary("messaging/whatsapp/whatsapp-driver");
export const WHATSAPP_AGENT_CREDENTIAL = "whatsappAgentToken";

type WhatsAppAgentDriverStatePayload = {
  instance?: number;
  workspaceId?: string;
  ownerId?: string | null;
  offsetRaw?: string | null;
  offset?: number | null;
  userId?: string;
  entries?: Array<readonly [string, string]>;
  entry?: n0.ContextEntry;
  messageId?: string;
  menu?: MenuPost;
  chatId?: string;
  limit?: number;
  before?: string | null;
  query?: string | null;
  text?: string;
  hasFiles?: boolean;
  previous?: string | null;
  next?: string;
  hasDetail?: boolean;
};

const releaseDriverStates = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "whatsappAgentDriverState.drop", instance });
  } catch {
    return;
  }
});

function callDriverState<T>(op: string, payload: WhatsAppAgentDriverStatePayload): T {
  const encoded = JSON.parse(JSON.stringify({ op, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(encoded)));
}

function createDriverState(owner: WhatsAppAgentRuntime): number {
  const created = bridgeValue({ op: "whatsappAgentDriverState.create" });
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseDriverStates.register(owner, created.instance);
  return created.instance;
}

class WhatsAppAgentConnectionState {
  readonly #state: number;
  readonly #workspaceId: string;
  constructor(state: number, workspaceId: string) {
    this.#state = state;
    this.#workspaceId = workspaceId;
  }
  get ownerId(): string | null {
    return callDriverState<string | null>("whatsappAgentDriverState.ownerGet", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
    });
  }
  setOwnerId(ownerId: string | null): boolean {
    return callDriverState<boolean>("whatsappAgentDriverState.ownerSet", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      ownerId,
    });
  }
  get offset(): number | null {
    return callDriverState<number | null>("whatsappAgentDriverState.offsetGet", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
    });
  }
  setOffset(offset: number | null): boolean {
    return callDriverState<boolean>("whatsappAgentDriverState.offsetSet", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      offset,
    });
  }
  name(userId: string): string | null {
    return callDriverState<string | null>("whatsappAgentDriverState.nameGet", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      userId,
    });
  }
  mergeNames(entries: Array<readonly [string, string]>): void {
    callDriverState<null>("whatsappAgentDriverState.namesMerge", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      entries,
    });
  }
  remember(entry: n0.ContextEntry): void {
    callDriverState<null>("whatsappAgentDriverState.remember", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      entry,
    });
  }
  rememberMenu(messageId: string, menu: MenuPost): void {
    callDriverState<null>("whatsappAgentDriverState.rememberMenu", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      messageId,
      menu,
    });
  }
  deleteMenu(messageId: string): void {
    callDriverState<null>("whatsappAgentDriverState.menuDelete", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      messageId,
    });
  }
  filterRecent(limit: number, before: string | null, query: string | null): n0.ContextEntry[] {
    return callDriverState<n0.ContextEntry[]>("whatsappAgentDriverState.filterRecent", {
      instance: this.#state,
      workspaceId: this.#workspaceId,
      limit,
      before,
      query,
    });
  }
  matchApproval(
    chatId: string,
    text: string,
    hasFiles: boolean,
  ): { decision: "accept" | "decline"; token: string; platformMessageId: string } | null {
    const matched = callDriverState<{ decision: string; token: string; platformMessageId: string } | null>(
      "whatsappAgentDriverState.matchApproval",
      {
        instance: this.#state,
        workspaceId: this.#workspaceId,
        chatId,
        text,
        hasFiles,
      },
    );
    if (!matched || (matched.decision !== "accept" && matched.decision !== "decline")) return null;
    return {
      decision: matched.decision,
      token: matched.token,
      platformMessageId: matched.platformMessageId,
    };
  }
}

export class WhatsAppAgentRuntime {
  readonly origin: string | undefined;
  readonly #state = createDriverState(this);
  #save: ((workspaceId: string, patch: WhatsAppAgentStatePatch) => Effect.Effect<void>) | null = null;
  constructor(options: WhatsAppAgentRuntimeOptions = {}) {
    this.origin = options.origin;
  }
  api(token: string): n1.WhatsAppAgentApi {
    return new n1.WhatsAppAgentApi({ token, origin: this.origin });
  }
  setSave(save: ((workspaceId: string, patch: WhatsAppAgentStatePatch) => Effect.Effect<void>) | null): void {
    this.#save = save;
  }
  state(workspaceId: string, values: Record<string, string>): WhatsAppAgentConnectionState {
    callDriverState<null>("whatsappAgentDriverState.ensureState", {
      instance: this.#state,
      workspaceId,
      ownerId: values.whatsappAgentOwnerId || null,
      offsetRaw: values.whatsappAgentOffset ?? null,
    });
    return new WhatsAppAgentConnectionState(this.#state, workspaceId);
  }
  forget(workspaceId: string): void {
    callDriverState<null>("whatsappAgentDriverState.forget", {
      instance: this.#state,
      workspaceId,
    });
  }
  save(workspaceId: string, patch: WhatsAppAgentStatePatch): Effect.Effect<void> {
    return this.#save ? this.#save(workspaceId, patch) : Effect.void;
  }
}

export const whatsAppAgentWorkspaceId = (token: string): string =>
  requireNative(native.select("text", { op: "workspaceId", token }));

function outboundFile(file: MessagingAnswerFile): OutboundFile {
  const extension = extname(file.name).toLowerCase();
  return requireTruthyNative(
    attachmentType(extension, n1.WHATSAPP_AGENT_LIMITS.imageBytes, n1.WHATSAPP_AGENT_LIMITS.fileBytes) ,
  );
}

function outboundMessage(
  kind: OutboundFile["kind"],
  id: string,
  name: string,
  caption: string,
): n1.WhatsAppAgentOutbound {
  return requireNative(native.decode("whatsAppOutboundMessageNative", { op: "outboundMessage", kind, id, name, caption }));
}

class WhatsAppAgentAdapter implements n0.MessagingAdapter {
  readonly platform = "whatsapp-agent" as const;
  readonly #api: n1.WhatsAppAgentApi;
  readonly #state: WhatsAppAgentConnectionState;
  readonly #workspaceId: string;
  readonly #name: string;
  constructor(api: n1.WhatsAppAgentApi, state: WhatsAppAgentConnectionState, workspaceId: string, name: string) {
    this.#api = api;
    this.#state = state;
    this.#workspaceId = workspaceId;
    this.#name = name;
  }
  identify(): Effect.Effect<n0.ConnectionIdentity, n0.MessagingAdapterError> {
    return Effect.succeed({
      workspaceId: this.#workspaceId,
      workspaceName: this.#name,
      botUserId: "agent",
      appId: "whatsapp-agent",
      missingScopes: [],
    });
  }
  readonly post = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    body: n0.MessageBody,
  ) {
    const text = yield* this.#statusText(body);
    const id = yield* this.#sendText(target, text);
    if (body.buttons?.length) this.#state.rememberMenu(id, { chatId: target.platformChannelId, buttons: body.buttons });
    return id;
  });
  edit(
    target: n0.MessageTarget,
    messageId: string,
    body: n0.MessageBody,
  ): Effect.Effect<string, n0.MessagingAdapterError> {
    if (body.buttons?.length) return this.post(target, body);
    this.#state.deleteMenu(messageId);
    return Effect.succeed(messageId);
  }
  postPrivate(target: n0.MessageTarget, _userId: string, text: string): Effect.Effect<void, n0.MessagingAdapterError> {
    return this.post(target, { text }).pipe(Effect.asVoid);
  }
  react(
    _target: n0.MessageTarget,
    messageId: string,
    reaction: n0.StatusReaction,
    on: boolean,
  ): Effect.Effect<void, n0.MessagingAdapterError> {
    return reaction === "received" && on ? this.#api.markRead(messageId, true) : Effect.void;
  }
  readonly postAnswer = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    markdown: string,
    _replaceMessageId: string | null,
  ) {
    let firstId: string | null = null;
    for (const chunk of yield* this.#chunks(markdown)) {
      const id = yield* this.#sendText(target, chunk);
      firstId ??= id;
    }
    return firstId ?? "";
  });
  readonly upload = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    files: MessagingAnswerFile[],
  ) {
    const skipped: string[] = [];
    let firstId: string | null = null;
    for (const file of files) {
      const sent = yield* Effect.result(this.#sendFile(target, file, ""));
      if (Result.isFailure(sent) || sent.success === null) skipped.push(file.name);
      else firstId ??= sent.success;
    }
    return { skipped, firstId };
  });
  readonly postFileWithText = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    markdown: string,
    file: MessagingAnswerFile,
  ) {
    const chunks = yield* this.#chunks(markdown);
    const caption = chunks.length === 1 ? (chunks[0] ?? "") : "";
    if (!caption || caption.length > n1.WHATSAPP_AGENT_LIMITS.caption || outboundFile(file).kind === "audio")
      return null;
    return yield* this.#sendFile(target, file, caption);
  });
  history(): Effect.Effect<n0.ContextEntry[], n0.MessagingAdapterError> {
    return Effect.succeed([]);
  }
  recent(
    _platformChannelId: string,
    _threadKey: string | null,
    limit: number,
    filter?: n0.HistoryFilter,
  ): Effect.Effect<n0.RecentMessages, n0.MessagingAdapterError> {
    return Effect.sync(() => {
      const messages = this.#state.filterRecent(limit, filter?.before ?? null, filter?.query ?? null);
      return messages.length < limit ? { messages, note: HISTORY_NOTE } : { messages };
    });
  }
  download(file: n0.InboundFile, destination: string, maxBytes: number): Effect.Effect<void, n0.MessagingAdapterError> {
    return this.#api.download(file.url, destination, maxBytes);
  }
  authorName(userId: string): Effect.Effect<string, n0.MessagingAdapterError> {
    return Effect.succeed(this.#state.name(userId) ?? "WhatsApp user");
  }
  placeName(): Effect.Effect<string, n0.MessagingAdapterError> {
    return Effect.succeed(this.#name);
  }
  places(): Effect.Effect<n0.MessagingPlaces, n0.MessagingAdapterError> {
    const ownerId = this.#state.ownerId;
    return Effect.succeed(
      ownerId
        ? { places: [{ id: ownerId, name: this.#name, kind: "chat" }] }
        : { places: [], note: OWNER_UNKNOWN_NOTE },
    );
  }
  directChat(target: n0.MessageTarget): { userId: string; threadKey: string } {
    return { userId: target.platformChannelId, threadKey: WHATSAPP_AGENT_THREAD };
  }
  mention(userId: string): string {
    return this.#state.name(userId) ?? "";
  }
  readonly #sendText = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    text: string,
  ) {
    const to = yield* this.#recipient(target);
    const id = yield* this.#api.send(to, { type: "text", text: { body: text || " " } }, null);
    this.#rememberOwn(id, text);
    return id;
  });
  readonly #sendFile = Effect.fnUntraced(function* (
    this: WhatsAppAgentAdapter,
    target: n0.MessageTarget,
    file: MessagingAnswerFile,
    caption: string,
  ) {
    const kind = outboundFile(file);
    const size = yield* Effect.tryPromise({
      try: () => stat(file.path).then((info) => info.size),
      catch: (cause) => new n0.MessagingAdapterError({ cause }),
    });
    if (size === 0 || size > kind.limit) return null;
    const to = yield* this.#recipient(target);
    const mediaId = yield* this.#api.upload(file.path, file.name, kind.mimeType);
    const id = yield* this.#api.send(to, outboundMessage(kind.kind, mediaId, file.name, caption), null);
    this.#rememberOwn(id, caption || file.name);
    return id;
  });
  #recipient(target: n0.MessageTarget): Effect.Effect<string, n0.MessagingAdapterError> {
    const to = target.platformChannelId || this.#state.ownerId;
    return to ? Effect.succeed(to) : Effect.fail(new n0.MessagingAdapterError({ cause: new Error("no_owner") }));
  }
  #rememberOwn(id: string, text: string): void {
    this.#state.remember({ id, authorName: "OpenBot", text, sentAt: new Date().toISOString() });
  }
  readonly #chunks = Effect.fnUntraced(function* (this: WhatsAppAgentAdapter, markdown: string) {
    const chunks: string[] = [];
    for (const chunk of chunkMarkdown(markdown, WHATSAPP_TEXT_LIMIT)) chunks.push(yield* whatsAppTextNative(chunk));
    return chunks;
  });
  readonly #statusText = Effect.fnUntraced(function* (this: WhatsAppAgentAdapter, body: n0.MessageBody) {
    return rules("agentStatusText", {
      text: yield* whatsAppTextNative(body.text),
      actions: body.buttons?.map((button) => button.action) ?? [],
      approvalMenu: sourceText("status.messaging.whatsappApprovalMenu"),
      stopMenu: sourceText("status.messaging.whatsappStopMenu"),
      limit: n1.WHATSAPP_AGENT_LIMITS.text,
    });
  });
}

interface WhatsAppAgentTransportOptions {
  api: n1.WhatsAppAgentApi;
  runtime: WhatsAppAgentRuntime;
  state: WhatsAppAgentConnectionState;
  workspaceId: string;
}

class WhatsAppAgentTransport implements n0.MessagingTransport {
  readonly #api: n1.WhatsAppAgentApi;
  readonly #runtime: WhatsAppAgentRuntime;
  readonly #state: WhatsAppAgentConnectionState;
  readonly #workspaceId: string;
  #sink: n0.TransportSink | null = null;
  #fiber: Fiber.Fiber<void> | null = null;
  #reported: MessagingConnectionState | null = null;
  constructor(options: WhatsAppAgentTransportOptions) {
    this.#api = options.api;
    this.#runtime = options.runtime;
    this.#state = options.state;
    this.#workspaceId = options.workspaceId;
  }
  start(sink: n0.TransportSink): void {
    this.#sink = sink;
    this.#report("connecting");
    this.#fiber ??= Effect.runFork(this.#poll());
  }
  reconnect(): void {
    const fiber = this.#fiber;
    if (!fiber || !this.#sink) return;
    this.#fiber = null;
    Effect.runFork(Fiber.interrupt(fiber));
    this.#fiber = Effect.runFork(this.#poll());
  }
  readonly stop = Effect.fn("WhatsAppAgentTransport.stop")(function* (this: WhatsAppAgentTransport) {
    this.#sink = null;
    const fiber = this.#fiber;
    this.#fiber = null;
    if (fiber) yield* Fiber.interrupt(fiber);
  });
  #poll(): Effect.Effect<void> {
    return Effect.gen({ self: this }, function* () {
      let failures = 0;
      let waitSeconds = 0;
      for (;;) {
        const page = yield* Effect.result(this.#api.updates(this.#state.offset, waitSeconds));
        if (Result.isSuccess(page)) {
          failures = 0;
          waitSeconds = n1.WHATSAPP_AGENT_LIMITS.pollSeconds;
          this.#report("connected");
          if (page.success) yield* this.#receive(page.success);
          continue;
        }
        const cause = page.failure.cause;
        const step = rules("agentPollFailure", {
          failures,
          invalidToken: cause instanceof n0.MessagingConnectionError,
          pollReplaced: cause instanceof n1.WhatsAppAgentApiError && cause.pollReplaced,
          rateLimited: cause instanceof n1.WhatsAppAgentApiError && cause.rateLimited,
        });
        failures = step.failures;
        if (step.waitMs === null) {
          this.#report(step.report);
          return;
        }
        this.#report(
          step.report,
          step.report === "rate_limited"
            ? { retryAt: new Date(Date.now() + step.waitMs).toISOString() }
            : undefined,
        );
        yield* Effect.sleep(step.waitMs);
      }
    });
  }
  readonly #receive = Effect.fnUntraced(function* (this: WhatsAppAgentTransport, updates: n1.WhatsAppAgentUpdates) {
    this.#state.mergeNames([...updates.names]);
    let ownerChanged = false;
    for (const message of updates.messages) {
      if (this.#state.setOwnerId(message.from)) ownerChanged = true;
      const event = this.#event(message);
      if (event?.type === "message") this.#sink?.message(event.message);
      else if (event?.type === "action") this.#sink?.action(event.action);
    }
    const offsetChanged = this.#state.setOffset(updates.nextOffset);
    const ownerId = this.#state.ownerId;
    if (ownerChanged || offsetChanged)
      yield* this.#runtime.save(this.#workspaceId, {
        offset: updates.nextOffset,
        ...(ownerChanged && ownerId ? { ownerId } : {}),
      });
  });
  #event(
    message: n1.WhatsAppAgentMessage,
  ): { type: "message"; message: n0.InboundMessage } | { type: "action"; action: n0.InboundAction } | null {
    if (message.type === "reaction") return null;
    const sentAt = Number(message.timestamp) * 1_000;
    if (!Number.isFinite(sentAt) || sentAt < Date.now() - ANSWER_AFTER_MS) return null;
    const media = mediaOf(message);
    const files = media ? [inboundFile(media.type, media.payload)] : [];
    const inbound = rules("agentInbound", {
      id: message.id,
      from: message.from,
      body: message.text?.body ?? null,
      caption: media?.payload.caption ?? null,
      files,
      threadKey: WHATSAPP_AGENT_THREAD,
    });
    if (!inbound) return null;
    const { target, text } = inbound.message;
    this.#state.remember({
      id: message.id,
      authorName: this.#state.name(message.from) ?? "WhatsApp user",
      text: inbound.rememberedText,
      sentAt: new Date(sentAt).toISOString(),
      ...(files.length ? { files } : {}),
    });
    const matched = this.#state.matchApproval(message.from, text, files.length > 0);
    if (matched)
      return {
        type: "action",
        action: {
          type: "approval",
          decision: matched.decision,
          token: matched.token,
          actorId: message.from,
          target,
          platformMessageId: matched.platformMessageId,
        },
      };
    return { type: "message", message: inbound.message };
  }
  #report(state: MessagingConnectionState, detail?: { retryAt?: string }): void {
    const report = callDriverState<boolean>("whatsappAgentDriverState.shouldReport", {
      previous: this.#reported,
      next: state,
      hasDetail: Boolean(detail),
    });
    if (!report) return;
    this.#reported = state;
    this.#sink?.state(state, detail);
  }
}

function mediaOf(message: n1.WhatsAppAgentMessage) {
  for (const type of ["image", "audio", "video", "document", "sticker"] as const) {
    const payload = message[type];
    if (payload) return { type, payload };
  }
  return null;
}

const inboundFile = (type: MediaType, payload: n1.WhatsAppAgentMediaPayload): n0.InboundFile =>
  JSON.parse(
    JSON.stringify(
      requireNative(
        native({
          op: "inboundFile",
          type,
          id: payload.id,
          mimeType: payload.mime_type ?? null,
          voice: Boolean(payload.voice),
          filename: payload.filename ?? null,
          extensions: MEDIA_EXTENSIONS,
        }),
      ),
    ),
  );

export interface WhatsAppAgentDriverOptions {
  runtime: WhatsAppAgentRuntime;
}

export function whatsAppAgentDriver(options: WhatsAppAgentDriverOptions): n0.MessagingDriver {
  const { runtime } = options;
  return {
    platform: "whatsapp-agent",
    requiredCredential: WHATSAPP_AGENT_CREDENTIAL,
    createAdapter(credentials) {
      const token = credentials[WHATSAPP_AGENT_CREDENTIAL] ?? "";
      const workspaceId = credentials.whatsappAgentWorkspaceId || whatsAppAgentWorkspaceId(token);
      return new WhatsAppAgentAdapter(
        runtime.api(token),
        runtime.state(workspaceId, credentials),
        workspaceId,
        credentials.chatTitle || "WhatsApp",
      );
    },
    createTransport(credentials, identity) {
      const token = credentials[WHATSAPP_AGENT_CREDENTIAL] ?? "";
      return new WhatsAppAgentTransport({
        api: runtime.api(token),
        runtime,
        state: runtime.state(identity.workspaceId, credentials),
        workspaceId: identity.workspaceId,
      });
    },
  };
}
