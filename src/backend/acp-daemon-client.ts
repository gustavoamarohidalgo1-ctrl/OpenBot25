import { type ChildProcess, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { basename } from "node:path";
import {
  type AgentSessionSettingsSnapshot,
  type AgentSessionSettingValue,
  clampConversationSubagents,
  type McpServerConfig,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger } from "@openbot/logging";
import { Effect, Result } from "effect";
import { AcpDaemonErrors } from "./acp-daemon-errors";
import { AcpHost, isHostEffect, acpEnvironment, acpLabel } from "./acp-host";
import { AcpHostTools } from "./acp-host-tools";
import {
  type AcpAgentCalls,
  type AcpProviderOptions,
  OPENBOT_ACP_CLIENT_CAPABILITIES,
  OPENBOT_ACP_CLIENT_INFO,
} from "./acp-shared";
import { BACKGROUND_WAKE_NOTE, SELF_WAKE_NOTE } from "./agent/developer-instructions";
import { ROUTINE_NO_UPDATE_TOOL } from "./agent/routine-quiet-runs";
import type { AgentClient, AgentProvider, DiagnosticOrigin } from "./agent-client";
import type { AgentCliInfo } from "./cli";
import { providerModelValue, providerModelValueAfterProvider } from "./encoded-model-id";
import type { BridgeRoute } from "./local-mcp-bridge-types";
import type { McpToolArguments } from "./mcp-probe";
import { computerUseParam, mcpAgentParam } from "./mcp-provider-shapes";
import type { RelayedMcpToolOutcome } from "./mcp-stdio-relay";
import { PendingServerRequests } from "./pending-server-requests";
import {
  type AppServerNotification,
  type AppServerRequest,
  type DynamicToolResult,
  getRecord,
  getString,
  type RequestId,
  type ResponseDecoder,
  type RpcError,
} from "./protocol";
import {
  type ProviderClientOperationError,
  providerCall,
  providerFailure,
  providerSync,
  requiredString,
} from "./provider-client-effects";
import { closeDaemonProcess, type DaemonEvent, daemonBinary, ProviderDaemon } from "./provider-daemon";
import type { ProviderHistoryFragment, ReadProviderHistory } from "./provider-history";

const NOT_RUNNING = "ACP client is not running.";
const CLOSED = "ACP connection closed";
const END_GRACE_MS = 10_000;
const STOP_LIMIT_MS = 15_000;
const MODEL_REQUESTS = new Set(["thread/start", "thread/resume", "turn/start", "account/rateLimits/read"]);
const logger = createOpenBotLogger("acp-connection");

interface AcpClientEvents {
  notification: [notification: AppServerNotification];
  request: [request: AppServerRequest];
  diagnostic: [message: string, origin?: DiagnosticOrigin];
  exit: [error: Error];
}

interface AcpThreadState {
  readonly turn: string | null;
  readonly model: string | null;
  readonly work: number;
  readonly wait: boolean;
}

interface AcpClientState {
  readonly images: boolean;
  readonly reopens: boolean;
  readonly opening: readonly string[];
  readonly threads: ReadonlyMap<string, AcpThreadState>;
}

function readState(state: DynamicRecord): AcpClientState {
  const threads = isDynamicRecord(state.threads) ? Object.entries(state.threads) : [];
  return {
    images: state.images === true,
    reopens: state.reopens === true,
    opening: Array.isArray(state.opening) ? state.opening.filter(isString) : [],
    threads: new Map(
      threads.map(([id, thread]) => {
        const work = isDynamicRecord(thread) ? thread.work : 0;
        return [
          id,
          {
            turn: getString(thread, "turn"),
            model: getString(thread, "model"),
            work: work === "held" ? Number.POSITIVE_INFINITY : isNumber(work) ? work : 0,
            wait: isDynamicRecord(thread) && thread.wait === true,
          },
        ];
      }),
    ),
  };
}

function describedFlavor(flavor: AcpProviderOptions["flavor"]): DynamicRecord {
  return JSON.parse(
    JSON.stringify(flavor, (_name, value) => {
      if (value instanceof RegExp) return { source: value.source, flags: value.flags };
      return value instanceof Function ? { $fn: true } : value;
    }),
  );
}

export class AcpClient extends EventEmitter<AcpClientEvents> implements AgentClient {
  readonly turnContext = true;
  readonly #label: string;
  readonly #errors: AcpDaemonErrors;
  readonly #tools: AcpHostTools;
  readonly #host: AcpHost;
  readonly #pending = new PendingServerRequests((request) => this.emit("request", request));
  readonly #calls = new Map<string, AbortController>();
  readonly #daemon = new ProviderDaemon({
    profile: "acpState",
    child: () => this.#child,
    closed: () => new Error(NOT_RUNNING),
    starting: () => this.#opening,
    failure: (error) => this.#errors.shown(error),
  });
  #child: ChildProcess | null = null;
  #opening: Promise<void> | null = null;
  #stopping: Promise<void> | null = null;
  #running = false;
  #state = readState({});

  constructor(
    private readonly binary: string,
    private readonly cli: AgentCliInfo,
    private readonly requestTimeoutMs: number,
    private readonly options: AcpProviderOptions,
  ) {
    super();
    const label = acpLabel(options);
    this.#label = label;
    this.#errors = new AcpDaemonErrors(label, (text) => this.#host.redact(text));
    this.#tools = new AcpHostTools(options, {
      label,
      environment: () => acpEnvironment(cli, options),
      call: (...call) => this.#callTool(...call),
      turnId: (threadId) => this.#state.threads.get(threadId)?.turn ?? null,
      diagnostic: (text) => this.#host.diagnostic(text),
    });
    this.#host = new AcpHost(cli, options, this.#errors, this.#tools, this.#pending, {
      diagnostic: (text, origin) => this.emit("diagnostic", text, origin),
      exit: (error, ended) => this.#exited(error, ended),
      state: (state) => {
        this.#state = readState(state);
      },
      agent: (key) => this.#agentCalls(key),
    });
  }

  get provider(): AgentProvider {
    return this.options.provider;
  }
  get contextCompaction(): "handoff" | "unsupported" {
    return this.options.flavor.contextCompaction ?? "unsupported";
  }
  get provisionalAnswers(): boolean {
    const { streamAnswerBeforePromptReturns, promptOpenForBackgroundTasks } = this.options.flavor;
    return streamAnswerBeforePromptReturns === true && !promptOpenForBackgroundTasks;
  }
  get running(): boolean {
    return this.#running;
  }
  readonly compactsItself = (): boolean => this.options.flavor.compactsItself === true;
  readonly mcpToolsFixedAtStart = (): boolean => this.options.flavor.mcpToolsFixedAtStart === true;
  readonly quietAnswerMarker = (): boolean => this.options.flavor.quietAnswerMarker === true;
  readonly catalogAsMcpTools = (): boolean => this.options.flavor.catalogAsMcpTools === true;
  readonly imageInput = (): boolean => this.#state.images;
  readonly sessionMcpServerName = (config: McpServerConfig, cwd: string): string =>
    this.#tools.serverName(config, this.#tools.ownNames(cwd));
  readonly carriedSessionId = (sessionId: string): Effect.Effect<string | null, ProviderClientOperationError> =>
    this.options.carriedSessionId?.(sessionId) ?? Effect.succeed(null);

  start(): void {
    if (this.#running) return;
    const target = this.#host.target(null);
    this.#running = true;
    if (this.#stopping) {
      this.#opening = this.#stopping.then(() => {
        this.#opening = null;
        this.#launch(target);
      });
    } else this.#launch(target);
  }

  readonly stop = Effect.fn("AcpClient.stop")(function* (this: AcpClient) {
    this.#running = false;
    this.#stopping ??= this.#close().finally(() => {
      this.#stopping = null;
    });
    const stopping = this.#stopping;
    yield* providerCall(() => stopping);
  }, Effect.uninterruptible);

  markTurnsStoppedForShutdown(): void {
    this.#daemon.send({ method: "stopTurns", params: {} });
  }

  request<T>(
    method: string,
    params: unknown,
    decoder: ResponseDecoder<T>,
    timeoutMs?: number,
  ): Effect.Effect<T, ProviderClientOperationError> {
    return Effect.gen({ self: this }, function* () {
      const given = yield* providerSync(() => this.#requestParams(method, params));
      const response: unknown = yield* method === "thread/read" && given.includeTurns === true
        ? this.#readTurns(given)
        : this.#call<unknown>("request", { method, params: given, timeoutMs });
      if (method === "thread/start" || method === "thread/resume")
        this.#noteThread(params, response, method === "thread/resume");
      return yield* providerSync(() => decoder(response));
    });
  }

  notify(): void {}

  respond(id: RequestId, result: unknown): void {
    this.#pending.resolve(id, result);
  }

  respondError(id: RequestId, error: RpcError): void {
    this.#pending.reject(id, error);
  }

  readonly readHistory: ReadProviderHistory = (request, consume) =>
    Effect.gen({ self: this }, function* () {
      const token = randomUUID();
      this.#host.reads.set(token, { request, consume });
      const { threadId, cwd, items, providerOnly } = request;
      yield* this.#call("readHistory", { token, threadId, cwd, items, providerOnly }).pipe(
        Effect.onInterrupt(() => this.#call("cancelHistory", { threadId }).pipe(Effect.ignore)),
        Effect.ensuring(Effect.sync(() => this.#host.reads.delete(token))),
      );
    });

  readSessionSettings(threadId: string): Effect.Effect<AgentSessionSettingsSnapshot, ProviderClientOperationError> {
    return this.#call("readSettings", { threadId });
  }

  setSessionSetting(
    threadId: string,
    configId: string,
    value: AgentSessionSettingValue,
  ): Effect.Effect<AgentSessionSettingsSnapshot, ProviderClientOperationError> {
    return this.#call("setSetting", { threadId, configId, value });
  }

  releaseThread(threadId: string): Effect.Effect<void, ProviderClientOperationError> {
    return this.#release("releaseThread", { threadId });
  }

  releaseIdleThreads(): Effect.Effect<void, ProviderClientOperationError> {
    return this.#release("releaseIdle", {});
  }

  releaseQuietBackgroundThreads(): Effect.Effect<void, ProviderClientOperationError> {
    return this.#release("releaseQuiet", {});
  }

  canReleaseProcess(): boolean {
    return this.#state.threads.size === 0 || (!this.runsBackgroundWork() && this.#state.reopens);
  }

  runsBackgroundWork(): boolean {
    const now = Date.now();
    return [...this.#state.threads.values()].some((thread) => thread.work > now);
  }

  runsTurn(threadId: string, turnId: string): boolean {
    return this.#state.opening.includes(threadId) || this.#state.threads.get(threadId)?.turn === turnId;
  }

  wakesAfterBackgroundWork(threadId: string): Effect.Effect<boolean, ProviderClientOperationError> {
    return Effect.succeed(this.#state.threads.get(threadId)?.wait === true);
  }

  callRelayedMcpTool(
    threadId: string,
    config: McpServerConfig,
    tool: string,
    args: McpToolArguments,
  ): Effect.Effect<RelayedMcpToolOutcome | null> {
    return this.#tools.relay(threadId, config)?.callTool(tool, args) ?? Effect.succeed(null);
  }

  relaysMcpServer(threadId: string, config: McpServerConfig): boolean {
    return this.#tools.relay(threadId, config) !== undefined;
  }

  readUsageText(_model: string, prompt: string): Effect.Effect<string | null, ProviderClientOperationError> {
    const token = randomUUID();
    return this.#call<string | null>("usageText", { prompt, token }).pipe(
      Effect.onInterrupt(() => this.#call("cancelUsage", { token }).pipe(Effect.ignore)),
    );
  }

  contextWindow(threadId: string): number | null {
    const thread = this.#state.threads.get(threadId);
    return (thread && this.options.customEndpoint?.(thread.model)?.contextWindow) ?? null;
  }

  servesLocalModel(threadId: string): boolean {
    const thread = this.#state.threads.get(threadId);
    return thread !== undefined && this.options.localModel?.(thread.model) === true;
  }

  #launch(target: DynamicRecord): void {
    if (!this.#running) return this.#host.releaseTemp(target.temp);
    const child = this.#child ?? this.#spawn();
    this.#daemon.call("start", { config: this.#config(), target }).catch((error: unknown) => {
      if (this.#child === child) this.#exited(this.#errors.shown(error), true);
    });
  }

  #spawn(): ChildProcess {
    const child = spawn(this.binary, [], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    this.#child = child;
    this.#daemon.listen(
      child,
      logger,
      (frame) => this.#receive(child, frame),
      (message) => this.#daemonEnded(child, message),
    );
    return child;
  }

  #config(): DynamicRecord {
    const { cli, options } = this;
    return {
      provider: options.provider,
      command: basename(cli.executable),
      label: this.#label,
      flavor: describedFlavor(options.flavor),
      options: Object.fromEntries(
        Object.entries(options).flatMap(([name, value]) => (value === undefined || value === null ? [] : [[name, true]])),
      ),
      notes: { wake: BACKGROUND_WAKE_NOTE, selfWake: SELF_WAKE_NOTE },
      requestTimeoutMs: this.requestTimeoutMs,
      turnStallMs: options.turnStallMs,
      firstUpdateMs: options.firstUpdateMs,
      signInMessage: options.signInMessage,
      capabilities: OPENBOT_ACP_CLIENT_CAPABILITIES,
      clientInfo: OPENBOT_ACP_CLIENT_INFO,
      encodesModelIds: options.encodesModelIds,
      allowNoModels: options.allowNoModels === true,
      noModelsWhenSignedOut: options.noModelsWhenSignedOut === true,
      keepsHistory: options.history?.append !== undefined,
      profileGeneration: options.profileGeneration === true,
      mediaGeneration: options.mediaGeneration === true,
      confine: options.confine !== undefined,
    };
  }

  #requestParams(method: string, params: unknown): DynamicRecord {
    const given = isDynamicRecord(params) ? params : {};
    const model = MODEL_REQUESTS.has(method) ? getString(given, "model") : null;
    const encoding = this.options.encodesModelIds;
    const value = encoding === "whole" ? providerModelValue : providerModelValueAfterProvider;
    return {
      ...given,
      ...(model === null || encoding === undefined ? {} : { model: value(model) }),
      ...(method === "thread/start" || method === "thread/resume"
        ? { computerUse: computerUseParam(given), openbotAgentId: mcpAgentParam(given) }
        : {}),
    };
  }

  readonly #readTurns = Effect.fn("AcpClient.readTurns")(function* (this: AcpClient, params: DynamicRecord) {
    const threadId = requiredString(params, "threadId");
    const cwd = getString(params, "cwd");
    const fragments: ProviderHistoryFragment[] = [];
    yield* this.readHistory({ threadId, items: "full", ...(cwd === null ? {} : { cwd }) }, (fragment) =>
      Effect.sync(() => {
        fragments.push(fragment);
        return true;
      }),
    );
    return yield* this.#call<unknown>("readTurns", { threadId, fragments });
  });

  #noteThread(params: unknown, response: unknown, resumes: boolean): void {
    const id = getString(getRecord(response, "thread"), "id");
    if (id !== null) this.#host.context.set(id, params, resumes && getString(params, "threadId") === id);
  }

  #call<T>(method: string, params: DynamicRecord): Effect.Effect<T, ProviderClientOperationError> {
    return Effect.tryPromise({
      try: async () => JSON.parse(JSON.stringify((await this.#daemon.call(method, params)) ?? null)),
      catch: providerFailure,
    });
  }

  #release(method: string, params: DynamicRecord): Effect.Effect<void, ProviderClientOperationError> {
    return this.#running ? this.#call<unknown>(method, params).pipe(Effect.asVoid) : Effect.void;
  }

  #agentCalls(agent: number | null): AcpAgentCalls {
    const send = async (method: string, params: unknown) =>
      JSON.parse(JSON.stringify((await this.#daemon.call("agentCall", { agent, method, params })) ?? {}));
    return {
      authenticate: (params) => send("authenticate", params),
      extMethod: (method, params) => send(method, params),
    };
  }

  #callTool(...[params, signal, detachAfterMs, subagent]: Parameters<BridgeRoute["call"]>): ReturnType<BridgeRoute["call"]> {
    return Effect.gen({ self: this }, function* () {
      const { threadId, turnId } = params;
      const begun = yield* this.#call<DynamicRecord>("toolBegin", { threadId, turnId });
      if (isToolResult(begun.refused)) return begun.refused;
      const owned = begun.owned === true;
      const limits = [begun.answerBeforeMs, owned ? detachAfterMs : undefined].filter(isNumber);
      const answerBeforeMs = limits.length > 0 ? Math.min(...limits) : undefined;
      const ending = { threadId, turnId, owned, noUpdateTool: params.tool === ROUTINE_NO_UPDATE_TOOL };
      const result = yield* this.#pending
        .call("item/tool/call", params, signal, detachAfterMs, answerBeforeMs, subagent)
        .pipe(Effect.onError(() => this.#call("toolEnd", ending).pipe(Effect.ignore)));
      yield* this.#call("toolEnd", { ...ending, result: result ?? null });
      if (!isToolResult(result)) return yield* providerFailure(new Error("OpenBot returned an invalid dynamic tool result."));
      return result;
    });
  }

  #receive(child: ChildProcess, { event, params }: DaemonEvent<"acpState">): void {
    if (event === "notification") this.#notify(params.method, isDynamicRecord(params.params) ? params.params : {});
    else if (event === "callback") {
      const given = isDynamicRecord(params.params) ? params.params : {};
      if (params.method === "abort") this.#calls.get(String(given.call))?.abort(given.reason);
      else void this.#answer(child, params.callbackId, params.method, given);
    }
  }

  #notify(method: string, given: DynamicRecord): void {
    const params = this.#host.masked(given);
    const subagents = method === "turn/subagents/updated" && Array.isArray(params.subagents) ? params.subagents : null;
    this.emit("notification", {
      method,
      params: subagents ? { ...params, subagents: clampConversationSubagents(subagents) ?? [] } : params,
    });
  }

  async #answer(child: ChildProcess, callbackId: string, method: string, params: DynamicRecord): Promise<void> {
    const reply = (name: string, answer: DynamicRecord) => {
      if (callbackId) child.stdin?.write(`${JSON.stringify({ method: name, params: { callbackId, ...answer } })}\n`);
    };
    const controller = new AbortController();
    this.#calls.set(callbackId, controller);
    try {
      const answer = this.#host.calls[method]?.(params, controller.signal);
      const result = isHostEffect(answer)
        ? Result.getOrThrowWith(
            await Effect.runPromise(Effect.result(answer), { signal: controller.signal }),
            (failure) => failure,
          )
        : await answer;
      reply("callbackResult", { result: result ?? null });
    } catch (error) {
      reply("callbackError", { error: this.#errors.describe(error) });
    } finally {
      this.#calls.delete(callbackId);
    }
  }

  #exited(error: Error, ended: boolean): void {
    const child = this.#child;
    if (ended) {
      this.#running = false;
      setTimeout(() => {
        if (child && this.#child === child && !this.#running) Effect.runFork(this.stop().pipe(Effect.ignore));
      }, END_GRACE_MS).unref();
    }
    this.emit("exit", error);
  }

  #daemonEnded(child: ChildProcess, message: string): void {
    if (this.#child !== child) return;
    this.#dropDaemon();
    if (this.#running) this.#exited(new Error(message), true);
  }

  #dropDaemon(): void {
    this.#forgetDaemon();
    this.#host.endProcesses();
    this.#pending.rejectAll("ACP session stopped.");
    Effect.runFork(this.#tools.stop().pipe(Effect.ignore));
  }

  #forgetDaemon(): void {
    this.#child = null;
    this.#daemon.rejectAll(() => new Error(CLOSED));
    this.#state = readState({});
    for (const call of this.#calls.values()) call.abort();
  }

  async #close(): Promise<void> {
    const child = this.#child;
    if (!child) return;
    const stopped = await stoppedInTime(this.#daemon.stopAndWait(child));
    if (this.#child !== child) return;
    if (stopped) {
      this.#forgetDaemon();
      closeDaemonProcess(child);
    } else {
      logger.warn("The ACP daemon did not stop in time, so OpenBot ended it.", { provider: this.provider });
      this.#dropDaemon();
      child.kill("SIGKILL");
    }
  }
}

function stoppedInTime(stop: Promise<void>): Promise<boolean> {
  return new Promise((done) => {
    const limit = setTimeout(done, STOP_LIMIT_MS, false);
    void stop.then(() => {
      clearTimeout(limit);
      done(true);
    });
  });
}

const isToolResult = (value: unknown): value is DynamicToolResult =>
  isDynamicRecord(value) && value.success !== undefined && Array.isArray(value.contentItems);

export function createAcpAgentClient(
  cli: AgentCliInfo,
  requestTimeoutMs: number,
  options: AcpProviderOptions,
): AgentClient {
  const binary = daemonBinary("acp");
  if (!binary) throw new Error("Native operation is unavailable.");
  return new AcpClient(binary, cli, requestTimeoutMs, options);
}
