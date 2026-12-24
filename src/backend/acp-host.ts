import { readFile } from "node:fs/promises";
import { agentProviderName } from "@openbot/contracts/agent-providers";
import { attachmentMimeTypeForName } from "@openbot/contracts/attachment-files";
import {
  type DynamicRecord,
  isDynamicRecord,
  isFunction,
  isNumber,
  isObjectValue,
  isString,
} from "@openbot/contracts/runtime-values";
import { sourceTemplates, sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { classifyFailure } from "@openbot/telemetry";
import { classifyUserError } from "@openbot/user-errors";
import { Effect } from "effect";
import type { AcpDaemonErrors } from "./acp-daemon-errors";
import type { AcpHostTools } from "./acp-host-tools";
import type { AcpAgentCalls, AcpProviderOptions } from "./acp-shared";
import { isTurnContextBlock, SESSION_RELOAD_NOTE, withoutTurnContext } from "./agent/developer-instructions";
import { elicitationFieldQuestions } from "./agent/prompts";
import {
  isMcpSessionClosingDiagnostic,
  MCP_PROVIDER_FAILURE_TEXT,
  mcpProviderFailureKind,
} from "./agent/provider-diagnostics";
import { toolProgressText } from "./agent/thread-items";
import { visibleDynamicTools } from "./agent/tool-catalog";
import { TurnContext } from "./agent/turn-context";
import type { DiagnosticOrigin } from "./agent-client";
import { type AgentCliInfo, cliPathEnvironment, cliSpawnTarget } from "./cli";
import type { PendingServerRequests } from "./pending-server-requests";
import { maskValues, redactMcpValues } from "./mcp-redaction";
import { getArray, getString } from "./protocol";
import type { ProviderClientOperationError } from "./provider-client-effects";
import type { ProviderHistoryConsumer, ProviderHistoryRequest } from "./provider-history";
import { forgetProviderProcess, trackProviderProcess } from "./provider-processes";
import { endAbandonedProcesses } from "./provider-process-end";
import { openProviderTemp, removeProviderTemp } from "./provider-temp";

const KEPT_PROMPT_STATES = 200;
const SHOWN_TEXTS = new Set(
  "delta detail error message name prompt result step summary text title".split(" "),
);
const SHOWN_GROUPS = new Set(["item", "items", "plan", "steps", "subagents"]);
const restartNotes = new Set<string>();
const stoppedPrompts = new Map<string, unknown>();
const logger = createOpenBotLogger("acp-client");

export type AcpHostCall = (params: DynamicRecord, signal: AbortSignal) => unknown;

export interface AcpHistoryRead {
  readonly request: ProviderHistoryRequest;
  readonly consume: ProviderHistoryConsumer;
}

export interface AcpHostEvents {
  readonly diagnostic: (text: string, origin?: DiagnosticOrigin) => void;
  readonly exit: (error: Error, ended: boolean) => void;
  readonly state: (state: DynamicRecord) => void;
  readonly agent: (key: number | null) => AcpAgentCalls;
}

export const isHostEffect = (value: unknown): value is Effect.Effect<unknown, unknown> => Effect.isEffect(value);

const text = (params: DynamicRecord, name: string): string => getString(params, name) ?? "";

function member(root: unknown, path: string): { owner: unknown; value: unknown } {
  let owner: unknown;
  let value = root;
  for (const name of path.split(".")) {
    owner = value;
    value = value instanceof Object ? Reflect.get(value, name) : undefined;
  }
  return { owner, value };
}

function plain(value: unknown): unknown {
  if (value === undefined) return null;
  return isObjectValue(value)
    ? JSON.parse(JSON.stringify(value, (_name, item) => (item instanceof Map ? Object.fromEntries(item) : item)))
    : value;
}

export class AcpHost {
  readonly context = new TurnContext();
  readonly reads = new Map<string, AcpHistoryRead>();
  readonly #processes = new Set<number>();
  readonly #temps = new Set<string>();

  constructor(
    readonly cli: AgentCliInfo,
    readonly options: AcpProviderOptions,
    private readonly errors: AcpDaemonErrors,
    private readonly tools: AcpHostTools,
    private readonly pending: PendingServerRequests,
    private readonly events: AcpHostEvents,
  ) {}

  get label(): string {
    return acpLabel(this.options);
  }

  readonly redact = (value: string): string => {
    const secrets = (this.options.redactValues?.() ?? []).filter((secret) => secret.length >= 4);
    const shown = secrets.reduce((text, secret) => text.split(secret).join("[redacted]"), redactText(value));
    return redactMcpValues(shown, this.tools.secrets());
  };

  masked(value: DynamicRecord): DynamicRecord {
    const secrets = this.tools.secrets();
    return secrets.length === 0 ? value : maskShownTexts(value, secrets);
  }

  readonly diagnostic = (value: string): void => this.events.diagnostic(this.redact(value));

  endProcesses(): void {
    for (const pid of this.#processes) {
      forgetProviderProcess(pid);
      endAbandonedProcesses(pid);
    }
    this.#processes.clear();
    for (const path of this.#temps) this.releaseTemp(path);
  }

  releaseTemp(path: unknown): void {
    if (isString(path) && this.#temps.delete(path)) removeProviderTemp(path);
  }

  target(argv: readonly string[] | null): DynamicRecord {
    const { cli, options } = this;
    const direct = cliSpawnTarget(cli.executable, argv ?? options.argv);
    const { command, args, windowsVerbatimArguments } = options.confine?.(direct) ?? direct;
    const environment = acpEnvironment(cli, options);
    const temp =
      argv === null && options.privateTemp ? openProviderTemp({ ...options.privateTemp, provider: this.label }) : null;
    if (temp) this.#temps.add(temp.path);
    return {
      command,
      args,
      windowsVerbatimArguments: windowsVerbatimArguments === true,
      env: { ...environment, ...temp?.env },
      temp: temp?.path ?? null,
    };
  }

  readonly calls: Readonly<Record<string, AcpHostCall>> = {
    texts: ({ keys }) => sourceTemplates(Array.isArray(keys) ? keys.filter(isString) : []),
    redact: (params) => this.redact(text(params, "text")),
    target: ({ argv }) => this.target(Array.isArray(argv) ? argv.filter(isString) : null),
    releaseTemp: ({ path }) => this.releaseTemp(path),
    process: ({ pid, running }) => this.#noteProcess(pid, running === true),
    discoveryCwd: () => this.options.discoveryCwd?.() ?? process.cwd(),
    visibleTools: () => visibleDynamicTools(this.options.provider),
    mimeType: (params) => attachmentMimeTypeForName(text(params, "path")),
    fitImage: (params) => this.#fittedImage(text(params, "path")),
    progressText: ({ item }) => toolProgressText(JSON.parse(JSON.stringify(item)), false),
    classify: (params) => ({
      cause: classifyFailure(text(params, "text")),
      auth: classifyUserError(text(params, "text")) === "auth",
    }),
    log: (params) => this.#log(params),
    diagnostic: (params) => this.diagnostic(text(params, "text")),
    agentDiagnostic: (params) => this.#agentDiagnostic(text(params, "text"), params.duringStop === true),
    exit: ({ fault, ended }) => this.events.exit(this.errors.shown(fault), ended === true),
    state: (params) => this.events.state(params),
    flavor: (params) => this.#invoke(this.options.flavor, params),
    option: (params) => this.#option(params),
    hooks: (params) => this.#updateHooks(params),
    noticeHooks: (params) => this.#noticeHooks(text(params, "method"), record(params.params)),
    toolKeys: ({ ids }) =>
      (Array.isArray(ids) ? ids : []).map(
        (id) => this.options.flavor.unsentTaskTurns?.toolCallKey(String(id)) ?? null,
      ),
    rule: (params) => this.#rule(text(params, "name"), getArray(params, "args")[0]),
    failure: (params) => this.#failure(params),
    request: (params, signal) => this.pending.call(text(params, "method"), params.params, signal),
    rejectRequests: (params) => this.pending.rejectAll(text(params, "message")),
    "tools.open": (params) =>
      this.tools.open(text(params, "key"), text(params, "threadId"), text(params, "cwd"), record(params.params)),
    "tools.call": (params) => this.#callTools(text(params, "key"), text(params, "name"), getArray(params, "args")),
    "tools.close": (params) => this.tools.close(text(params, "key")),
    "tools.stop": () => this.tools.stop(),
    mcpName: (params) => this.tools.configuredName(text(params, "cwd"), text(params, "name")),
    mcpDrop: (params) => this.#reportDrop(params),
    mcpFailure: (params) => this.#reportServerFailure(text(params, "name"), text(params, "kind")),
    turnContext: (params) => this.#turnContext(params),
    noteCompaction: (params) => this.context.noteCompaction(text(params, "threadId")),
    resendContext: (params) => this.context.resend(text(params, "threadId")),
    noteReload: (params) => void restartNotes.add(text(params, "sessionId")),
    rememberPrompts: (params) => this.#rememberPrompts(text(params, "sessionId"), params.state),
    recallPrompts: (params) => this.#recallPrompts(text(params, "sessionId")),
    forgetSession: (params) => this.#forgetSession(text(params, "sessionId")),
    "history.append": (params) =>
      this.options.history?.append?.(text(params, "threadId"), JSON.parse(JSON.stringify(this.masked(record(params.fragment))))),
    "history.stage": (params) => this.#historyStage(text(params, "token"), text(params, "stage")),
    "history.fragment": (params) => this.#historyFragment(params),
  };

  #noteProcess(pid: unknown, running: boolean): void {
    if (!isNumber(pid)) return;
    if (running) {
      this.#processes.add(pid);
      trackProviderProcess(pid, this.options.provider);
    } else if (this.#processes.delete(pid)) forgetProviderProcess(pid);
  }

  async #fittedImage(path: string): Promise<string | null> {
    const fitted = this.options.fitImage?.(await readFile(path));
    return fitted && typeof fitted === "object" ? fitted.dataUrl : null;
  }

  #log({ level, message, fields }: DynamicRecord): void {
    const shown = Object.fromEntries(
      Object.entries(record(fields)).map(([name, value]) => [name, isString(value) ? this.redact(value) : value]),
    );
    if (level === "warn") logger.warn(String(message), shown);
    else logger.info(String(message), shown);
  }

  #agentDiagnostic(value: string, duringStop: boolean): DynamicRecord {
    const shown = this.redact(value);
    this.events.diagnostic(shown, { duringStop, stderr: true });
    return { cause: this.options.causeLine?.(shown) === true };
  }

  #invoke(root: unknown, { name, args }: DynamicRecord, agent?: AcpAgentCalls): unknown {
    const { owner, value } = member(root, String(name));
    if (!isFunction(value)) return null;
    const given = (Array.isArray(args) ? args : []).map((arg: unknown) => {
      if (!isDynamicRecord(arg)) return arg;
      if ("$error" in arg) return this.errors.original(arg.$error);
      if (arg.$agent === true) return agent;
      return arg.$argv === true ? this.options.argv : arg;
    });
    const result: unknown = Reflect.apply(value, owner, given);
    return isHostEffect(result) ? Effect.map(result, plain) : plain(result);
  }

  #option(params: DynamicRecord): unknown {
    if (params.name === "modelName")
      return getArray(params, "args").map((entry) => {
        const [id, name] = Array.isArray(entry) ? entry : [];
        return this.options.modelName?.(String(id), String(name)) ?? name;
      });
    return this.#invoke(this.options, params, this.events.agent(isNumber(params.agent) ? params.agent : null));
  }

  #updateHooks({ update, firstText }: DynamicRecord): DynamicRecord {
    const { flavor } = this.options;
    const sent = JSON.parse(JSON.stringify(update));
    const content = record(record(update).content);
    const chunk = content.type === "text" && isString(content.text) ? content.text : null;
    const kind = record(update).sessionUpdate;
    const answer = kind === "agent_message_chunk" ? chunk : null;
    const tool = kind === "tool_call" || kind === "tool_call_update";
    return {
      finishedCompaction: flavor.finishedCompaction?.(sent) ?? null,
      modelRetry: flavor.modelRetryUpdate?.(sent) === true,
      retryUpdate: flavor.retryUpdate?.(sent) ?? null,
      attemptRetry: flavor.attemptRetry?.(sent) === true,
      retryNotice: answer === null ? null : (flavor.sdkHarness?.retryNotice?.(answer) ?? null),
      quota: answer === null ? null : (flavor.sdkHarness?.quota(answer) ?? null),
      mcpLoadFailure: answer !== null && firstText === true && Boolean(flavor.sdkHarness?.mcpLoadFailure(answer)),
      mediaKind: tool ? (flavor.mediaTools?.kind(sent) ?? null) : null,
      startsTask: tool && flavor.unsentTaskTurns?.startsTask(sent.toolCallId, sent.rawInput) === true,
      toolKey: tool ? (flavor.unsentTaskTurns?.toolCallKey(sent.toolCallId) ?? null) : null,
      turnContext: kind === "user_message_chunk" && chunk !== null && isTurnContextBlock(chunk),
    };
  }

  #noticeHooks(method: string, params: DynamicRecord): DynamicRecord {
    const { flavor } = this.options;
    const failure = flavor.mcpServerFailure?.(method.replace(/^_/u, ""), params) ?? null;
    return {
      compaction: flavor.compactionNotice?.(method, params) ?? null,
      retry: flavor.retryNotice?.(method, params) ?? null,
      failure,
      closing: failure !== null && isMcpSessionClosingDiagnostic(failure.reason),
    };
  }

  #rule(name: string, input: unknown): unknown {
    if (name === "elicitationFields") return elicitationFieldQuestions(input, "ACP");
    if (name === "mcpProviderFailureKind") return mcpProviderFailureKind(String(input));
    if (name === "turnContextText") {
      const shown = String(input);
      return isTurnContextBlock(shown) ? { text: withoutTurnContext(shown) } : null;
    }
    throw new Error("Native operation is unavailable.");
  }

  #failure(params: DynamicRecord): DynamicRecord {
    const { options } = this;
    const error = this.errors.original(params.error);
    const sessionId = text(params, "sessionId");
    const answer = text(params, "answer");
    const model = getString(params, "model");
    const detail = this.redact(text(params, "text"));
    const endpoint = options.customEndpoint?.(model) ?? null;
    const message =
      options.savedKeyLimitMessage?.(detail, error) ??
      options.flavor.turnFailure?.(
        error,
        detail,
        this.redact,
        this.diagnostic,
        model,
        endpoint,
        options.savedKey?.(model) ?? false,
        (provider) => options.providerKeyStored?.(provider) ?? false,
        this.label,
        () => options.providerRefusalStatus?.(sessionId) ?? null,
        () => options.savedKeyShadowed?.() ?? false,
        answer,
      ) ??
      detail;
    const request = record(params.error).kind === "rpc";
    return {
      detail,
      message,
      flavorCause: options.flavor.failureCause?.(error, answer, endpoint) ?? null,
      messageCause: classifyFailure(request ? text(params, "text") : error),
      textCause: classifyFailure(message),
    };
  }

  #callTools(key: string, name: string, args: readonly unknown[]): unknown {
    const [first, second] = args;
    if (name === "setThreadId") return this.tools.setThreadId(key, String(first));
    const session = this.tools.session(key);
    const from = Number(first);
    switch (name) {
      case "listedWithin":
        return session.listedWithin(from, isNumber(second) ? second : Number.POSITIVE_INFINITY);
      case "dropped":
        return session.dropped(from, Number(second));
      case "calledSince":
        return session.calledSince(from);
      case "reached":
        return session.reached();
      case "trace":
        return session.trace(from);
      case "renew":
        return session.renew();
      default:
        throw new Error("Native operation is unavailable.");
    }
  }

  #reportDrop(params: DynamicRecord): void {
    const name = text(params, "name");
    this.options.reportMcpDrops?.(this.options.provider, [
      {
        name: this.tools.configuredName(text(params, "cwd"), name) ?? name,
        reason: "failed_to_start",
        detail: this.redact(text(params, "detail")),
      },
    ]);
  }

  #reportServerFailure(name: string, kind: string): void {
    if (kind !== "sign_in" && kind !== "timeout") return;
    const provider = this.options.provider;
    const detail = sourceText(MCP_PROVIDER_FAILURE_TEXT[kind], { provider: agentProviderName(provider), name });
    this.options.reportMcpDrops?.(provider, [
      { name, reason: "failed_in_provider", detail, ...(kind === "sign_in" ? { signIn: true } : {}) },
    ]);
  }

  #turnContext({ threadId, params, resend, command }: DynamicRecord): DynamicRecord {
    const id = String(threadId);
    if (resend === true) this.context.resend(id);
    this.context.noteStop(id, params);
    const texts = this.context.take(id, command === true);
    return { texts: command !== true && restartNotes.delete(id) ? [SESSION_RELOAD_NOTE, ...texts] : texts };
  }

  #promptKey(sessionId: string): string {
    return `${this.options.provider}\u0000${this.options.argv[0] ?? ""}\u0000${sessionId}`;
  }

  #rememberPrompts(sessionId: string, state: unknown): void {
    const key = this.#promptKey(sessionId);
    stoppedPrompts.delete(key);
    stoppedPrompts.set(key, state);
    for (const oldest of stoppedPrompts.keys()) {
      if (stoppedPrompts.size <= KEPT_PROMPT_STATES) return;
      stoppedPrompts.delete(oldest);
    }
  }

  #recallPrompts(sessionId: string): unknown {
    const key = this.#promptKey(sessionId);
    const state = stoppedPrompts.get(key);
    stoppedPrompts.delete(key);
    return state;
  }

  #forgetSession(sessionId: string): void {
    this.context.forget(sessionId);
    stoppedPrompts.delete(this.#promptKey(sessionId));
    restartNotes.delete(sessionId);
  }

  readonly #historyStage = Effect.fn("AcpHost.historyStage")(function* (
    this: AcpHost,
    token: string,
    stage: string,
  ): Effect.fn.Return<DynamicRecord, ProviderClientOperationError> {
    const held = this.reads.get(token);
    const { read, complete, append } = this.options.history ?? {};
    if (!held) return { done: true };
    const { request, consume } = held;
    let stopped = false;
    const readStored = (from: ProviderHistoryRequest) =>
      read
        ? read(from, (fragment) =>
            consume(fragment).pipe(
              Effect.tap((more) =>
                Effect.sync(() => {
                  stopped = !more;
                }),
              ),
            ),
          )
        : Effect.void;
    if (stage !== "begin") {
      const { threadId, items, cwd } = request;
      yield* readStored(stage === "stored" ? request : { threadId, items, ...(cwd === undefined ? {} : { cwd }) });
      return {};
    }
    const reads = Boolean(read) && !request.providerOnly;
    const durable = Boolean(append && read);
    if (reads && !durable) yield* readStored(request);
    if (stopped) return { done: true };
    if (!complete || !(reads || request.providerOnly) || !(yield* complete(request))) return { durable, reads };
    if (reads && durable) yield* readStored(request);
    return { done: true };
  });

  #historyFragment({ token, threadId, durable, fragment }: DynamicRecord): unknown {
    const held = this.reads.get(String(token));
    const shown = JSON.parse(JSON.stringify(this.masked(record(fragment))));
    if (durable === true)
      return this.options.history?.append?.(String(threadId), shown).pipe(Effect.as(true)) ?? false;
    return held?.consume(shown) ?? false;
  }
}

const record = (value: unknown): DynamicRecord => (isDynamicRecord(value) ? value : {});

export const acpLabel = (options: AcpProviderOptions): string => options.label ?? agentProviderName(options.provider);

function maskStrings(value: unknown, secrets: readonly string[]): unknown {
  if (isString(value)) return maskValues(value, secrets);
  if (Array.isArray(value)) return value.map((entry) => maskStrings(entry, secrets));
  if (!isDynamicRecord(value)) return value;
  return Object.fromEntries(Object.entries(value).map(([name, field]) => [name, maskStrings(field, secrets)]));
}

function maskShownTexts(value: DynamicRecord, secrets: readonly string[]): DynamicRecord {
  const group = (field: unknown): unknown => {
    if (Array.isArray(field)) return field.map(group);
    return isDynamicRecord(field) ? maskShownTexts(field, secrets) : field;
  };
  return Object.fromEntries(
    Object.entries(value).map(([name, field]) => {
      if (SHOWN_TEXTS.has(name)) return [name, maskStrings(field, secrets)];
      return [name, SHOWN_GROUPS.has(name) ? group(field) : field];
    }),
  );
}

export function acpEnvironment(cli: AgentCliInfo, options: AcpProviderOptions): Record<string, string> {
  const inherited: Record<string, string> = {};
  for (const [name, value] of Object.entries(process.env)) if (value !== undefined) inherited[name] = value;
  return { ...inherited, ...cliPathEnvironment(cli), ...options.env, ...options.extraEnv?.() };
}
