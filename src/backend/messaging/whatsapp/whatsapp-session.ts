import type {
  AckResult,
  UpsertListener,
  WhatsAppAck,
  WhatsAppSessionOptions,
  WhatsAppSessionState,
  WhatsAppSocketFactory,
} from "./whatsapp-session-types";

export type { WhatsAppSessionState, WhatsAppSocketFactory } from "./whatsapp-session-types";

import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger } from "@openbot/logging";
import type { WhatsAppAuthStore } from "@openbot/whatsapp/auth-store";
import * as n0 from "@openbot/whatsapp/baileys";
import { Effect } from "effect";
import { requireNative } from "../../native-request";
import { bridgeValue } from "../../rust-backend";
import * as n1 from "../messaging-types";
import type { WhatsAppUpsertWindow } from "./whatsapp-events";
import { callNative as call, sessionReply } from "./whatsapp-session-native";

const logger = createOpenBotLogger("whatsapp");


export interface WhatsAppSocket {
  ev: { on<T extends keyof n0.BaileysEventMap>(event: T, listener: (arg: n0.BaileysEventMap[T]) => void): void };
  ws: {
    on(event: "frame", listener: () => void): unknown;
    on(event: typeof MESSAGE_ACK, listener: (node: WhatsAppAck) => void): unknown;
    on(event: typeof NODE_HANDLING, listener: (node: n0.BinaryNode, started: boolean) => void): unknown;
  };
  user?: { id: string } | undefined;
  sendMessage(
    jid: string,
    content: n0.AnyMessageContent,
    options?: n0.MiscMessageGenerationOptions,
  ): Promise<n0.WAMessage | undefined>;
  requestPairingCode(phoneNumber: string): Promise<string>;
  logout(): Promise<void>;
  end(error: Error | undefined): void;
  groupFetchAllParticipating(): Promise<{ [jid: string]: n0.GroupMetadata }>;
  groupMetadata(jid: string): Promise<n0.GroupMetadata>;
  onWhatsApp(...phoneNumbers: string[]): Promise<Array<{ jid: string; exists: boolean }> | undefined>;
  updateMediaMessage(message: n0.WAMessage): Promise<n0.WAMessage>;
  signalRepository: {
    lidMapping: { getPNForLID(lid: string): Promise<string | null>; getLIDForPN(pn: string): Promise<string | null> };
  };
}
export const MESSAGE_ACK = "CB:ack,class:message";
export const NODE_HANDLING = "openbot:node";
const VERSION_TIMEOUT_MS = 5_000;
const WATCHDOG_INTERVAL_MS = 15_000;
const SEND_DEADLINE_MS = 5 * 60_000;
const ACK_WAIT_MS = 10_000;
const LID_WAIT_MS = 5_000;
const GROUP_CACHE_MS = 5 * 60_000;
const CHAT_PACING_MS = 1_000;
const VERSION_META = "wa-version";
const UNREAD_LIMIT = 200;
const releaseWhatsAppSessionState = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "whatsappSessionState.drop", instance });
  } catch {
    return;
  }
});

type WhatsAppSessionStatePayload = {
  instance?: number;
  value?: string;
  browserName?: string;
  started?: boolean;
  openedAt?: number;
  historySentAtOpen?: boolean;
  now?: number;
  at?: number;
  jid?: string;
  maxAgeMs?: number;
  metadata?: n0.GroupMetadata;
  entries?: n0.GroupMetadata[];
  pacingMs?: number;
  random?: number;
  limit?: number;
  event?: { messages: n0.WAMessage[]; type: string };
};

function waSessionState(op: string, payload: WhatsAppSessionStatePayload = {}) {
  const encoded = JSON.parse(JSON.stringify({ op: `whatsappSessionState.${op}`, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return bridgeValue(encoded);
}

function createWhatsAppSessionState(owner: WhatsAppSession): number {
  const created = waSessionState("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseWhatsAppSessionState.register(owner, created.instance);
  return created.instance;
}

export class WhatsAppSession {
  readonly #bridge = createWhatsAppSessionState(this);
  readonly #store: WhatsAppAuthStore;
  readonly #createSocket: WhatsAppSocketFactory;
  readonly #makeSignalRepository: n0.SocketConfig["makeSignalRepository"];
  #pairing: boolean;
  readonly #fetchVersion: () => Promise<n0.WAVersion | null>;
  readonly #now: () => number;
  readonly #readOnly: (jid: string) => boolean;
  readonly #stateListeners = new Set<(state: WhatsAppSessionState) => void>();
  readonly #upsertListeners = new Set<UpsertListener>();
  readonly #qrListeners = new Set<(qr: string) => void>();
  readonly #openWaiters = new Set<() => void>();
  readonly #acks = new Map<string, (result: AckResult) => void>();
  readonly #chatQueues = new Map<string, Promise<unknown>>();
  readonly #handling = new Map<n0.BinaryNode, number>();
  #socket: WhatsAppSocket | null = null;
  #state: WhatsAppSessionState = "stopped";
  #retryTimer: ReturnType<typeof setTimeout> | null = null;
  #watchdog: ReturnType<typeof setInterval> | null = null;
  #version: n0.WAVersion | null = null;
  #handle: number;
  constructor(options: WhatsAppSessionOptions) {
    this.#store = options.store;
    this.#createSocket = options.createSocket;
    this.#makeSignalRepository = options.makeSignalRepository;
    this.#pairing = options.pairing ?? false;
    this.#fetchVersion = options.fetchVersion ?? webVersion;
    this.#now = options.now ?? Date.now;
    this.#readOnly = options.readOnly ?? (() => false);
    this.#handle = sessionReply("sessionCreate", { pairing: this.#pairing }).handle;
  }
  #wCall(op: string, payload: WhatsAppSessionStatePayload = {}) {
    return waSessionState(op, { instance: this.#bridge, ...payload });
  }
  #isStarted(): boolean {
    return this.#wCall("isStarted") === true;
  }
  #browserName(): string {
    const value = this.#wCall("browserName");
    return typeof value === "string" ? value : "OpenBot";
  }
  #lastFrameAt(): number {
    const value = this.#wCall("lastFrameAt");
    return typeof value === "number" ? value : 0;
  }
  #groupGet(jid: string): n0.GroupMetadata | undefined {
    const raw = this.#wCall("groupGet", { jid, now: this.#now(), maxAgeMs: GROUP_CACHE_MS });
    return raw === null ? undefined : JSON.parse(JSON.stringify(raw));
  }
  get state(): WhatsAppSessionState {
    return this.#state;
  }
  get openedAt(): number {
    const value = this.#wCall("openedAt");
    return typeof value === "number" ? value : 0;
  }
  upsertWindow(): WhatsAppUpsertWindow {
    return JSON.parse(JSON.stringify(this.#wCall("upsertWindow", { now: this.#now() })));
  }
  get store(): WhatsAppAuthStore {
    return this.#store;
  }
  socket(): WhatsAppSocket | null {
    return this.#state === "open" ? this.#socket : null;
  }
  onState(listener: (state: WhatsAppSessionState) => void): () => void {
    this.#stateListeners.add(listener);
    return () => this.#stateListeners.delete(listener);
  }
  onUpsert(listener: UpsertListener): () => void {
    this.#upsertListeners.add(listener);
    const pending: Array<{ messages: n0.WAMessage[]; type: string }> = JSON.parse(
      JSON.stringify(this.#wCall("unreadDrain")),
    );
    for (const event of pending) listener(event);
    return () => this.#upsertListeners.delete(listener);
  }
  finishPairing(): void {
    this.#pairing = false;
    requireNative(call({ op: "sessionFinishPairing", handle: this.#handle }));
  }
  onQr(listener: (qr: string) => void): () => void {
    this.#qrListeners.add(listener);
    return () => this.#qrListeners.delete(listener);
  }
  start(options: { codeLink?: boolean } = {}): void {
    const native = sessionReply("sessionStart", { handle: this.#handle, linked: this.#store.linked, codeLink: options.codeLink === true });
    if (!native.connect) return;
    this.#wCall("start", { browserName: native.browserName });
    this.#setState(native.state);
    void this.#connect();
  }
  reconnect(): void {
    const native = sessionReply("sessionReconnect", { handle: this.#handle });
    if (!native.accepted) return;
    this.#dropSocket();
    this.#setState(native.state);
    void this.#connect();
  }
  readonly stop = Effect.fn("WhatsAppSession.stop")(function* (this: WhatsAppSession) {
    yield* Effect.sync(() => {
      const native = sessionReply("sessionStop", { handle: this.#handle });
      this.#wCall("setStarted", { started: false });
      this.#dropSocket();
      this.#setState(native.state);
      for (const wake of [...this.#openWaiters]) wake();
    });
  });
  readonly requestPairingCode = Effect.fn("WhatsAppSession.requestPairingCode")(function* (
    this: WhatsAppSession,
    phoneNumber: string,
  ) {
    const socket = this.#socket;
    if (!socket) return yield* new n1.MessagingAdapterError({ cause: new Error("not_connected") });
    return yield* Effect.tryPromise({
      try: () => socket.requestPairingCode(phoneNumber),
      catch: (cause) => new n1.MessagingAdapterError({ cause }),
    });
  });
  readonly logout = Effect.fn("WhatsAppSession.logout")(function* (this: WhatsAppSession) {
    const socket = this.socket();
    this.#wCall("setStarted", { started: false });
    const native = sessionReply("sessionStop", { handle: this.#handle });
    if (socket)
      yield* Effect.tryPromise({ try: () => socket.logout(), catch: (cause) => cause }).pipe(
        Effect.catch(() => Effect.void),
      );
    this.#dropSocket();
    this.#setState(native.state);
  });
  isOwnPost(messageId: string): boolean {
    return requireNative(
      call.select(
        "boolean",
        {
          op: "sessionIsOwnPost",
          handle: this.#handle,
          messageId,
          now: this.#now(),
          hasOutbound: this.#store.hasOutbound(messageId),
          postOwn: this.#store.getPost(messageId)?.own === true,
        },
        "value",
      ),
    );
  }
  send(
    jid: string,
    content: n0.AnyMessageContent,
    options?: n0.MiscMessageGenerationOptions,
  ): Effect.Effect<n0.WAMessage, n1.MessagingAdapterError> {
    return Effect.gen({ self: this }, function* () {
      const needsConfirmation = yield* n1.WhatsAppPostNeedsConfirmation;
      return yield* Effect.tryPromise({
        try: () => this.#queue(jid, () => this.#sendNow(jid, content, needsConfirmation, options)),
        catch: (cause) => new n1.MessagingAdapterError({ cause }),
      });
    });
  }
  readonly groupMetadata = Effect.fn("WhatsAppSession.groupMetadata")(function* (this: WhatsAppSession, jid: string) {
    const cached = this.#groupGet(jid);
    if (cached) return cached;
    const socket = this.socket();
    if (!socket) return yield* new n1.MessagingAdapterError({ cause: new Error("not_connected") });
    const metadata = yield* Effect.tryPromise({
      try: () => socket.groupMetadata(jid),
      catch: (cause) => new n1.MessagingAdapterError({ cause }),
    });
    this.#wCall("groupSet", { jid, metadata, at: this.#now() });
    return metadata;
  });
  readonly registered = Effect.fn("WhatsAppSession.registered")(function* (
    this: WhatsAppSession,
    numbers: readonly string[],
  ) {
    const socket = this.socket();
    if (!socket) return yield* new n1.MessagingAdapterError({ cause: new Error("not_connected") });
    const found = yield* Effect.tryPromise({
      try: () => socket.onWhatsApp(...numbers),
      catch: (cause) => new n1.MessagingAdapterError({ cause }),
    });
    if (!found) return null;
    return found.filter((result) => result.exists).map((result) => n0.jidNormalizedUser(result.jid));
  });
  readonly groups = Effect.fn("WhatsAppSession.groups")(function* (this: WhatsAppSession) {
    const socket = this.socket();
    if (!socket) return yield* new n1.MessagingAdapterError({ cause: new Error("not_connected") });
    const all = yield* Effect.tryPromise({
      try: () => socket.groupFetchAllParticipating(),
      catch: (cause) => new n1.MessagingAdapterError({ cause }),
    });
    const at = this.#now();
    this.#wCall("groupSetMany", { entries: Object.values(all), at });
    return Object.values(all);
  });
  async #connect(): Promise<void> {
    if (!this.#isStarted()) return;
    const version = await this.#waVersion();
    if (!this.#isStarted() || this.#socket) return;
    const socket = this.#createSocket({
      ...sessionReply("socketConfig"),
      auth: { creds: this.#store.creds, keys: n0.makeCacheableSignalKeyStore(this.#store.state.keys, baileysLogger) },
      makeSignalRepository: this.#makeSignalRepository,
      logger: baileysLogger,
      version,
      browser: n0.Browsers.macOS(this.#browserName()),
      shouldSyncHistoryMessage: ({ syncType }) =>
        requireNative(call.select("boolean", { op: "historySyncKept", syncType: syncType ?? null }, "value")),
      getMessage: async (key) => (key.id ? this.#store.getOutbound(key.id) : undefined),
      cachedGroupMetadata: async (jid) => this.#groupGet(jid),
    });
    this.#socket = socket;
    this.#wCall("setLastFrameAt", { at: this.#now() });
    socket.ev.on("creds.update", (update) => {
      if (this.#socket !== socket) return;
      Object.assign(this.#store.creds, update);
      this.#store.saveCreds();
    });
    socket.ev.on("connection.update", (update) => this.#update(socket, update));
    socket.ev.on("messages.upsert", (event) => {
      if (this.#socket !== socket || (this.#pairing && !this.#store.linked)) return;
      if (this.#upsertListeners.size === 0) {
        this.#wCall("unreadPush", { event, limit: UNREAD_LIMIT });
        return;
      }
      for (const listener of this.#upsertListeners) listener(event);
    });
    socket.ws.on("frame", () => {
      if (this.#socket === socket) this.#wCall("setLastFrameAt", { at: this.#now() });
    });
    socket.ws.on(MESSAGE_ACK, (node) => {
      if (this.#socket === socket && node.attrs.id) this.#acks.get(node.attrs.id)?.({ error: node.attrs.error });
    });
    socket.ws.on(NODE_HANDLING, (node, started) => {
      if (this.#socket !== socket) return;
      if (started === true) this.#handling.set(node, this.#now());
      else this.#handling.delete(node);
    });
  }
  #update(socket: WhatsAppSocket, update: Partial<n0.ConnectionState>): void {
    const native = sessionReply("sessionUpdate", { handle: this.#handle,
      socketSame: this.#socket === socket,
      hasQr: Boolean(update.qr),
      connectionOpen: update.connection === "open",
      connectionClose: update.connection === "close",
      error: update.lastDisconnect?.error ?? null,
      linked: this.#store.linked,
      now: this.#now(),
      random: Math.random(),
    });
    if (native.ignore) return;
    this.#wCall("setStarted", { started: native.started });
    if (native.handleQr && update.qr) for (const listener of this.#qrListeners) listener(update.qr);
    if (native.open) {
      this.#wCall("recordOpen", { openedAt: native.openedAt, historySentAtOpen: native.historySentAtOpen });
      this.#startWatchdog();
      this.#setState(native.state);
      for (const wake of [...this.#openWaiters]) wake();
      return;
    }
    if (!native.close) return;
    this.#dropSocket();
    const error = update.lastDisconnect?.error;
    logger.warn("A WhatsApp socket closed.", {
      code: native.code,
      decision: native.decision,
      reason: fixedText(error instanceof Error ? error.message : undefined),
    });
    if (native.action === "none") return;
    if (native.action === "retry") {
      this.#setState(native.state);
      this.#retryTimer = setTimeout(() => {
        this.#retryTimer = null;
        void this.#connect();
      }, native.delay);
      this.#retryTimer.unref?.();
      return;
    }
    this.#setState(native.state);
    if (native.action === "connect") void this.#connect();
  }
  #startWatchdog(): void {
    if (this.#watchdog) return;
    this.#watchdog = setInterval(() => {
      const oldest = this.#handling.values().next();
      const native = sessionReply("sessionWatchdog", { handle: this.#handle, now: this.#now(), lastFrameAt: this.#lastFrameAt(), oldestAt: oldest.done ? null : oldest.value });
      if (native.action === "none") return;
      if (native.action === "silent") {
        logger.warn("A WhatsApp socket went silent; reconnecting.");
        this.reconnect();
        return;
      }
      logger.warn("A WhatsApp socket stopped delivering messages.", {
        reason: "message_stalled",
        action: native.action,
      });
      if (native.action === "stop") {
        this.#dropSocket();
        this.#setState(native.state);
      } else this.reconnect();
    }, WATCHDOG_INTERVAL_MS);
    this.#watchdog.unref?.();
  }
  #dropSocket(): void {
    if (this.#retryTimer) clearTimeout(this.#retryTimer);
    this.#retryTimer = null;
    if (this.#watchdog) clearInterval(this.#watchdog);
    this.#watchdog = null;
    this.#handling.clear();
    const socket = this.#socket;
    this.#socket = null;
    if (!socket) return;
    for (const finish of this.#acks.values()) finish("closed");
    try {
      socket.end(undefined);
    } catch {}
  }
  #setState(state: string): void {
    const next = sessionStateOf(state);
    if (this.#state === next) return;
    this.#state = next;
    for (const listener of this.#stateListeners) listener(this.#state);
  }
  async #waVersion(): Promise<n0.WAVersion> {
    if (this.#version) return this.#version;
    const cached: n0.WAVersion | null = JSON.parse(
      requireNative(call.select("text", { op: "parseVersion", text: this.#store.getMeta(VERSION_META) ?? null })),
    );
    const fetched = await this.#fetchVersion().catch(() => null);
    const version = fetched ?? cached ?? n0.DEFAULT_CONNECTION_CONFIG.version;
    if (fetched) this.#store.setMeta(VERSION_META, JSON.stringify(version));
    this.#version = version;
    return version;
  }
  #queue<A>(jid: string, work: () => Promise<A>): Promise<A> {
    const previous = this.#chatQueues.get(jid) ?? Promise.resolve();
    const next = previous.catch(() => undefined).then(work);
    this.#chatQueues.set(jid, next);
    const forget = () => {
      if (this.#chatQueues.get(jid) === next) this.#chatQueues.delete(jid);
    };
    next.then(forget, forget);
    return next;
  }
  async #sendNow(
    jid: string,
    content: n0.AnyMessageContent,
    needsConfirmation: boolean,
    options?: n0.MiscMessageGenerationOptions,
  ): Promise<n0.WAMessage> {
    let messageId = options?.messageId;
    const deadline = this.#now() + SEND_DEADLINE_MS;
    for (let attempt = 1; ; attempt += 1) {
      const socket = await this.#openSocket(deadline);
      const address =
        requireNative(call.select("nullableText", { op: "sessionPostChat", handle: this.#handle, content }, "value")) ??
        (await this.#address(socket, jid));
      const gapRaw = this.#wCall("sendGapMs", {
        jid,
        now: this.#now(),
        pacingMs: CHAT_PACING_MS,
        random: Math.random(),
      });
      const gap = typeof gapRaw === "number" ? gapRaw : 0;
      if (gap > 0) await new Promise((resume) => setTimeout(resume, gap));
      if (this.#readOnly(jid)) throw new Error("place_read_only");
      messageId ??= n0.generateMessageIDV2(socket.user?.id);
      requireNative(call({ op: "sessionRememberEcho", handle: this.#handle, messageId, now: this.#now() }));
      const prepared = JSON.parse(
        JSON.stringify(
          requireNative(
            call({ op: "sessionSendContent", content, jid, address, quotedKey: options?.quoted?.key ?? null }),
          ).value,
        ),
      );
      const ack = this.#ackOf(messageId);
      try {
        const sent = await socket.sendMessage(address, prepared.content, {
          ...options,
          ...(options?.quoted ? { quoted: { ...options.quoted, key: prepared.key } } : {}),
          messageId,
        });
        this.#wCall("recordSend", { jid, at: this.#now() });
        if (!sent?.key.id) throw new Error("no_message_id");
        const result = await ack.wait();
        const native = sessionReply("sessionSendOutcome", { handle: this.#handle,
          result,
          attempt,
          needsConfirmation,
          socketSame: this.#socket === socket,
          acksSize: this.#acks.size,
          messageId,
          address,
          isPn: n0.isPnUser(jid),
        });
        if (native.reconnect) {
          logger.warn("A WhatsApp socket stopped delivering messages.", {
            reason: "post_unconfirmed",
            action: "reconnect",
          });
          this.reconnect();
        }
        if (native.action === "retry") continue;
        if (native.action === "refused") throw new n1.WhatsAppRefusedError(native.error ?? "");
        if (native.action === "not_confirmed") throw new Error("not_confirmed");
        if (native.persist) {
          if (sent.message) this.#store.putOutbound(sent.key.id, sent.message);
        }
        if (native.action === "unconfirmed") throw new n1.WhatsAppPostUnconfirmed(sent.key.id);
        return sent;
      } finally {
        ack.cancel();
      }
    }
  }
  async #address(socket: WhatsAppSocket, jid: string): Promise<string> {
    if (
      !requireNative(
        call.select(
          "boolean",
          {
            op: "sessionAddressLookup",
            handle: this.#handle,
            jid,
            isPn: n0.isPnUser(jid),
            selfSame: Boolean(socket.user && n0.jidNormalizedUser(socket.user.id) === jid),
            now: this.#now(),
          },
          "value",
        ),
      )
    )
      return jid;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const lid = await Promise.race([
      socket.signalRepository.lidMapping.getLIDForPN(jid).catch(() => undefined),
      new Promise<undefined>((resolve) => {
        const wait = setTimeout(() => resolve(undefined), LID_WAIT_MS);
        wait.unref?.();
        timer = wait;
      }),
    ]).finally(() => clearTimeout(timer));
    const native = JSON.parse(
      JSON.stringify(
        requireNative(
          call({
            op: "sessionAddressResult",
            handle: this.#handle,
            jid,
            now: this.#now(),
            lid: typeof lid === "string" ? lid : null,
            timedOut: lid === undefined,
          }),
        ),
      ),
    );
    if (native.warn) logger.warn("WhatsApp: no LID for a contact in time; the post goes to the phone number.");
    return native.address;
  }
  #ackOf(messageId: string): { wait: () => Promise<AckResult>; cancel: () => void } {
    let finish: (result: AckResult) => void = () => undefined;
    const promise = new Promise<AckResult>((resolve) => {
      finish = resolve;
    });
    let timer: ReturnType<typeof setTimeout> | undefined;
    this.#acks.set(messageId, finish);
    return {
      wait: () => {
        timer = setTimeout(() => finish("timeout"), ACK_WAIT_MS);
        timer.unref?.();
        return promise;
      },
      cancel: () => {
        clearTimeout(timer);
        if (this.#acks.get(messageId) === finish) this.#acks.delete(messageId);
      },
    };
  }
  async #openSocket(deadline: number): Promise<WhatsAppSocket> {
    for (;;) {
      const socket = this.socket();
      if (socket) return socket;
      if (!this.#isStarted() || this.#now() >= deadline) throw new Error("not_connected");
      await new Promise<void>((resume) => {
        const wake = () => {
          clearTimeout(timer);
          this.#openWaiters.delete(wake);
          resume();
        };
        const timer = setTimeout(wake, Math.max(0, deadline - this.#now()));
        this.#openWaiters.add(wake);
      });
    }
  }
}
async function webVersion(): Promise<n0.WAVersion | null> {
  const result = await n0.fetchLatestWaWebVersion({ signal: AbortSignal.timeout(VERSION_TIMEOUT_MS) });
  return result.isLatest ? result.version : null;
}
const baileysLogger: n0.SocketConfig["logger"] = {
  level: "warn",
  child: () => baileysLogger,
  trace: () => undefined,
  debug: () => undefined,
  info: () => undefined,
  warn: (object, message) => logger.warn(`WhatsApp: ${fixedText(object, message)}`),
  error: (object, message) => logger.error(`WhatsApp: ${fixedText(object, message)}`),
};
function fixedText(object: unknown, message?: string): string {
  const text = typeof message === "string" ? message : typeof object === "string" ? object : "event";
  const reason =
    text === "failed to decrypt message" &&
    typeof object === "object" &&
    object !== null &&
    "err" in object &&
    object.err instanceof Error
      ? object.err.message
      : null;
  return requireNative(call.select("text", { op: "fixedText", text, reason }, "value"));
}

function sessionStateOf(value: string): WhatsAppSessionState {
  const normalized = waSessionState("sessionStateOf", { value });
  switch (normalized) {
    case "connecting":
    case "open":
    case "reconnecting":
    case "failing":
    case "logged_out":
    case "replaced":
    case "unreachable":
    case "stopped":
      return normalized;
    default:
      return "stopped";
  }
}
