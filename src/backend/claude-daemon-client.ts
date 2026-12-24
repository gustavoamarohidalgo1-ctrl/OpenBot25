import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { homedir } from "node:os";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { agentProviderName, CONVERSATION_SUBAGENT_STEP_LIMIT, defaultProviderModel } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { sourceText, sourceTextByKey } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { classifyFailure } from "@openbot/telemetry";
import { Effect, Option } from "effect";
import { USER_LANGUAGE_LINE } from "./agent/openbot-personality";
import * as plan from "./agent/plan-approval";
import { isPlanLimitDiagnostic } from "./agent/provider-diagnostics";
import { ROUTINE_NO_UPDATE_TOOL } from "./agent/routine-quiet-runs";
import { BUILTIN_TOOL_CATALOG, DIRECT_BROWSER_TOOL_DEFINITIONS, visibleToolDefinitions } from "./agent/tool-catalog";
import { TurnContext } from "./agent/turn-context";
import {
  type AgentClient,
  CLAUDE_CONTEXT_COMPACTION,
  MissingClaudeSessionError,
  ProviderModelLimitedError,
  ProviderTurnActiveError,
  RequestTimeoutError,
} from "./agent-client";
import { OPENBOT_BROWSER_NAMESPACE } from "./browser-tools";
import { CHANNEL_TOOL_DEFINITIONS } from "./channel-tools";
import { claudeHistoryReader } from "./claude-history";
import { readClaudeStoredSignIn } from "./claude-stored-sign-in";
import * as workspace from "./claude-workspace-sandbox";
import { type ClaudeCliInfo, claudeTakesPromptSnapshotFlag, cliLaunchPath, cliPathEnvironment } from "./cli";
import { LOST_BACKGROUND_WORK_TAG } from "./conversation-snapshots";
import { runCauseEffect } from "./effect-boundary";
import { skillFolderNames } from "./home-skills";
import * as mcp from "./mcp-provider-shapes";
import { type StdioMcpRelay, startStdioMcpRelay } from "./mcp-stdio-relay";
import type { NativeRecord } from "./native-protocol-types";import { nativeDocument, requireNative } from "./native-request";
import { PendingServerRequests } from "./pending-server-requests";
import type { ProcessLaunch } from "./process-launch";
import {
  type AppServerNotification,
  type AppServerRequest,
  getString,
  type RequestId,
  type ResponseDecoder,
  type RpcError,
  type ThreadResponse,
} from "./protocol";
import { providerCall, providerSync, requiredString } from "./provider-client-effects";
import { closeDaemonProcess, type DaemonEvent, daemonBinary, ProviderDaemon } from "./provider-daemon";
import type { ReadProviderHistory } from "./provider-history";
import { registerProviderProcess } from "./provider-processes";
import { bridgeValue } from "./rust-backend";
import { advertisedTools } from "./tool-descriptions";
import { endWindowsProcessTree } from "./windows-process-tree";

interface ClientEvents {
  notification: [notification: AppServerNotification];
  request: [request: AppServerRequest];
  exit: [error: Error];
  diagnostic: [message: string];
}

export interface ClaudeClientOptions {
  requestTimeoutMs?: number | undefined;
  mcpServers?: mcp.McpServerSource | undefined;
  reportMcpDrops?: mcp.McpDropReporter | undefined;
  mcpToolRuntimes?: mcp.McpToolRuntimeSource | undefined;
  mcpEndpoint?: mcp.McpEndpointSource | undefined;
  stateDirectory?: string | undefined;
  historyIndexDirectory?: string | undefined;
  agentEnvironment?: (() => Readonly<Record<string, string>>) | undefined;
  fallbackApiKey?: (() => string | null) | undefined;
  userSetup?: (() => boolean) | undefined;
  launchProcess?: ProcessLaunch | undefined;
  waitsForPerson?: ((threadId: string, turnId: string) => boolean) | undefined;
  homeSetupDirectory?: (() => string | null) | undefined;
  timing?: Readonly<Record<string, number>> | undefined;
}

interface Connection {
  readonly child: ReturnType<typeof spawn>;
  readonly daemon: ProviderDaemon<"claudeState">;
  readonly processes: Set<number>;
}

const NOT_RUNNING = "Claude Agent SDK is not running.";
const STOPPED = "Claude session stopped.";
const CHANNEL_ANSWER_TOOLS = ["channel_result", "channel_reply"];
const QUIET_BACKGROUND_MS = 30 * 60_000;
const REQUEST_TIMEOUT_MS = 30_000;
const STOP_TIMEOUT_MS = 8_000;
const logger = createOpenBotLogger("claude-query");
const knownSignIns = new Map<string, unknown>();
const listedModels = new Set<string>();

const record = (value: unknown): DynamicRecord => (isDynamicRecord(value) ? value : {});
const textField = (record: DynamicRecord, name: string): string => getString(record, name) ?? "";

function endProcesses({ processes }: Connection): void {
  for (const pid of processes) {
    if (process.platform === "win32") void Effect.runPromise(endWindowsProcessTree(pid).pipe(Effect.ignore));
    else
      try {
        process.kill(-pid, "SIGKILL");
      } catch {}
  }
  processes.clear();
}

async function stopDaemon(connection: Connection): Promise<unknown> {
  const answer = await new Promise<unknown>((resolve) => {
    const limit = setTimeout(resolve, STOP_TIMEOUT_MS, null);
    const settle = (value: unknown) => {
      clearTimeout(limit);
      resolve(value);
    };
    connection.daemon.call("stop", {}).then(settle, () => settle(null));
  });
  if (answer === null) {
    connection.child.kill("SIGKILL");
    endProcesses(connection);
  } else closeDaemonProcess(connection.child);
  return record(answer).value;
}

function daemonText(value: unknown): unknown {
  if (!isDynamicRecord(value) || !isString(value.key)) return value;
  const fields: Record<string, string | number> = {};
  for (const [name, field] of Object.entries(record(value.params)))
    if (isString(field) || isNumber(field)) fields[name] = name === "provider" ? agentProviderName("claude") : field;
  return sourceTextByKey(value.key, fields);
}

function daemonFailure({ kind, message }: DynamicRecord): Error {
  const text = String(daemonText(message));
  switch (kind) {
    case "missingSession":
      return new MissingClaudeSessionError(text);
    case "turnActive":
      return new ProviderTurnActiveError("Claude");
    case "timeout":
      return new RequestTimeoutError("Claude", text);
    case "model": {
      const cause = classifyFailure(text);
      const limited = (cause === "rate_limit" || cause === "usage_limit") && !isPlanLimitDiagnostic(text);
      return limited ? new ProviderModelLimitedError(text) : new Error(text);
    }
    default:
      return new Error(text);
  }
}

function shownNotification(method: string, params: DynamicRecord): DynamicRecord {
  const shown = { ...params };
  for (const name of ["message", "detail", "reason"]) if (name in shown) shown[name] = daemonText(shown[name]);
  if (method !== "error" || !("processExited" in shown)) return shown;
  const { processExited: _, ...error } = shown;
  return classifyFailure(String(error.message)) === "unknown" ? { ...error, causeCode: "provider_exited" } : error;
}

function hostedTools() {
  const listed = (tools: Parameters<typeof advertisedTools>[0], isAlwaysLoaded: (name: string) => boolean) =>
    advertisedTools(tools).map((tool) => ({ ...tool, alwaysLoad: isAlwaysLoaded(tool.name) }));
  const visible = visibleToolDefinitions("claude")
    .filter((tool) => tool.name !== "ask_user")
    .map(({ name, description, shape }) => ({ name, description, shape }));
  const channel = CHANNEL_TOOL_DEFINITIONS.filter((tool) => CHANNEL_ANSWER_TOOLS.includes(tool.name));
  return {
    openbot: [
      ...listed(visible, (name) => name === ROUTINE_NO_UPDATE_TOOL),
      ...listed(channel, () => true).map((tool) => ({ ...tool, channel: true })),
    ],
    [OPENBOT_BROWSER_NAMESPACE]: listed(DIRECT_BROWSER_TOOL_DEFINITIONS, () => true),
  };
}

const daemonSettings = () => ({
  tools: hostedTools(),
  toolCatalog: BUILTIN_TOOL_CATALOG.map(({ name, namespace, tool }) => ({ name, namespace, tool })),
  identifierLimit: INPUT_LIMITS.identifier,
  messageTextLimit: INPUT_LIMITS.messageText,
  usageLimitReached: sourceText("error.provider.usageLimitReached"),
  planApproval: {
    approve: plan.PLAN_APPROVE,
    stop: plan.PLAN_STOP,
    planModeOff: plan.PLAN_MODE_OFF,
    planStopped: plan.PLAN_STOPPED,
    planUnanswered: plan.PLAN_UNANSWERED,
  },
  lostWorkTag: LOST_BACKGROUND_WORK_TAG,
  languageLine: USER_LANGUAGE_LINE,
  subagentStepLimit: CONVERSATION_SUBAGENT_STEP_LIMIT,
  defaultModel: defaultProviderModel("claude"),
});

const orWarn = (warning: string) =>
  Effect.catch(({ cause }: { readonly cause: unknown }) =>
    Effect.sync(() => {
      logger.warn(warning, { error: cause });
      return null;
    }),
  );

const threadConfig = (request: DynamicRecord) =>
  requireNative(nativeDocument<NativeRecord<"ClaudeThreadConfig">>("object", JSON.stringify(request.config)));

const checkWrite = Effect.fn("ClaudeDaemonStateClient.checkWrite")(function* (request: DynamicRecord) {
  const { cwd, additionalDirectories, excludedFolders, writeAreas } = threadConfig(request);
  const tool = textField(request, "tool");
  const excluded = yield* workspace.claudeWriteInExcluded(tool, request.input, cwd, excludedFolders);
  if (excluded) return { excluded, outside: null };
  const outside = yield* workspace.claudeWriteOutsideRoots(
    tool,
    request.input,
    cwd,
    additionalDirectories,
    writeAreas,
  );
  return { excluded: null, outside };
});

export class ClaudeDaemonStateClient extends EventEmitter<ClientEvents> implements AgentClient {
  readonly provider = "claude" as const;
  readonly contextCompaction = CLAUDE_CONTEXT_COMPACTION;
  readonly compactsOnDemand = true;
  readonly turnContext = true;
  readonly userInputNote = true;
  readonly structuredOutput = true;
  readonly imageInput = (): boolean => true;
  readonly readHistory: ReadProviderHistory;
  readonly #cli: ClaudeCliInfo;
  readonly #options: ClaudeClientOptions;
  readonly #context = new TurnContext();
  readonly #requests = new PendingServerRequests((request) => this.emit("request", request));
  readonly #folders = new Map<string, string>();
  readonly #background = new Map<string, { tasks: number; awaitsResult: boolean }>();
  readonly #cacheTtl = new Map<string, number | null>();
  readonly #relays = new Map<string, StdioMcpRelay[]>();
  readonly #callbacks = new Map<string, AbortController>();
  #connection: Connection | null = null;
  #running = false;
  #saved: unknown = null;

  constructor(cli: ClaudeCliInfo, options: ClaudeClientOptions = {}) {
    super();
    this.#cli = cli;
    this.#options = options;
    const { CLAUDE_CONFIG_DIR, CLAUDE_CODE_PROJECT_DIR_NAME } = this.#agentEnvironment();
    const indexDirectory = options.historyIndexDirectory ?? options.stateDirectory;
    this.readHistory = claudeHistoryReader({
      ...(CLAUDE_CONFIG_DIR === undefined ? {} : { configDirectory: CLAUDE_CONFIG_DIR }),
      ...(CLAUDE_CODE_PROJECT_DIR_NAME === undefined ? {} : { projectDirectoryName: CLAUDE_CODE_PROJECT_DIR_NAME }),
      ...(indexDirectory === undefined ? {} : { indexDirectory }),
    });
  }

  get running(): boolean {
    return this.#running;
  }

  start(): void {
    if (this.#running) return;
    this.#connection ??= this.#connect();
    this.#running = true;
    const { daemon } = this.#connection;
    const { timing } = this.#options;
    const settings = { host: this.#host(), settings: daemonSettings(), saved: this.#saved, timing };
    void daemon.call("configure", settings).catch(() => undefined);
  }

  readonly stop = Effect.fn("ClaudeDaemonStateClient.stop")(function* (this: ClaudeDaemonStateClient) {
    const connection = this.#connection;
    this.#running = false;
    this.#connection = null;
    if (connection) this.#saved = (yield* Effect.promise(() => stopDaemon(connection))) ?? this.#saved;
    this.#forgetRuntimes();
  }, Effect.uninterruptible);

  readonly request = Effect.fn("ClaudeDaemonStateClient.request")(function* <T>(
    this: ClaudeDaemonStateClient,
    method: string,
    params: unknown,
    decoder: ResponseDecoder<T>,
    timeoutMs?: number,
  ) {
    const answer = yield* providerCall(() => this.#answer(method, params, timeoutMs));
    return yield* providerSync(() => decoder(answer));
  });

  notify(): void {}

  respond(id: RequestId, result: unknown): void {
    this.#requests.resolve(id, result);
  }

  respondError(id: RequestId, error: RpcError): void {
    this.#requests.reject(id, error);
  }

  promptCacheTtlMs(threadId: string): number | null {
    return this.#cacheTtl.get(threadId) ?? null;
  }

  canReleaseProcess(): boolean {
    return !this.runsBackgroundWork();
  }

  runsBackgroundWork(): boolean {
    return [...this.#background.values()].some(({ tasks }) => tasks > 0);
  }

  holdsBackgroundWork(threadId: string) {
    return Effect.sync(() => {
      const work = this.#background.get(threadId);
      return work !== undefined && (work.tasks > 0 || work.awaitsResult);
    });
  }

  wakesAfterBackgroundWork(threadId: string) {
    return this.holdsBackgroundWork(threadId);
  }

  wakeAfterLostWork(threadId: string) {
    return this.#callWhileRunning("wakeAfterLostWork", { threadId });
  }

  releaseIdleThreads() {
    return this.#callWhileRunning("releaseIdle", {});
  }

  releaseQuietBackgroundThreads(quietForMs = QUIET_BACKGROUND_MS) {
    return this.#callWhileRunning("releaseQuiet", { quietForMs });
  }

  releaseThread(threadId: string, keepContext = false) {
    return Effect.suspend(() => {
      this.#folders.delete(threadId);
      if (!keepContext) this.#context.forget(threadId);
      return this.#callWhileRunning("releaseThread", { threadId, keepContext });
    });
  }

  #callWhileRunning(method: string, params: DynamicRecord) {
    return providerCall(async (): Promise<void> => {
      if (this.#running) await this.#call(method, params);
    });
  }

  async #answer(method: string, params: unknown, timeoutMs: number | undefined): Promise<unknown> {
    if (!this.#running) throw new Error(NOT_RUNNING);
    switch (method) {
      case "initialize":
        return {};
      case "plugin/list":
        return { marketplaces: [] };
      case "thread/read":
        return this.#readThread(requiredString(params, "threadId"));
      case "thread/start":
        return this.#startThread(params);
      case "thread/resume":
        return this.#resumeThread(requiredString(params, "threadId"), params);
      case "account/read": {
        const environment = { ...this.#cliEnvironment(), ...this.#agentEnvironment() };
        const storedSignIn = await runCauseEffect(readClaudeStoredSignIn(environment));
        return this.#call(method, { storedSignIn: Option.getOrNull(storedSignIn), timeoutMs });
      }
      case "account/rateLimits/read":
        return this.#call(method, {
          model: getString(params, "model"),
          timeoutMs: timeoutMs ?? this.#options.requestTimeoutMs ?? REQUEST_TIMEOUT_MS,
        });
      case "model/list":
        return this.#call(method, { timeoutMs });
      default:
        return this.#call(method, record(params));
    }
  }

  async #startThread(params: unknown): Promise<unknown> {
    const cwd = requiredString(params, "cwd");
    const answer = await this.#call("thread/start", record(params));
    const threadId = requiredString(record(answer).thread, "id");
    this.#folders.set(threadId, cwd);
    this.#context.set(threadId, params, false);
    return answer;
  }

  #resumeThread(threadId: string, params: unknown): Promise<unknown> {
    this.#folders.set(threadId, requiredString(params, "cwd"));
    this.#context.set(threadId, params, true);
    return this.#call("thread/resume", record(params));
  }

  async #readThread(threadId: string): Promise<ThreadResponse> {
    const cwd = this.#folders.get(threadId);
    const fragments: unknown[] = [];
    const request = { threadId, ...(cwd === undefined ? {} : { cwd }), items: "full" as const };
    await runCauseEffect(
      this.readHistory(request, (fragment) =>
        Effect.sync(() => {
          fragments.push(fragment);
          return true;
        }),
      ),
    );
    const thread = bridgeValue({ op: "clientPureLogic.threadFromFragments", threadId, fragments });
    return requireNative(nativeDocument<ThreadResponse>("object", JSON.stringify(thread)));
  }

  async #call(method: string, params: DynamicRecord): Promise<unknown> {
    if (!this.#connection) throw new Error(NOT_RUNNING);
    const answer = await this.#connection.daemon.call(method, { ...params, host: this.#host() });
    const { value, failure } = record(answer);
    if (isDynamicRecord(failure)) throw daemonFailure(failure);
    return value ?? undefined;
  }

  #agentEnvironment(): Readonly<Record<string, string>> {
    return this.#options.agentEnvironment?.() ?? {};
  }

  #cliEnvironment(): NodeJS.ProcessEnv {
    return {
      ...process.env,
      ...cliPathEnvironment(this.#cli),
      ...(this.#cli.source === "managed" ? { DISABLE_AUTOUPDATER: "1" } : {}),
    };
  }

  #configDirectory(): string {
    return (
      this.#agentEnvironment().CLAUDE_CONFIG_DIR ?? process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude")
    );
  }

  #host() {
    return {
      executable: this.#cli.executable,
      version: this.#cli.version,
      cliEnvironment: this.#cliEnvironment(),
      agentEnvironment: this.#agentEnvironment(),
      configDirectory: this.#configDirectory(),
      fallbackApiKey: this.#options.fallbackApiKey?.() ?? null,
      userSetup: this.#options.userSetup?.() ?? false,
      homeSetupDirectory: this.#options.homeSetupDirectory?.() ?? null,
      homeDirectory: homedir(),
      cwd: process.cwd(),
      stateDirectory: this.#options.stateDirectory ?? null,
      signIns: Object.fromEntries(knownSignIns),
      listedModels: [...listedModels],
    };
  }

  #connect(): Connection {
    const child = spawn(requireNative(daemonBinary("claude") ?? undefined), {
      stdio: ["pipe", "pipe", "pipe"],
      windowsHide: true,
    });
    registerProviderProcess(child, "claude");
    const daemon = new ProviderDaemon({
      profile: "claudeState",
      child: () => child,
      closed: () => new Error(NOT_RUNNING),
    });
    const connection = { child, daemon, processes: new Set<number>() };
    child.once("close", () => endProcesses(connection));
    daemon.listen(
      child,
      logger,
      (event) => this.#receive(connection, event),
      (message) => {
        endProcesses(connection);
        daemon.rejectAll(() => new Error(message));
        if (this.#connection !== connection) return;
        this.#connection = null;
        this.#forgetRuntimes();
        this.#exit(new Error(message));
      },
    );
    return connection;
  }

  #exit(error: Error): void {
    if (!this.#running) return;
    this.#running = false;
    this.emit("exit", error);
  }

  #forgetRuntimes(): void {
    this.#background.clear();
    for (const openId of [...this.#relays.keys()]) this.#closeRelays(openId);
    this.#requests.rejectAll(STOPPED);
  }

  #closeRelays(openId: string): void {
    for (const relay of this.#relays.get(openId) ?? []) void Effect.runPromise(relay.close().pipe(Effect.ignore));
    this.#relays.delete(openId);
  }

  #receive(connection: Connection, event: DaemonEvent<"claudeState">): void {
    if (event.event === "notification") {
      const params = record(event.params.params);
      if (event.params.method !== "openbot/claude/process") this.#notified(event.params.method, params);
      else if (!isNumber(params.pid)) return;
      else if (params.running === true) connection.processes.add(params.pid);
      else connection.processes.delete(params.pid);
    } else if (event.event === "callback")
      void this.#answerDaemon(connection, event.params.callbackId, event.params.threadId, event.params.request);
    else if (event.event === "threadExit") this.#exit(daemonFailure(event.params.error));
  }

  #notified(method: string, params: DynamicRecord): void {
    const threadId = textField(params, "threadId");
    switch (method) {
      case "openbot/claude/state":
        if (params.open === true)
          this.#background.set(threadId, {
            tasks: isNumber(params.backgroundTasks) ? params.backgroundTasks : 0,
            awaitsResult: params.awaitsResultTurn === true,
          });
        else this.#background.delete(threadId);
        return;
      case "openbot/claude/closed":
        this.#closeRelays(textField(params, "openId"));
        return;
      case "openbot/claude/turn-context":
        if (params.action === "resend") this.#context.resend(threadId);
        else if (params.action === "compacted") this.#context.noteCompaction(threadId);
        else this.#context.forget(threadId);
        return;
      case "openbot/claude/log": {
        const fields = record(params.fields);
        const shown = isString(fields.error) ? { ...fields, error: redactText(fields.error) } : fields;
        if (params.level === "info") logger.info(textField(params, "message"), shown);
        else logger.warn(textField(params, "message"), shown);
        return;
      }
      case "openbot/claude/cancel":
        this.#callbacks.get(textField(params, "callbackId"))?.abort();
        return;
      case "openbot/claude/auth":
        knownSignIns.set(textField(params, "key"), params.status);
        return;
      case "openbot/claude/listed":
        for (const model of Array.isArray(params.models) ? params.models : [])
          if (isString(model)) listedModels.add(model);
        return;
      case "openbot/claude/cache-ttl":
        this.#cacheTtl.set(threadId, isNumber(params.value) ? params.value : null);
        return;
      default:
        this.emit("notification", { method, params: shownNotification(method, params) });
    }
  }

  async #answerDaemon(
    connection: Connection,
    callbackId: string,
    threadId: string,
    request: DynamicRecord,
  ): Promise<void> {
    const { daemon } = connection;
    const controller = new AbortController();
    this.#callbacks.set(callbackId, controller);
    try {
      const result = await this.#decide(connection, threadId, request, controller.signal);
      daemon.send({ method: "callbackResult", params: { callbackId, result } });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      daemon.send({ method: "callbackError", params: { callbackId, message } });
    } finally {
      this.#callbacks.delete(callbackId);
    }
  }

  async #decide(
    connection: Connection,
    threadId: string,
    request: DynamicRecord,
    signal: AbortSignal,
  ): Promise<unknown> {
    switch (request.kind) {
      case "open":
        return runCauseEffect(this.#openResources(connection, request));
      case "turnContext":
        this.#context.noteStop(threadId, request.params);
        return this.#context.take(threadId, request.command === true);
      case "request":
        return this.#askPerson(request, signal);
      case "tool": {
        const { server: namespace, tool, turnId, arguments: input } = request;
        const params = { threadId, turnId, callId: randomUUID(), namespace, tool, arguments: input };
        return runCauseEffect(this.#requests.call("item/tool/call", params, signal));
      }
      case "writeCheck":
        return runCauseEffect(checkWrite(request));
      case "waitsForPerson":
        return this.#options.waitsForPerson?.(threadId, textField(request, "turnId")) ?? false;
      case "redact":
        return redactText(textField(request, "text"));
      default:
        return requireNative(undefined);
    }
  }

  #askPerson(request: DynamicRecord, signal: AbortSignal): Promise<unknown> {
    const params = record(request.params);
    const asked = {
      ...params,
      ...("reason" in params ? { reason: daemonText(params.reason) } : {}),
      ...("plan" in request ? { questions: [{ ...plan.planApprovalQuestion(request.plan), id: "question-0" }] } : {}),
    };
    return runCauseEffect(this.#requests.call(textField(request, "method"), asked, signal));
  }

  readonly #openResources = Effect.fn("ClaudeDaemonStateClient.openResources")(function* (
    this: ClaudeDaemonStateClient,
    connection: Connection,
    request: DynamicRecord,
  ) {
    const config = threadConfig(request);
    const { stateDirectory } = this.#options;
    const { cwd, workspaceOnly } = config;
    const launchPath = yield* cliLaunchPath(this.#cli.executable, this.#cli.source);
    const usable = config.profileGeneration
      ? null
      : yield* mcp.usableMcpServers(
          mcp.agentMcpServers(this.#options.mcpServers?.(config.agentId) ?? [], config.computerUse),
          this.#options.mcpToolRuntimes?.(),
          this.#options.mcpEndpoint,
          config.agentId,
        );
    const handoff = usable && mcp.claudeMcpServers(usable, "claude-code-mcp-client");
    if (handoff) this.#options.reportMcpDrops?.("claude", handoff.dropped);
    const environment = {
      ...this.#cliEnvironment(),
      ...(launchPath ? { PATH: launchPath } : {}),
      ...this.#agentEnvironment(),
    };
    const servers =
      handoff && !workspaceOnly
        ? yield* this.#relayServers(connection, textField(request, "openId"), handoff.servers, environment)
        : (handoff?.servers ?? null);
    const skillFolders = Array.isArray(request.skillFolders) ? request.skillFolders.filter(isString) : [];
    return {
      servers,
      needsAuthNames: (usable ?? []).flatMap((server: mcp.UsableMcpServer) =>
        server.url || (server.workingDirectory && !workspaceOnly) ? [server.config.name] : [],
      ),
      skillPlugin:
        workspaceOnly && stateDirectory
          ? yield* workspace
              .claudeWorkspaceSkillPlugin(stateDirectory, cwd)
              .pipe(orWarn("Claude starts without the skills in the workspace .claude/skills."))
          : null,
      homeSkillPlugin:
        request.userSetup === true && stateDirectory
          ? yield* workspace
              .claudeHomeSkillPlugin(stateDirectory, this.#configDirectory(), cwd)
              .pipe(orWarn("Claude starts without the skills in ~/.agents/skills."))
          : null,
      sandbox: workspaceOnly
        ? yield* workspace.claudeWorkspaceSandbox(
            config.additionalDirectories,
            config.excludedFolders,
            config.writeAreas,
          )
        : null,
      launchPath,
      skillNames: (yield* Effect.forEach(skillFolders, (folder: string) => skillFolderNames(folder))).flat(),
      promptSnapshotFlag: claudeTakesPromptSnapshotFlag(this.#cli.version),
    };
  });

  readonly #relayServers = Effect.fn("ClaudeDaemonStateClient.relayServers")(function* (
    this: ClaudeDaemonStateClient,
    connection: Connection,
    openId: string,
    servers: Record<string, mcp.ClaudeMcpServer>,
    environment: NodeJS.ProcessEnv,
  ) {
    const relays: StdioMcpRelay[] = [];
    const relayed = { ...servers };
    for (const [name, server] of Object.entries(servers)) {
      if (this.#connection !== connection) break;
      if (server.type !== "stdio" || !server.cwd) continue;
      const env: Record<string, string> = {};
      for (const [variable, value] of Object.entries({ ...environment, ...server.env }))
        if (isString(value)) env[variable] = value;
      const { command, args, cwd } = server;
      const { launchProcess } = this.#options;
      const relay = yield* startStdioMcpRelay({ command, args, env, cwd, launchProcess }).pipe(
        Effect.uninterruptible,
        orWarn("Claude starts an MCP server without its working directory."),
      );
      if (!relay) continue;
      relays.push(relay);
      relayed[name] = { type: "http", url: relay.url, headers: { Authorization: `Bearer ${relay.token}` } };
    }
    this.#relays.set(openId, relays);
    if (this.#connection !== connection) this.#closeRelays(openId);
    return relayed;
  });
}

export const createClaudeAgentClient = (cli: ClaudeCliInfo, options?: ClaudeClientOptions) =>
  new ClaudeDaemonStateClient(cli, options);
