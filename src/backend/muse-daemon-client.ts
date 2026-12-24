import { EventEmitter } from "node:events";
import { attachmentMimeTypeForName } from "@openbot/contracts/attachment-files";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { sourceText, sourceTextByKey } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { type Deferred, Effect } from "effect";
import { TurnContext } from "./agent/turn-context";
import { type AgentClient, type AgentProvider, type DiagnosticOrigin, RequestTimeoutError } from "./agent-client";
import { type AgentCliInfo, cliPathEnvironment, cliSpawnTarget } from "./cli";
import type { DaemonError } from "./daemon-frame";
import { runCauseEffect } from "./effect-boundary";
import { LocalMcpBridge, type LocalMcpSession } from "./local-mcp-bridge";
import type {
  McpDropReporter,
  McpEndpointSource,
  McpServerSource,
  McpToolRuntimeSource,
} from "./mcp-provider-shapes";
import { mcpSecretValues, redactMcpValues } from "./mcp-redaction";
import { museMcpConfiguration, readMuseAccount } from "./muse-shared";
import { requireNative } from "./native-request";
import { PendingServerRequests } from "./pending-server-requests";
import type { SpawnTarget } from "./process-confinement";
import {
  type AppServerNotification,
  type AppServerRequest,
  getArray,
  getString,
  type RequestId,
  type ResponseDecoder,
  type RpcError,
  type ThreadItem,
} from "./protocol";
import {
  type ProviderClientOperationError,
  providerCall,
  providerFailure,
  providerSync,
  requiredString,
  toProviderClientOperationError,
} from "./provider-client-effects";
import { type DaemonEvent, daemonBinary, ProviderDaemon } from "./provider-daemon";
import { ProviderDaemonProcess } from "./provider-daemon-process";
import type { ReadProviderHistory } from "./provider-history";
import { readProviderThread } from "./provider-thread-history";
import { hasToolResultShape, isNamespace } from "./provider-tool-shapes";
import { rustRules } from "./rust-logic";
import { createDiagnosticStream } from "./stderr-diagnostics";

const rules = rustRules("clientRules");
const logger = createOpenBotLogger("muse-daemon");
const REQUEST_TIMEOUT_MS = 30_000;
const STOP_LIMIT_MS = 20_000;
const SERVE = ["serve", "--trust-workspace", "--disable-sandbox"];

export interface MuseProviderOptions {
  requestTimeoutMs?: number;
  apiKey(): string | null;
  env?: NodeJS.ProcessEnv;
  extraEnv?: () => Record<string, string>;
  confine?(target: SpawnTarget): SpawnTarget;
  mcpServers?: McpServerSource;
  reportMcpDrops?: McpDropReporter;
  mcpToolRuntimes?: McpToolRuntimeSource;
  mcpEndpoint?: McpEndpointSource;
  readAccount?: () => Effect.Effect<
    { authenticated: boolean; email?: string | null; planType?: string | null },
    ProviderClientOperationError
  >;
  profileGeneration?: boolean;
}

export interface RecursiveToolCheck {
  readonly tool: Deferred.Deferred<string | null>;
  until: number;
}

interface MuseClientEvents {
  notification: [notification: AppServerNotification];
  request: [request: AppServerRequest];
  diagnostic: [message: string, origin?: DiagnosticOrigin];
  exit: [error: Error];
}

interface OpenThread {
  readonly id: string;
  readonly bridge: LocalMcpSession;
  turnId: string | null;
}

class MuseDaemonError extends Error {
  override readonly name = "MuseDaemonError";
  constructor(
    message: string,
    readonly code: number | undefined,
    readonly kind: string | undefined,
  ) {
    super(message);
  }
}

function museError({ kind, message, code, dataKind }: DaemonError<"muse">): Error {
  const key = rules<string | null>("museFailureKey", { kind, message });
  if (key) return new Error(sourceTextByKey(key));
  if (kind === "timeout") return new RequestTimeoutError("Muse", message);
  if (kind === "msp") return new MuseDaemonError(message, code, dataKind);
  if (kind === "protocol") return new MuseDaemonError(message, code, kind);
  return dataKind === undefined ? new Error(message) : Object.assign(new Error(message), { code: dataKind });
}

const museFailure = (key: Parameters<typeof sourceText<"error.provider.museBusy" | "error.provider.museStopped">>[0]) =>
  providerFailure(new Error(sourceText(key)));

function withImageTypes(params: unknown): DynamicRecord {
  const input = getArray(params, "input").map((entry) =>
    isDynamicRecord(entry) && entry.type === "localImage" && isString(entry.path)
      ? { ...entry, mediaType: attachmentMimeTypeForName(entry.path) }
      : entry,
  );
  return { ...(isDynamicRecord(params) ? params : {}), input };
}

class MuseDaemonClient extends EventEmitter<MuseClientEvents> implements AgentClient {
  readonly contextCompaction = "events";
  readonly provider: AgentProvider = "muse";
  readonly turnContext = true;
  readonly imageInput = (): boolean => true;
  readonly #program: string;
  readonly #cli: AgentCliInfo;
  readonly #options: MuseProviderOptions;
  readonly #checks: Map<string, RecursiveToolCheck>;
  readonly #context = new TurnContext();
  readonly #bridge = new LocalMcpBridge();
  readonly #requests = new PendingServerRequests((request) => this.emit("request", request));
  readonly #threads = new Map<string, MuseDaemonClient>();
  readonly #opening = new Set<MuseDaemonClient>();
  readonly #questions = new Map<number, AbortController>();
  readonly #secrets = new Set<string>();
  readonly #held = new Map<string, string>();
  readonly #diagnostics = createDiagnosticStream({
    redact: (text) => this.#redact(text),
    emit: (message) => this.emit("diagnostic", message, { duringStop: this.#stopping }),
  });
  readonly #daemon = new ProviderDaemon({
    profile: "muse",
    child: () => this.#process?.child ?? null,
    closed: () => new Error(sourceText("error.provider.museNotStarted")),
    failure: museError,
  });
  #process: ProviderDaemonProcess | null = null;
  #host: Promise<string> | null = null;
  #thread: OpenThread | null = null;
  #running = false;
  #stopping = false;
  #reportedAccount = false;

  constructor(
    program: string,
    cli: AgentCliInfo,
    options: MuseProviderOptions,
    checks: Map<string, RecursiveToolCheck>,
  ) {
    super();
    this.#program = program;
    this.#cli = cli;
    this.#options = options;
    this.#checks = checks;
  }

  get running(): boolean {
    return this.#running;
  }

  start(): void {
    this.#running = true;
  }

  canReleaseProcess = (): boolean =>
    !this.#thread?.turnId && [...this.#threads.values()].every((thread) => thread.canReleaseProcess());

  notify(): void {}

  respond(id: RequestId, result: unknown): void {
    this.#requests.resolve(id, result);
    for (const thread of this.#threads.values()) thread.respond(id, result);
  }

  respondError(id: RequestId, error: RpcError): void {
    this.#requests.reject(id, error);
    for (const thread of this.#threads.values()) thread.respondError(id, error);
  }

  readonly stop = Effect.fn("MuseDaemonClient.stop")(function* (
    this: MuseDaemonClient,
  ): Effect.fn.Return<void, ProviderClientOperationError> {
    this.#stopping = true;
    this.#running = false;
    this.#requests.rejectAll("Muse stopped.");
    for (const thread of [...this.#threads.values(), ...this.#opening]) yield* thread.stop();
    this.#threads.clear();
    for (const question of this.#questions.values()) question.abort();
    this.#questions.clear();
    this.#thread?.bridge.close();
    const daemon = this.#process;
    if (daemon) yield* Effect.promise(() => daemon.close(this.#daemon.call("stop", {}), STOP_LIMIT_MS));
    this.#process = null;
    this.#diagnostics.flush();
    yield* this.#bridge.close().pipe(toProviderClientOperationError);
    this.#thread = null;
  }, Effect.uninterruptible);

  readonly releaseThread = Effect.fn("MuseDaemonClient.releaseThread")(function* (this: MuseDaemonClient, id: string) {
    const thread = this.#threads.get(id);
    if (!thread) return;
    if (!thread.canReleaseProcess()) return yield* museFailure("error.provider.museBusy");
    yield* thread.stop();
    this.#threads.delete(id);
  });

  readonly request = Effect.fn("MuseDaemonClient.request")(function* <T>(
    this: MuseDaemonClient,
    method: string,
    params: unknown,
    decode: ResponseDecoder<T>,
    timeoutMs?: number,
  ): Effect.fn.Return<T, ProviderClientOperationError> {
    if (!this.running) return yield* museFailure("error.provider.museStopped");
    const result = yield* this.#dispatch(method, params).pipe(
      Effect.timeoutOrElse({
        duration: timeoutMs ?? this.#options.requestTimeoutMs ?? REQUEST_TIMEOUT_MS,
        orElse: () => Effect.fail(providerFailure(new RequestTimeoutError("Muse", method))),
      }),
    );
    return yield* providerSync(() => decode(result));
  });

  readonly #dispatch = Effect.fn("MuseDaemonClient.dispatch")(function* (
    this: MuseDaemonClient,
    method: string,
    params: unknown,
  ): Effect.fn.Return<unknown, ProviderClientOperationError> {
    const thread = this.#threads.get(getString(params, "threadId") ?? "");
    if (thread && method !== "thread/resume") return yield* thread.#dispatch(method, params);
    switch (method) {
      case "initialize":
        yield* this.#ensureHost();
        return {};
      case "account/read":
        return yield* readMuseAccount(this.#options, () => this.#reportAccount());
      case "account/rateLimits/read":
        return { rateLimits: null, rateLimitsByLimitId: null };
      case "plugin/list":
        return { marketplaces: [] };
      case "model/list":
        yield* this.#ensureHost();
        return yield* this.#call("modelList", {});
      case "thread/start":
        return yield* this.#openOwnThread(params, false);
      case "thread/resume":
        return yield* thread ? thread.#openThread(params, true) : this.#openOwnThread(params, true);
      case "thread/read":
        return yield* readProviderThread(this, params);
      case "turn/start":
        return yield* this.#startTurn(params, false);
      case "thread/compact/start":
        return yield* this.#startTurn(params, true);
      case "turn/interrupt":
        yield* this.#threadId(params);
        return yield* this.#call("turnInterrupt", {});
      case "turn/steer":
        yield* this.#threadId(params);
        return yield* this.#call("turnSteer", withImageTypes(params));
      default:
        return yield* providerFailure(new Error(sourceText("error.provider.museMethodUnsupported", { method })));
    }
  });

  #reportAccount(): void {
    if (this.#reportedAccount) return;
    this.#reportedAccount = true;
    this.emit(
      "diagnostic",
      "Muse authentication is not verified. The first model request will check the configured credentials.",
    );
  }

  #call(method: string, params: unknown): Effect.Effect<unknown, ProviderClientOperationError> {
    return providerCall(() => this.#daemon.call(method, params));
  }

  #threadId(params: unknown): Effect.Effect<string, ProviderClientOperationError> {
    return providerSync(() => {
      const id = requiredString(params, "threadId");
      if (this.#thread?.id !== id) throw new Error(sourceText("error.provider.museUnknownSession"));
      return id;
    });
  }

  #ensureHost(): Effect.Effect<string, ProviderClientOperationError> {
    return providerCall(() => {
      this.#host ??= this.#startHost().catch((cause: unknown) => {
        this.#host = null;
        throw cause;
      });
      return this.#host;
    });
  }

  async #startHost(): Promise<string> {
    if (this.#options.profileGeneration) throw new Error(sourceText("error.provider.museProfileUnsupported"));
    const { env = process.env, extraEnv, confine, requestTimeoutMs = REQUEST_TIMEOUT_MS } = this.#options;
    const environment = [env, cliPathEnvironment(this.#cli), extraEnv?.() ?? {}];
    const target = cliSpawnTarget(this.#cli.executable, SERVE);
    const apiKey = this.#options.apiKey();
    if (apiKey) this.#secrets.add(apiKey);
    this.#process ??= this.#startDaemon();
    const daemon = this.#process;
    const host = await this.#daemon.call("ensureHost", {
      target: confine?.(target) ?? target,
      environment,
      apiKey,
      timeoutMs: requestTimeoutMs,
      unsupportedRequest: sourceText("error.provider.museRequestUnsupported"),
    });
    daemon.noteProvider(host);
    return requiredString(host, "sessionId");
  }

  #startDaemon(): ProviderDaemonProcess {
    const daemon = new ProviderDaemonProcess(this.#program, "muse");
    this.#daemon.listen(
      daemon.child,
      logger,
      (event) => this.#receive(event),
      (message) => {
        daemon.endAbandonedProvider();
        this.#process = null;
        this.#daemon.rejectAll(() => new Error(message));
        this.#fail();
      },
    );
    return daemon;
  }

  #fail(): void {
    if (!this.#running) return;
    this.#running = false;
    this.#requests.rejectAll("Muse connection failed.");
    this.emit("exit", new Error(sourceText("error.provider.museConnectionFailed")));
  }

  #redactionValues(): string[] {
    const apiKey = this.#options.apiKey();
    if (apiKey) this.#secrets.add(apiKey);
    const servers = mcpSecretValues(this.#options.mcpServers?.() ?? []);
    return rules<string[]>("museRedactionValues", { secrets: [...this.#secrets, ...servers] });
  }

  #redact(text: string): string {
    return redactMcpValues(redactText(text), this.#redactionValues());
  }

  #redactStreamed(field: string, text: string): string {
    const redacted = this.#redact((this.#held.get(field) ?? "") + text);
    const { shown, held } = rules<{ shown: string; held: string }>("museHoldback", {
      text: redacted,
      secrets: this.#redactionValues(),
    });
    if (held) this.#held.set(field, held);
    else this.#held.delete(field);
    return shown;
  }

  #threadItem(item: DynamicRecord, redact: (text: string, field: string) => string): ThreadItem {
    const texts = Object.entries(isDynamicRecord(item.texts) ? item.texts : {}).map(([field, text]) => [
      field,
      redact(isString(text) ? text : "", field),
    ]);
    return rules<ThreadItem>("museItem", { ...item, texts: Object.fromEntries(texts) });
  }

  #turnItem(item: DynamicRecord, running: boolean): ThreadItem {
    const prefix = `${getString(item, "id")}:`;
    if (!running) for (const field of [...this.#held.keys()]) if (field.startsWith(prefix)) this.#held.delete(field);
    return this.#threadItem(item, (text, field) => {
      if (!running || field === "tool") return this.#redact(text);
      this.#held.delete(prefix + field);
      return this.#redactStreamed(prefix + field, text);
    });
  }

  #turnFailure(reason: string | null, unexplained: boolean): string {
    const message = this.#redact(reason ?? sourceText("error.provider.museTurnFailed"));
    const hasApiKey = Boolean(this.#options.apiKey());
    const failure = rules<{ key: string; detail: string } | null>("museTurnFailure", {
      message,
      unexplained,
      hasApiKey,
    });
    return failure ? sourceTextByKey(failure.key, { detail: failure.detail }) : message;
  }

  #receive({ event, params }: DaemonEvent<"muse">): void {
    if (event === "diagnostic") return this.#diagnostics.push(params.chunk);
    if (event === "exit") return this.#fail();
    const thread = this.#thread;
    if (!thread || this.#stopping) return;
    const threadId = thread.id;
    const publish = (method: string, fields: DynamicRecord) =>
      this.emit("notification", { method, params: { threadId, ...fields } });
    switch (event) {
      case "turn":
        this.#held.clear();
        thread.turnId = params.method === "turn/started" ? params.turnId : null;
        if (params.resend) this.#context.resend(threadId);
        publish(params.method, { turn: { id: params.turnId, status: params.status } });
        return;
      case "item":
        publish(params.running ? "item/started" : "item/completed", {
          turnId: params.turnId,
          item: this.#turnItem(params.item, params.running),
        });
        return;
      case "delta": {
        const { method, turnId, itemId } = params;
        const delta = this.#redactStreamed(`${itemId}:${params.field}`, params.delta);
        if (delta) publish(method, { turnId, itemId, delta, summaryIndex: 0 });
        return;
      }
      case "turnError":
        publish("error", {
          turnId: params.turnId,
          error: { message: this.#turnFailure(params.message, params.unexplained) },
          willRetry: false,
        });
        return;
      case "usage":
        publish("openbot/usage", params);
        return;
      case "compacted":
        this.#context.noteCompaction(threadId);
        return;
      case "question":
        void this.#ask(thread, params.requestId, params.method, params.params);
        return;
      case "questionEnded":
        this.#questions.get(params.requestId)?.abort();
        this.#questions.delete(params.requestId);
    }
  }

  async #ask({ id, turnId }: OpenThread, requestId: number, method: string, params: DynamicRecord): Promise<void> {
    const question = new AbortController();
    this.#questions.set(requestId, question);
    try {
      const request = { threadId: id, turnId: turnId ?? undefined, ...params };
      const result = await runCauseEffect(this.#requests.call(method, request, question.signal));
      this.#daemon.send({ method: "answer", params: { requestId, result: result ?? null } });
    } catch {
      this.#daemon.send({ method: "answer", params: { requestId } });
    }
  }

  readonly #openThread = Effect.fn("MuseDaemonClient.openThread")(function* (
    this: MuseDaemonClient,
    params: unknown,
    resume: boolean,
  ) {
    const newId = yield* this.#ensureHost();
    const id = resume ? yield* providerSync(() => requiredString(params, "threadId")) : newId;
    if (this.#thread?.id === id) {
      yield* this.#call("threadUpdate", params);
      this.#context.set(id, params, true);
      return { thread: { id } };
    }
    yield* providerSync(() => requiredString(params, "cwd"));
    const bridge = yield* this.#bridge
      .createSession(
        id,
        getArray(params, "dynamicTools").filter(isNamespace),
        () => this.#thread?.turnId ?? null,
        (tool, signal, detachAfterMs) => this.#callTool(tool, signal, detachAfterMs),
      )
      .pipe(toProviderClientOperationError);
    return yield* Effect.gen({ self: this }, function* () {
      const mcpServers = yield* museMcpConfiguration(this.#options, params, bridge, this.#secrets, this.#checks);
      this.#thread = { id, bridge, turnId: null };
      yield* this.#call("threadStart", { sessionId: id, resume, params, mcpServers });
      this.#context.set(id, params, resume);
      return { thread: { id } };
    }).pipe(
      Effect.onError(() =>
        Effect.sync(() => {
          bridge.close();
          this.#thread = null;
        }),
      ),
    );
  });

  readonly #callTool = Effect.fn("MuseDaemonClient.callTool")(function* (
    this: MuseDaemonClient,
    tool: unknown,
    signal?: AbortSignal,
    detachAfterMs?: number,
  ) {
    const result = yield* this.#requests.call("item/tool/call", tool, signal, detachAfterMs);
    if (hasToolResultShape(result)) return result;
    return yield* providerFailure(new Error(sourceText("error.provider.museInvalidToolResult")));
  });

  readonly #openOwnThread = Effect.fn("MuseDaemonClient.openOwnThread")(function* (
    this: MuseDaemonClient,
    params: unknown,
    resume: boolean,
  ) {
    const thread = new MuseDaemonClient(this.#program, this.#cli, this.#options, this.#checks);
    thread.on("notification", (notification) => this.emit("notification", notification));
    thread.on("request", (request) => this.emit("request", request));
    thread.on("diagnostic", (message, origin) => this.emit("diagnostic", message, origin));
    thread.once("exit", () => this.#fail());
    thread.start();
    this.#opening.add(thread);
    const opened = yield* thread.#openThread(params, resume).pipe(
      Effect.tap(() => (this.#stopping ? Effect.fail(museFailure("error.provider.museStopped")) : Effect.void)),
      Effect.onError(() => thread.stop().pipe(Effect.ignore)),
      Effect.ensuring(Effect.sync(() => this.#opening.delete(thread))),
    );
    this.#threads.set(opened.thread.id, thread);
    return opened;
  });

  readonly #startTurn = Effect.fn("MuseDaemonClient.startTurn")(function* (
    this: MuseDaemonClient,
    params: unknown,
    compact: boolean,
  ) {
    const id = yield* this.#threadId(params);
    const turn = yield* this.#call("turnPrepare", { compact, params: withImageTypes(params) });
    const prepared = isDynamicRecord(turn) ? turn : {};
    if (prepared.resend === true) this.#context.resend(id);
    this.#context.noteStop(id, params);
    const blocks = compact ? [] : this.#context.take(id, prepared.slashCommand === true);
    const { call } = prepared;
    return yield* this.#call("turnStart", { call, blocks }).pipe(
      Effect.onInterrupt(() => this.#call("turnAbandon", { call }).pipe(Effect.ignore)),
    );
  });

  readonly readHistory: ReadProviderHistory = Effect.fn("MuseDaemonClient.readHistory")(
    function* (this: MuseDaemonClient, request, consume) {
      const thread = this.#threads.get(request.threadId);
      if (thread) return yield* thread.readHistory(request, consume);
      yield* this.#ensureHost();
      const history = yield* this.#call("openHistory", request);
      const next = Effect.gen({ self: this }, function* () {
        const reply = yield* this.#call("nextHistory", history);
        const turn = isDynamicRecord(reply) && isDynamicRecord(reply.turn) ? reply.turn : null;
        if (!turn) return false;
        const status = getString(turn, "status");
        return yield* consume({
          turnId: getString(turn, "turnId") ?? "",
          ...(status ? { status } : {}),
          items: getArray(turn, "items")
            .filter(isDynamicRecord)
            .map((item) => this.#threadItem(item, (text) => this.#redact(text))),
          complete: true,
        });
      });
      yield* next.pipe(
        Effect.repeat({ while: (more) => more }),
        Effect.ensuring(this.#call("closeHistory", history).pipe(Effect.ignore)),
      );
    },
  );
}

export function createMuseAgentClient(
  cli: AgentCliInfo,
  options: MuseProviderOptions,
  checks = new Map<string, RecursiveToolCheck>(),
): AgentClient {
  return new MuseDaemonClient(requireNative(daemonBinary("muse") ?? undefined), cli, options, checks);
}
