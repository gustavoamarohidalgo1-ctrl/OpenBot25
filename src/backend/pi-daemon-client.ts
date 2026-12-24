import { type ChildProcess, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { agentProviderName, type KeyOnlyProviderId } from "@openbot/contracts/agent-providers";
import { type DynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, type LogValue, redactSecrets, redactText } from "@openbot/logging";
import { classifyFailure } from "@openbot/telemetry";
import { Cause, Effect, Exit, Semaphore } from "effect";
import { withoutTurnContext } from "./agent/developer-instructions";
import { secretElicitationField } from "./agent/prompts";
import { TurnContext } from "./agent/turn-context";
import {
  type AgentClient,
  type DiagnosticOrigin,
  MissingPiSessionError,
  ProviderTurnActiveError,
  RequestTimeoutError,
} from "./agent-client";
import { type AgentCliInfo, cliPathEnvironment, cliSpawnTarget } from "./cli";
import type { DaemonEvent } from "./daemon-frame";
import { runCauseEffect } from "./effect-boundary";
import { LocalMcpBridge, type LocalMcpSession } from "./local-mcp-bridge";
import * as mcp from "./mcp-provider-shapes";
import { mcpSecretValues, redactMcpModelText, redactMcpRecord, redactMcpValues } from "./mcp-redaction";
import type { CustomProviderSource } from "./opencode-config";
import { PendingServerRequests } from "./pending-server-requests";
import { catalogKeyVariable, keyExtension, piCatalog } from "./pi-catalog";
import { piCustomEndpointSecrets } from "./pi-custom-endpoints";
import { createPiMcpExtension, type PiMcpExtension, piMcpServerKeys } from "./pi-mcp";
import { piMessageItems, piPrompt } from "./pi-messages";
import {
  isNamespace,
  isToolResult,
  piFailureCause,
  piFailureText,
  withOwnIds,
  withSafeModelText,
} from "./pi-shared";
import { piWindowsShellArguments } from "./pi-windows-shell";
import type { SpawnTarget } from "./process-confinement";
import {
  type AppServerNotification,
  type AppServerRequest,
  type DynamicToolResult,
  getArray,
  getRecord,
  getString,
  isRecord,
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
import { closeDaemonProcess, daemonBinary, ProviderDaemon } from "./provider-daemon";
import type {
  ProviderHistoryConsumer,
  ProviderHistoryFragment,
  ProviderHistoryRequest,
  ReadProviderHistory,
} from "./provider-history";
import { endAbandonedProcesses } from "./provider-process-end";
import { registerProviderProcess } from "./provider-processes";
import { readProviderThread } from "./provider-thread-history";
import { rustRules } from "./rust-logic";
import { wholeTextSlice } from "./whole-text-slice";

type OperationError = ProviderClientOperationError;

export interface PiProviderOptions {
  requestTimeoutMs?: number;
  stallMs?: number;
  idleReleaseMs?: number;
  discoveryCwd?: () => string;
  confine?: (target: SpawnTarget) => SpawnTarget;
  extraEnv?: () => Record<string, string>;
  keyProvider?: { id: KeyOnlyProviderId; apiKey: () => string | null };
  customEndpoints?: CustomProviderSource;
  providerStateDirectory?: string;
  profileGeneration?: boolean;
  mcpServers?: mcp.McpServerSource;
  reportMcpDrops?: mcp.McpDropReporter;
  mcpToolRuntimes?: mcp.McpToolRuntimeSource;
  mcpEndpoint?: mcp.McpEndpointSource;
  history?: {
    read?: ReadProviderHistory;
    complete?: (request: ProviderHistoryRequest) => Effect.Effect<boolean, OperationError>;
    append?: (threadId: string, fragment: ProviderHistoryFragment) => Effect.Effect<void, OperationError>;
  };
}

type DaemonEventParams<Name> = Extract<DaemonEvent<"piState">, { event: Name }>["params"];

interface ThreadParts {
  session: LocalMcpSession;
  extension: PiMcpExtension | null;
  keyExtension: PiMcpExtension | null;
}

interface PiThread extends ThreadParts {
  id: string;
  params: unknown;
  deferredMcp: boolean;
  configured: boolean;
  turnId: string | null;
  gate: Semaphore.Semaphore;
}

interface ClientEvents {
  notification: [AppServerNotification];
  request: [AppServerRequest];
  diagnostic: [string, DiagnosticOrigin?];
  exit: [Error];
}

class ReleasedPiThreadError extends Error {}

const logger = createOpenBotLogger("provider-runtime");
const clientRules = rustRules("clientRules");
const COMPACT_TIMEOUT_MS = 120_000;
const STOP_LIMIT_MS = 12_000;
const FAILURE_DETAIL_LIMIT = 500;
const MODEL_TEXT_DELTAS = new Set(["item/agentMessage/delta", "item/reasoning/summaryTextDelta"]);
const PLAIN_NOTIFICATIONS = new Set(["turn/started", "turn/completed", "openbot/usage", "thread/tokenUsage/updated"]);
const FAILURE_TEXTS = {
  busy: "error.provider.piSessionBusy",
  identity: "error.provider.piSessionIdentity",
  imageUnsupported: "error.workflow.modelImageUnsupported",
  invalidModel: "error.provider.piModelInvalid",
  resumeCancelled: "error.provider.piResumeCancelled",
  steerChanged: "error.backend.steerTurnChanged",
  stopped: "error.provider.piStopped",
  unreadableSession: "error.provider.piSessionMissing",
} as const;
const FIXED_RESULTS = new Map<string, unknown>([
  ["initialize", {}],
  ["account/rateLimits/read", { rateLimits: null, rateLimitsByLimitId: null }],
  ["plugin/list", { marketplaces: [] }],
]);
const modelsOfExtensions = new Set<string>();

const isFailureText = (kind: string): kind is keyof typeof FAILURE_TEXTS => Object.hasOwn(FAILURE_TEXTS, kind);

class PiDaemonClient extends EventEmitter<ClientEvents> implements AgentClient {
  readonly provider: "pi" | KeyOnlyProviderId;
  readonly contextCompaction = "request";
  readonly provisionalAnswers = true;
  readonly turnContext = true;
  readonly imageInput = (): boolean => true;
  readonly #context = new TurnContext();
  readonly #tools = new LocalMcpBridge();
  readonly #questions = new PendingServerRequests((request) => this.emit("request", request));
  readonly #threads = new Map<string, PiThread>();
  readonly #savedParams = new Map<string, unknown>();
  readonly #cacheTtls = new Map<string, number>();
  readonly #secrets = new Set<string>();
  readonly #opening = Semaphore.makeUnsafe(1);
  #running = false;
  #daemon: ChildProcess | null = null;
  readonly #calls = new ProviderDaemon({
    profile: "piState",
    child: () => this.#daemon,
    closed: () => new Error("Pi is not running."),
    protocolError: () => logger.warn("The Pi daemon sent an unreadable frame."),
  });

  constructor(
    private readonly binary: string,
    private readonly cli: AgentCliInfo,
    private readonly options: PiProviderOptions,
  ) {
    super();
    this.provider = options.keyProvider?.id ?? "pi";
  }

  get running(): boolean {
    return this.#running;
  }

  start(): void {
    this.#running = true;
  }

  deferredMcpTools = (id: string): boolean => this.#threads.get(id)?.deferredMcp ?? false;
  canReleaseProcess = (): boolean => [...this.#threads.values()].every((thread) => thread.turnId === null);
  promptCacheTtlMs = (id: string): number | null => this.#cacheTtls.get(id) ?? null;
  notify(): void {}

  respond(id: RequestId, result: unknown): void {
    this.#questions.resolve(id, result);
  }

  respondError(id: RequestId, error: RpcError): void {
    this.#questions.reject(id, error);
  }

  readonly #redact = (text: string): string => redactMcpValues(redactText(text), this.#secretValues());

  #secretValues(): string[] {
    const values = [...this.#secrets, ...mcpSecretValues(this.options.mcpServers?.() ?? [])];
    return values.flatMap((value) => [value, JSON.stringify(value).slice(1, -1)]);
  }

  #addSecrets(values: readonly string[]): void {
    for (const value of values) this.#secrets.add(value);
  }

  #contextTooSmall(reason: string): string {
    logger.warn("A Pi request does not fit the model's context window.", {
      provider: this.provider,
      reason: this.#redact(reason),
    });
    return sourceText("error.provider.opencodeContextTooSmall");
  }

  #error(cause: unknown): Error {
    if (cause instanceof Error) return cause;
    const kind = getString(cause, "kind") ?? "";
    const message = getString(cause, "message") ?? "";
    if (isFailureText(kind)) return new Error(sourceText(FAILURE_TEXTS[kind]));
    switch (kind) {
      case "timeout":
        return new RequestTimeoutError("Pi", message);
      case "turnActive":
        return new ProviderTurnActiveError(agentProviderName(this.provider));
      case "missingSession":
        return new MissingPiSessionError();
      case "unknownSession":
        return new ReleasedPiThreadError(sourceText("error.provider.piThreadStopped"));
      case "contextTooSmall":
        return new Error(this.#contextTooSmall(message));
      case "extensionFailed": {
        const detail = wholeTextSlice(this.#redact(message), FAILURE_DETAIL_LIMIT);
        return new Error(this.#redact(sourceText("error.provider.piExtensionFailed", { detail })));
      }
      default:
        return new Error(this.#redact(message));
    }
  }

  #send(method: string, params: object): Promise<unknown> {
    if (!this.#daemon) {
      if (!this.#running) return Promise.reject(new Error(sourceText("error.provider.piStopped")));
      this.#startDaemon();
    }
    return this.#calls.call(method, params);
  }

  readonly #call = (method: string, params: object): Effect.Effect<unknown, OperationError> =>
    Effect.tryPromise({
      try: () => this.#send(method, params),
      catch: (cause) => providerFailure(this.#error(cause)),
    });

  #startDaemon(): void {
    const daemon = spawn(this.binary, { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    const groups = new Set<number>();
    this.#daemon = daemon;
    registerProviderProcess(daemon, this.provider);
    daemon.once("close", () => {
      for (const group of groups) endAbandonedProcesses(group);
    });
    this.#calls.listen(
      daemon,
      logger,
      (frame) => {
        if (frame.event !== "processGroup") this.#receive(frame);
        else if (frame.params.running) groups.add(frame.params.pid);
        else groups.delete(frame.params.pid);
      },
      (message) => this.#daemonGone(daemon, message),
    );
  }

  #daemonGone(daemon: ChildProcess, message: string): void {
    if (this.#daemon !== daemon) return;
    this.#daemon = null;
    const error = new Error(this.#redact(message));
    this.#calls.rejectAll(() => error);
    for (const thread of this.#threads.values()) this.#leave(thread.id);
    if (!this.#running) return;
    this.#running = false;
    this.#questions.rejectAll(sourceText("error.provider.piStopped"));
    this.emit("exit", error);
  }

  readonly stop = Effect.fn("PiDaemonClient.stop")(function* (this: PiDaemonClient) {
    this.#running = false;
    this.#questions.rejectAll(sourceText("error.provider.piStopped"));
    const daemon = this.#daemon;
    const overdue = setTimeout(() => daemon?.kill("SIGKILL"), STOP_LIMIT_MS);
    if (daemon) yield* Effect.ignore(this.#call("stopAll", {}));
    clearTimeout(overdue);
    yield* this.#opening.withPermit(Effect.void);
    this.#daemon = null;
    closeDaemonProcess(daemon);
    this.#calls.rejectAll(() => new Error(sourceText("error.provider.piStopped")));
    const threads = [...this.#threads.values()];
    this.#threads.clear();
    this.#savedParams.clear();
    for (const thread of threads) yield* this.#closeParts(thread);
    yield* this.#tools.close().pipe(toProviderClientOperationError);
  }, Effect.uninterruptible);

  readonly #closeParts = Effect.fn("PiDaemonClient.closeParts")(function* (parts: ThreadParts) {
    parts.session.close();
    if (parts.extension) yield* parts.extension.close().pipe(Effect.orDie);
    if (parts.keyExtension) yield* parts.keyExtension.close().pipe(Effect.orDie);
  });

  #inBackground(work: Effect.Effect<void, OperationError>): void {
    void runCauseEffect(work).catch((error: unknown) => this.emit("diagnostic", this.#redact(String(error))));
  }

  #leave(id: string): void {
    const thread = this.#threads.get(id);
    if (!thread) return;
    if (thread.configured) this.#savedParams.set(id, thread.params);
    this.#threads.delete(id);
    const closed = this.#daemon ? Effect.ignore(this.#call("checkSession", { sessionFile: id })) : Effect.void;
    this.#inBackground(closed.pipe(Effect.andThen(this.#closeParts(thread))));
  }

  readonly #release = Effect.fn("PiDaemonClient.release")(function* (this: PiDaemonClient, thread: PiThread) {
    yield* this.#call("releaseThread", { threadId: thread.id });
    yield* this.#closeParts(thread);
    this.#threads.delete(thread.id);
  });

  #forget(id: string): void {
    this.#savedParams.delete(id);
    this.#context.forget(id);
  }

  readonly releaseThread = Effect.fn("PiDaemonClient.releaseThread")(function* (this: PiDaemonClient, id: string) {
    const thread = this.#threads.get(id);
    if (thread?.turnId) return yield* providerFailure(new Error(sourceText("error.provider.piSessionBusy")));
    if (thread) yield* this.#release(thread);
    this.#forget(id);
  });

  readonly releaseIdleThreads = Effect.fn("PiDaemonClient.releaseIdleThreads")(function* (this: PiDaemonClient) {
    if (this.#threads.size > 0) yield* Effect.ignore(this.#call("releaseIdleThreads", {}));
  });

  #environment(): Record<string, string> {
    const extra = this.options.extraEnv?.() ?? {};
    this.#addSecrets(Object.values(extra));
    const entries = Object.entries({ ...process.env, ...cliPathEnvironment(this.cli), ...extra });
    return Object.fromEntries(entries.flatMap(([name, value]) => (value === undefined ? [] : [[name, value]])));
  }

  #target(args: string[]): SpawnTarget {
    const target = cliSpawnTarget(this.cli.executable, ["--mode", "rpc", ...args]);
    return this.options.confine?.(target) ?? target;
  }

  #spawn(args: string[], cwd: () => string, environment: Record<string, string> = {}) {
    return providerSync(() => ({
      target: this.#target(args),
      cwd: cwd(),
      env: { ...this.#environment(), ...environment },
    }));
  }

  #choice(params: unknown) {
    return {
      provider: this.provider,
      model: getString(params, "model"),
      effort: getString(params, "effort") ?? getString(params, "reasoningEffort"),
    };
  }

  readonly #refreshModels = Effect.fn("PiDaemonClient.refreshModels")(function* (this: PiDaemonClient) {
    const { keyProvider } = this.options;
    const keyName = keyProvider ? catalogKeyVariable(keyProvider.id) : null;
    const key = keyProvider?.apiKey();
    if (keyProvider && (!keyName || !key)) return;
    const env = { ...this.#environment(), ...(keyName && key ? { [keyName]: key } : {}) };
    const target = cliSpawnTarget(this.cli.executable, ["update", "--models"]);
    yield* this.#call("refreshModels", { target, cwd: homedir(), env }).pipe(
      Effect.catch(({ cause }) =>
        Effect.sync(() =>
          logger.warn("Pi could not refresh its model catalog.", {
            provider: this.provider,
            error: this.#redact(String(cause)),
          }),
        ),
      ),
    );
  });

  readonly #models = Effect.fn("PiDaemonClient.models")(function* (
    this: PiDaemonClient,
    timeoutMs: number | undefined,
    waitsForStart: boolean,
  ) {
    const { keyProvider } = this.options;
    if (keyProvider && !keyProvider.apiKey()) return [];
    const extension = yield* keyExtension(this.options, this.#secrets);
    const args = ["--no-session", "--no-tools", ...(extension ? ["--extension", extension.path] : [])];
    const list = this.#spawn(args, () => this.#discoveryFolder(), extension?.environment).pipe(
      Effect.flatMap((spawn) =>
        this.#call("modelList", { spawn, timeoutMs, requestMs: this.options.requestTimeoutMs, waitsForStart }),
      ),
    );
    const listed = yield* list.pipe(
      Effect.mapError((error) => this.#startTimeout(error)),
      Effect.ensuring(extension ? extension.close().pipe(Effect.orDie) : Effect.void),
    );
    return piCatalog(listed, getRecord(listed, "state"), keyProvider?.id);
  });

  #startTimeout(error: OperationError): OperationError {
    if (!(error.cause instanceof RequestTimeoutError) || error.cause.method !== "get_state") return error;
    const text = sourceText("error.provider.piStartTimeout", { provider: agentProviderName(this.provider) });
    return providerFailure(new RequestTimeoutError("Pi", "get_state", text));
  }

  #discoveryFolder(): string {
    return this.options.discoveryCwd?.() ?? process.cwd();
  }

  readonly #open = Effect.fn("PiDaemonClient.open")(function* (
    this: PiDaemonClient,
    params: unknown,
    resumes: boolean,
    configured: boolean,
  ): Effect.fn.Return<PiThread, OperationError> {
    const requestedId = getString(params, "threadId");
    let startsOnSession = false;
    if (resumes && requestedId) {
      const open = this.#threads.get(requestedId);
      if (open && (open.configured || !configured)) return open;
      if (open && !(yield* open.gate.withPermit(this.#releasesUnused(open)))) return open;
      const checked = yield* this.#call("checkSession", { sessionFile: requestedId });
      startsOnSession = isRecord(checked) && checked.startsOnSession === true;
    }
    const cwd = yield* providerSync(() => requiredString(params, "cwd"));
    let turnId = (): string | null => null;
    const session = yield* this.#tools
      .createSession(
        requestedId ?? randomUUID(),
        getArray(params, "dynamicTools").filter(isNamespace),
        () => turnId(),
        (request, signal, detachAfterMs) => this.#callTool(request, signal, detachAfterMs),
      )
      .pipe(toProviderClientOperationError);
    const parts: ThreadParts = { session, extension: null, keyExtension: null };
    const request = { params, cwd, startsOnSession, requestedId: resumes ? (requestedId ?? "") : undefined };
    const opened = yield* this.#startThread(parts, request).pipe(Effect.onError(() => this.#closeParts(parts)));
    session.setThreadId(opened.id);
    const thread: PiThread = {
      ...parts,
      ...opened,
      params,
      configured,
      turnId: null,
      gate: Semaphore.makeUnsafe(1),
    };
    turnId = () => thread.turnId;
    this.#threads.set(thread.id, thread);
    this.#savedParams.delete(thread.id);
    return thread;
  });

  #releasesUnused(thread: PiThread): Effect.Effect<boolean> {
    if (thread.turnId) return Effect.succeed(false);
    return this.#release(thread).pipe(
      Effect.as(true),
      Effect.catch(() => Effect.succeed(false)),
    );
  }

  readonly #startThread = Effect.fn("PiDaemonClient.startThread")(function* (
    this: PiDaemonClient,
    parts: ThreadParts,
    request: { params: unknown; cwd: string; startsOnSession: boolean; requestedId: string | undefined },
  ) {
    const { params, cwd, startsOnSession, requestedId } = request;
    const { options } = this;
    const agent = mcp.mcpAgentParam(params);
    const configs = mcp.agentMcpServers(options.mcpServers?.(agent) ?? [], mcp.computerUseParam(params));
    const usable = yield* mcp
      .usableMcpServers(configs, options.mcpToolRuntimes?.(), options.mcpEndpoint, agent)
      .pipe(toProviderClientOperationError);
    const { servers, dropped } = mcp.claudeMcpServers(usable);
    options.reportMcpDrops?.(this.provider, dropped);
    const profileGeneration = options.profileGeneration === true;
    const relay = options.confine && !profileGeneration ? { environment: this.#environment(), cwd } : undefined;
    const extension = yield* createPiMcpExtension(servers, parts.session, options.providerStateDirectory, relay);
    parts.extension = extension;
    this.#addSecrets(extension.secrets);
    parts.keyExtension = yield* keyExtension(options, this.#secrets);
    const windowsArguments =
      profileGeneration || process.platform !== "win32"
        ? []
        : yield* piWindowsShellArguments(cwd, this.#environment());
    const instructions = getString(params, "developerInstructions");
    const instructionsPath = instructions ? join(dirname(extension.path), "instructions.md") : null;
    if (instructions && instructionsPath)
      yield* providerCall(() => writeFile(instructionsPath, instructions, { mode: 0o600 }));
    if (!this.#running) return yield* providerFailure(new Error(sourceText("error.provider.piStopped")));
    const threadArguments = (withExtensions: boolean): string[] =>
      clientRules<string[]>("piThreadArguments", {
        sessionFile: startsOnSession ? (requestedId ?? null) : null,
        keyExtensionPath: parts.keyExtension?.path ?? null,
        extensionPath: extension.path,
        profileGeneration,
        withExtensions,
        windowsArguments,
        instructionsPath,
      });
    const choice = this.#choice(params);
    const model = `${this.provider}/${choice.model}`;
    const needsExtensions = modelsOfExtensions.has(model);
    const environment = { ...extension.environment, ...parts.keyExtension?.environment };
    const spawn = yield* this.#spawn(threadArguments(needsExtensions), () => cwd, environment);
    const hasFallback = profileGeneration && choice.model && !needsExtensions;
    const fallback = hasFallback ? yield* providerSync(() => this.#target(threadArguments(true))) : undefined;
    const opened = yield* this.#call("threadStart", {
      requestedId,
      startsOnSession,
      spawn,
      fallback,
      choice,
      settings: {
        profileGeneration,
        savesTurns: options.history?.append !== undefined && (!isRecord(params) || params.persistSession !== false),
        servers: Object.fromEntries(piMcpServerKeys(servers)),
        confirm: {
          yes: sourceText("status.provider.confirmContinue"),
          no: sourceText("status.provider.confirmCancel"),
        },
        home: homedir(),
        limits: {
          requestMs: options.requestTimeoutMs,
          stallMs: options.stallMs,
          idleReleaseMs: options.idleReleaseMs,
        },
      },
    });
    if (isRecord(opened) && opened.usedFallback === true) modelsOfExtensions.add(model);
    const id = yield* providerSync(() => requiredString(opened, "sessionFile"));
    return { id, deferredMcp: !profileGeneration && Object.keys(servers).length > 0 };
  });

  readonly #thread = Effect.fn("PiDaemonClient.thread")(function* (
    this: PiDaemonClient,
    id: string,
    params: unknown,
  ): Effect.fn.Return<PiThread, OperationError> {
    const open = this.#threads.get(id);
    if (open) return open;
    const saved = this.#savedParams.get(id);
    const given = Object.entries(isRecord(params) ? params : {}).filter(([, value]) => value !== undefined);
    const merged = { ...(isRecord(saved) ? saved : {}), ...Object.fromEntries(given), threadId: id };
    return yield* this.#opening.withPermit(this.#open(merged, true, isRecord(saved)));
  });

  #withThread<A>(
    params: unknown,
    use: (thread: PiThread) => Effect.Effect<A, OperationError>,
  ): Effect.Effect<A, OperationError> {
    return Effect.gen({ self: this }, function* () {
      const id = yield* providerSync(() => requiredString(params, "threadId"));
      const attempt = Effect.suspend(() => this.#thread(id, params)).pipe(
        Effect.flatMap((thread) => thread.gate.withPermit(Effect.suspend(() => use(thread)))),
      );
      return yield* attempt.pipe(
        Effect.catch((error) => {
          if (!(error.cause instanceof ReleasedPiThreadError)) return Effect.fail(error);
          this.#leave(id);
          return attempt;
        }),
      );
    });
  }

  #userText(message: string): string {
    return redactMcpValues(redactSecrets(message), this.#secretValues(), redactSecrets);
  }

  readonly #prompt = Effect.fn("PiDaemonClient.prompt")(function* (
    this: PiDaemonClient,
    thread: PiThread,
    params: unknown,
  ) {
    const { id } = thread;
    const prompt = yield* piPrompt(params);
    const hasImages = this.options.profileGeneration === true && prompt.images !== undefined;
    yield* this.#call("turnPrepare", { threadId: id, choice: this.#choice(params), hasImages }).pipe(
      Effect.tapError(({ cause }) => (cause instanceof MissingPiSessionError ? this.#loseSession(thread) : Effect.void)),
    );
    this.#context.noteStop(id, params);
    const context = this.#context.take(id, prompt.message.startsWith("/"));
    return yield* this.#call("turnStart", {
      threadId: id,
      turnId: getString(params, "clientTurnId") ?? getString(params, "clientUserMessageId"),
      userText: this.#userText(prompt.message),
      prompt: { ...prompt, message: [...context, prompt.message].join("\n\n") },
    }).pipe(Effect.tapError(() => Effect.sync(() => this.#context.resend(id))));
  });

  readonly #loseSession = Effect.fn("PiDaemonClient.loseSession")(function* (this: PiDaemonClient, thread: PiThread) {
    logger.warn("A Pi session file is gone. The chat continues in a new session.", { provider: this.provider });
    this.#threads.delete(thread.id);
    this.#forget(thread.id);
    yield* this.#closeParts(thread);
  });

  readonly #steer = Effect.fn("PiDaemonClient.steer")(function* (
    this: PiDaemonClient,
    thread: PiThread,
    params: unknown,
  ) {
    const prompt = yield* piPrompt(params);
    return yield* this.#call("turnSteer", {
      threadId: thread.id,
      expectedTurnId: getString(params, "expectedTurnId"),
      userText: this.#userText(withoutTurnContext(prompt.message)),
      prompt,
    });
  });

  readonly #compact = Effect.fn("PiDaemonClient.compact")(function* (
    this: PiDaemonClient,
    thread: PiThread,
    timeoutMs = COMPACT_TIMEOUT_MS,
  ) {
    const result = yield* this.#call("compact", { threadId: thread.id, timeoutMs });
    if (isRecord(result) && result.alreadyCompact === true)
      logger.info("Pi has nothing to compact, so the session is already compact.", { provider: this.provider });
    return {};
  });

  readonly request = Effect.fn("PiDaemonClient.request")(function* <T>(
    this: PiDaemonClient,
    method: string,
    params: unknown,
    decode: ResponseDecoder<T>,
    timeoutMs?: number,
  ): Effect.fn.Return<T, OperationError> {
    if (!this.#running) return yield* providerFailure(new Error(sourceText("error.provider.piStopped")));
    const result = FIXED_RESULTS.has(method)
      ? FIXED_RESULTS.get(method)
      : yield* this.#result(method, params, timeoutMs);
    return yield* providerSync(() => decode(result));
  });

  #result(method: string, params: unknown, timeoutMs?: number): Effect.Effect<unknown, OperationError> {
    switch (method) {
      case "account/read":
        return this.#models(timeoutMs, true).pipe(
          Effect.map((models) => ({
            account: models.length ? { type: this.provider, email: null } : null,
            requiresOpenaiAuth: false,
          })),
        );
      case "model/list":
        return this.#refreshModels().pipe(
          Effect.andThen(this.#models(timeoutMs, false)),
          Effect.map((data) => ({ data })),
        );
      case "thread/start":
      case "thread/resume":
        return this.#startOrResume(params, method === "thread/resume");
      case "thread/read":
        return readProviderThread(this, params, (id) => this.#thread(id, params));
      case "turn/start":
        return this.#withThread(params, (thread) => this.#prompt(thread, params));
      case "turn/steer":
        return this.#withThread(params, (thread) => this.#steer(thread, params));
      case "turn/interrupt":
        return providerSync(() => requiredString(params, "threadId")).pipe(
          Effect.flatMap((threadId) =>
            this.#threads.has(threadId) ? this.#call("turnInterrupt", { threadId }) : Effect.succeed({}),
          ),
        );
      case "thread/compact/start":
        return this.#withThread(params, (thread) => this.#compact(thread, timeoutMs));
      default:
        return providerFailure(new Error(`Pi adapter does not implement ${method}.`));
    }
  }

  readonly #startOrResume = Effect.fn("PiDaemonClient.startOrResume")(function* (
    this: PiDaemonClient,
    params: unknown,
    resumes: boolean,
  ) {
    const { id } = yield* this.#opening.withPermit(this.#open(params, resumes, true));
    this.#context.set(id, params, resumes && getString(params, "threadId") === id);
    return { thread: { id } };
  });

  readonly #callTool = Effect.fn("PiDaemonClient.callTool")(function* (
    this: PiDaemonClient,
    request: object,
    signal: AbortSignal,
    detachAfterMs: number | undefined,
  ): Effect.fn.Return<DynamicToolResult, OperationError> {
    const result = yield* this.#questions.call("item/tool/call", request, signal, detachAfterMs);
    if (!isToolResult(result)) return yield* providerFailure(new Error(sourceText("error.provider.piToolInvalid")));
    return result;
  });

  readonly readHistory = Effect.fn("PiDaemonClient.readHistory")(function* (
    this: PiDaemonClient,
    request: ProviderHistoryRequest,
    consume: ProviderHistoryConsumer,
  ) {
    const { history } = this.options;
    if (!request.providerOnly && history?.read && history.complete && (yield* history.complete(request))) {
      yield* history.read(request, consume);
      return;
    }
    const messages = yield* this.#messages(request.threadId, request.cwd ?? this.#discoveryFolder());
    for (const [index, message] of [...messages.entries()].reverse()) {
      const startedAt = isRecord(message) && typeof message.timestamp === "number" ? message.timestamp / 1000 : null;
      const continues = yield* consume({
        turnId: `${request.threadId}:history:${index}`,
        recordsOnly: true,
        status: "completed",
        ...(startedAt === null ? {} : { startedAt }),
        items: request.items === "none" ? [] : this.#safeItems(piMessageItems(message, `pi-history:${index}`)),
        complete: true,
      });
      if (!continues) return;
    }
  });

  readonly #messages = Effect.fn("PiDaemonClient.messages")(function* (
    this: PiDaemonClient,
    sessionFile: string,
    cwd: string,
  ) {
    const read = (spawn?: object) =>
      this.#call("readMessages", { sessionFile, spawn }).pipe(Effect.map((result) => getArray(result, "messages")));
    const readShortly = Effect.suspend(() => {
      const { keyProvider, customEndpoints } = this.options;
      const key = keyProvider?.apiKey();
      if (key) this.#secrets.add(key);
      if (!keyProvider) this.#addSecrets(piCustomEndpointSecrets(customEndpoints?.() ?? []));
      return this.#spawn(["--no-tools", "--no-extensions", "--no-mcp"], () => cwd).pipe(Effect.flatMap(read));
    });
    if (!this.#threads.has(sessionFile)) return yield* this.#opening.withPermit(readShortly);
    return yield* read().pipe(
      Effect.catch((error) =>
        error.cause instanceof ReleasedPiThreadError
          ? this.#opening.withPermit(readShortly)
          : Effect.fail(error),
      ),
    );
  });

  #safeRecord<T extends DynamicRecord | ThreadItem>(record: T, secrets: readonly string[]): LogValue {
    return withOwnIds(redactMcpRecord(record, secrets), record);
  }

  #safeParams(method: string, params: DynamicRecord): LogValue {
    const secrets = this.#secretValues();
    const safe = this.#safeRecord(params, secrets);
    if (!isRecord(safe)) return safe;
    const delta = MODEL_TEXT_DELTAS.has(method) && isString(params.delta) ? params.delta : null;
    return {
      ...safe,
      ...(delta === null ? {} : { delta: redactMcpModelText(delta, secrets) }),
      ...(isRecord(safe.item) ? { item: withSafeModelText(safe.item, params.item, secrets) } : {}),
    };
  }

  #safeItems(items: readonly ThreadItem[]): ThreadItem[] {
    const secrets = this.#secretValues();
    return items.flatMap((item) => {
      const safe = withSafeModelText(this.#safeRecord(item, secrets), item, secrets);
      return isRecord(safe) && isString(safe.type) ? [{ ...safe, type: safe.type }] : [];
    });
  }

  #receive(frame: DaemonEvent<"piState">): void {
    switch (frame.event) {
      case "notification":
        this.#notified(frame.params.method, isRecord(frame.params.params) ? frame.params.params : {});
        break;
      case "saveTurn":
        void this.#saveTurn(frame.params);
        break;
      case "callback":
        void this.#ask(frame.params);
        break;
      case "threadExit":
        this.#threadExited(frame.params);
        break;
      case "idleReleased":
        this.#leave(frame.params.threadId);
        break;
      case "cacheTtl":
        if (frame.params.ttlMs === null) this.#cacheTtls.delete(frame.params.threadId);
        else this.#cacheTtls.set(frame.params.threadId, frame.params.ttlMs);
        break;
      case "compactionEnd":
        this.#context.noteCompaction(frame.params.threadId);
        break;
      case "diagnostic": {
        const message = this.#redact(frame.params.message);
        if (message) this.emit("diagnostic", message, { duringStop: frame.params.duringStop });
        break;
      }
      case "skippedLine":
        logger.warn("Pi wrote a stdout line that is not an RPC record. OpenBot skips such lines.", {
          provider: this.provider,
          length: frame.params.length,
        });
        break;
    }
  }

  #notified(method: string, params: DynamicRecord): void {
    if (method === "turn/started") {
      const thread = this.#threads.get(getString(params, "threadId") ?? "");
      if (thread) thread.turnId = getString(params, "turnId") ?? null;
    }
    if (method === "turn/completed") this.#turnEnded(getString(params, "threadId") ?? "", getRecord(params, "turn"));
    const shown = PLAIN_NOTIFICATIONS.has(method)
      ? params
      : method === "error"
        ? this.#turnFailure(params)
        : method === "mcpServer/startupStatus/updated"
          ? { ...params, error: this.#redact(getString(params, "error") ?? "") }
          : this.#safeParams(method, params);
    this.emit("notification", { method, params: shown });
  }

  #turnFailure({ failure, exited, ...params }: DynamicRecord): DynamicRecord {
    const { message, causeCode } = this.#failureCause(failure, exited === true);
    return { ...params, error: { message: this.#redact(message) }, willRetry: false, causeCode };
  }

  #failureCause(failure: unknown, exited: boolean) {
    const kind = getString(failure, "kind");
    if (kind === "model") {
      const reason = getString(failure, "message") || null;
      return {
        message: piFailureText(reason, this.provider, this.#redact, (text) => this.#contextTooSmall(text)),
        causeCode: piFailureCause(reason),
      };
    }
    if (kind === "stalled")
      return {
        message: sourceText("error.agent.turnStalled", { provider: agentProviderName(this.provider) }),
        causeCode: "stalled" as const,
      };
    if (exited && kind === "closed")
      return { message: sourceText("error.provider.piThreadStopped"), causeCode: "provider_exited" as const };
    const error = this.#error(failure);
    return exited
      ? { message: error.message, causeCode: "provider_exited" as const }
      : { message: String(error), causeCode: classifyFailure(error) };
  }

  #turnEnded(threadId: string, turn: unknown): void {
    if (getString(turn, "status") === "failed") this.#context.resend(threadId);
    const thread = this.#threads.get(threadId);
    if (thread && thread.turnId === getString(turn, "id")) thread.turnId = null;
  }

  async #saveTurn({ saveId, threadId, ...turn }: DaemonEventParams<"saveTurn">): Promise<void> {
    const append = this.options.history?.append;
    const save = Effect.suspend(() => {
      const items = this.#safeItems(getArray(turn, "items").filter(isThreadItem));
      return append ? append(threadId, { ...turn, items, complete: true }) : Effect.void;
    });
    const saved = await Effect.runPromise(Effect.exit(save));
    if (Exit.isFailure(saved)) this.#reportUnsavedTurn(turn.status, Cause.squash(saved.cause));
    this.#calls.send({ method: "turnSaved", params: { saveId } });
  }

  #reportUnsavedTurn(status: string, error: unknown): void {
    const { cause } = providerFailure(error);
    logger.warn("Pi could not save a finished turn to its history.", {
      provider: this.provider,
      status,
      error: this.#redact(String(cause)),
    });
  }

  #threadExited({ threadId, opening, error: failure }: { threadId: string; opening: boolean; error: unknown }): void {
    const error = this.#error(failure);
    if (opening) {
      if (this.#running) this.emit("exit", error);
      return;
    }
    logger.warn("A Pi process exited. Only its thread ends.", { provider: this.provider, error: error.message });
    this.#leave(threadId);
  }

  async #ask(asked: { callbackId: string; threadId: string; record: DynamicRecord }): Promise<void> {
    const { callbackId, threadId, record } = asked;
    const question = getString(record, "question") ?? "";
    const options = getArray(record, "options").filter(isString);
    const request = {
      threadId,
      turnId: getString(record, "turnId") ?? randomUUID(),
      questions: [
        {
          id: getString(record, "id") ?? "",
          header: "Pi",
          question: this.#redact(question),
          isSecret: secretElicitationField(question, undefined),
          options: options.length ? options.map((label) => ({ label, description: label })) : null,
        },
      ],
    };
    const result = await runCauseEffect(this.#questions.call("item/tool/requestUserInput", request)).catch(() => null);
    if (!this.#running) return;
    this.#calls.send({ method: "callbackResult", params: { callbackId, result: result ?? null } });
  }
}

const isThreadItem = (item: unknown): item is ThreadItem => isRecord(item) && isString(item.type);

export function createPiAgentClient(cli: AgentCliInfo, options: PiProviderOptions): AgentClient {
  const binary = daemonBinary("pi");
  if (!binary) throw new Error("Native operation is unavailable.");
  return new PiDaemonClient(binary, cli, options);
}
