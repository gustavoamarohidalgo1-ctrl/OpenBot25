import { EventEmitter } from "node:events";
import { agentProviderName } from "@openbot/contracts/ipc";
import { isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger } from "@openbot/logging";
import { Effect, Schema } from "effect";
import { TurnContext } from "./agent/turn-context";
import {
  type AgentClient,
  AgentProcessExitError,
  type AgentProvider,
  ProviderSessionBusyError,
  ProviderStoppedError,
  RequestTimeoutError,
} from "./agent-client";
import { cliSpawnTarget } from "./cli";
import { AppServerError } from "./codex-app-server-error";
import type { DaemonError } from "./daemon-frame";
import { LineTooLongError } from "./jsonl";
import { nativeDocument, requireNative } from "./native-request";
import { codexHomeDirectory } from "./process-confinement";
import {
  type AppServerNotification,
  type AppServerRequest,
  decodeRecordResponse,
  getRecord,
  getString,
  isRecord,
  type RequestId,
  type ResponseDecoder,
  type RpcError,
} from "./protocol";
import { type ProviderClientOperationError, providerCall, providerSync } from "./provider-client-effects";
import { type DaemonEvent, daemonBinary, ProviderDaemon } from "./provider-daemon";
import { ProviderDaemonProcess } from "./provider-daemon-process";
import type { ProviderHistoryFragment, ReadProviderHistory } from "./provider-history";

const logger = createOpenBotLogger("codex-daemon");
const REQUEST_TIMEOUT_MS = 30_000;
const DAEMON_GRACE_MS = 15_000;
const STOP_LIMIT_MS = 10_000;
const decodeTerminals = Schema.decodeUnknownSync(Schema.Struct({ data: Schema.Array(Schema.Unknown) }));

interface CodexClientEvents {
  notification: [notification: AppServerNotification];
  request: [request: AppServerRequest];
  diagnostic: [message: string];
  exit: [error: Error];
}

interface Session {
  readonly helper: ProviderDaemonProcess;
  readonly daemon: ProviderDaemon<"codex">;
}

type DaemonRequest = Extract<DaemonEvent<"codex">, { event: "request" }>;

function codexError({ kind, message, code, data, detail, errno }: DaemonError<"codex">): Error {
  switch (kind) {
    case "appServer":
      return new AppServerError(message, code ?? -1, data);
    case "busy":
      return new ProviderSessionBusyError("Codex");
    case "exitCode":
      return new AgentProcessExitError(message, detail);
    case "stopped":
      return new ProviderStoppedError("Codex", message);
    case "timeout":
      return new RequestTimeoutError("Codex", message);
    case "tooLarge":
      return new LineTooLongError("Codex");
    case "unresponsive":
      return new Error(sourceText("error.provider.codexUnresponsive"));
    default:
      return errno === undefined ? new Error(message) : Object.assign(new Error(message), { code: errno });
  }
}

const notRunning = () => new ProviderStoppedError("Codex", "Codex App Server is not running.");

async function answeredWithin(answer: Promise<unknown>, limitMs: number, method: string): Promise<unknown> {
  let deadline: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => {
    deadline = setTimeout(() => reject(new RequestTimeoutError("Codex", method)), limitMs);
  });
  try {
    return await Promise.race([answer, late]);
  } finally {
    clearTimeout(deadline);
  }
}

export class CodexDaemonClient extends EventEmitter<CodexClientEvents> implements AgentClient {
  readonly contextCompaction = "events";
  readonly provider: AgentProvider = "codex";
  readonly turnContext = true;
  readonly imageInput = (): boolean => true;
  readonly modelAddressVariable?: string;
  readonly cliVersion?: string;
  readonly #program: string;
  readonly #executable: string;
  readonly #timeoutMs: number;
  readonly #environment: Readonly<Record<string, string>>;
  readonly #context: TurnContext;
  readonly #configOverrides: readonly string[];
  readonly #toolCalls = new Map<RequestId, AbortController>();
  readonly #openThreads = new Set<string>();
  readonly #openRequests = new Set<RequestId>();
  #session: Session | null = null;
  #ending: Promise<void> = Promise.resolve();

  constructor(
    program: string,
    executable: string,
    timeoutMs = REQUEST_TIMEOUT_MS,
    environment: Readonly<Record<string, string>> = {},
    context = new TurnContext(),
    configOverrides: readonly string[] = [],
    modelAddressVariable?: string,
    cliVersion?: string,
  ) {
    super();
    this.#program = program;
    this.#executable = executable;
    this.#timeoutMs = timeoutMs;
    this.#environment = environment;
    this.#context = context;
    this.#configOverrides = configOverrides;
    if (modelAddressVariable) this.modelAddressVariable = modelAddressVariable;
    if (cliVersion) this.cliVersion = cliVersion;
  }

  get running(): boolean {
    return this.#session !== null;
  }

  homeDirectory(): string {
    return codexHomeDirectory({ ...process.env, ...this.#environment });
  }

  start(): void {
    if (this.#session) return;
    this.#openRequests.clear();
    const helper = new ProviderDaemonProcess(this.#program, "codex");
    const { child } = helper;
    const daemon = new ProviderDaemon({ profile: "codex", child: () => child, closed: notRunning, failure: codexError });
    const session = { helper, daemon };
    this.#session = session;
    daemon.listen(
      child,
      logger,
      (event) => {
        if (event.event === "diagnostic") this.emit("diagnostic", event.params.message);
        else if (event.event === "notification") this.emit("notification", event.params);
        else if (this.#session === session) this.#receive(session, event);
      },
      (message) => {
        helper.endAbandonedProvider();
        this.#fail(session, new Error(message));
        daemon.rejectAll(() => new Error(message));
      },
    );
    const overrides = this.#configOverrides.flatMap((override) => ["-c", override]);
    const start = {
      target: cliSpawnTarget(this.#executable, ["app-server", ...overrides, "--listen", "stdio://"]),
      environment: { ...process.env, ...this.#environment },
      timeoutMs: this.#timeoutMs,
      sandboxWarning: sourceText("error.agent.codexSandboxUnavailable"),
      stallMessage: sourceText("error.agent.turnStalled", { provider: agentProviderName("codex") }),
    };
    void daemon.call("start", start).then(
      (started) => helper.noteProvider(started),
      () => undefined,
    );
  }

  readonly stop = Effect.fn("CodexDaemon.stop")(function* (this: CodexDaemonClient) {
    if (this.#session) this.#end(this.#session);
    yield* Effect.promise(() => this.#ending);
  }, Effect.uninterruptible);

  #end({ helper, daemon }: Session): void {
    this.#session = null;
    for (const call of this.#toolCalls.values()) call.abort();
    this.#toolCalls.clear();
    for (const threadId of this.#openThreads) this.#context.resend(threadId);
    this.#openThreads.clear();
    this.#ending = helper.close(daemon.stopAndWait(helper.child), STOP_LIMIT_MS);
  }

  #fail(session: Session, error: Error): void {
    if (this.#session !== session) return;
    session.daemon.rejectAll(() => error);
    this.#end(session);
    this.emit("exit", error);
  }

  #receive(session: Session, { event, params }: DaemonEvent<"codex">): void {
    switch (event) {
      case "request":
        this.#receiveRequest(params);
        return;
      case "toolAbort":
        this.#toolCalls.get(params.id)?.abort();
        this.#toolCalls.delete(params.id);
        return;
      case "turnContext":
        this.#noteTurn(params.threadId, params.change);
        return;
      case "exit":
        this.#fail(session, codexError(params));
    }
  }

  #receiveRequest({ id, method, params, signal, aborted }: DaemonRequest["params"]): void {
    this.#openRequests.add(id);
    if (!signal) {
      this.emit("request", { method, id, params });
      return;
    }
    const call = new AbortController();
    if (aborted) call.abort();
    else this.#toolCalls.set(id, call);
    this.emit("request", { signal: call.signal, method, id, params });
  }

  #noteTurn(threadId: string, change: string): void {
    if (change === "compacted") {
      this.#context.noteCompaction(threadId);
    } else if (change === "started") {
      this.#openThreads.add(threadId);
    } else {
      this.#openThreads.delete(threadId);
      if (change === "failed") this.#context.resend(threadId);
    }
  }

  #call(method: string, params: unknown): Effect.Effect<unknown, ProviderClientOperationError> {
    return providerCall(() => this.#session?.daemon.call(method, params) ?? Promise.reject(notRunning()));
  }

  #callWithin(
    call: string,
    params: unknown,
    method: string,
    limitMs = this.#timeoutMs,
  ): Effect.Effect<unknown, ProviderClientOperationError> {
    return providerCall(() => {
      const answer = this.#session?.daemon.call(call, params) ?? Promise.reject(notRunning());
      return answeredWithin(answer, 2 * limitMs + DAEMON_GRACE_MS, method);
    });
  }

  #send(method: string, params: unknown): void {
    if (!this.#session) throw notRunning();
    this.#session.daemon.send({ method, params });
  }

  readonly request = Effect.fn("CodexDaemon.request")(function* <T>(
    this: CodexDaemonClient,
    method: string,
    params: unknown,
    decode: ResponseDecoder<T>,
    timeoutMs?: number,
  ) {
    const threadId = getString(params, "threadId");
    const send = (sent: unknown) =>
      this.#callWithin("request", { method, params: sent, timeoutMs }, method, timeoutMs);
    if (method === "turn/start" && threadId !== null) {
      const result = yield* this.#startTurn(threadId, params, send);
      return yield* providerSync(() => decode(result));
    }
    const result = yield* send(params);
    const newThreadId = method === "thread/start" ? getString(getRecord(result, "thread"), "id") : null;
    if (newThreadId !== null) this.#context.set(newThreadId, params, false);
    if (threadId !== null) {
      if (method === "thread/resume") this.#context.set(threadId, params, true);
      else if (method === "thread/archive" || method === "thread/delete") this.#context.forget(threadId);
      else if (method === "thread/revert") this.#context.resend(threadId);
    }
    return yield* providerSync(() => decode(result));
  });

  readonly #startTurn = Effect.fn("CodexDaemon.startTurn")(function* (
    this: CodexDaemonClient,
    threadId: string,
    params: unknown,
    send: (params: unknown) => Effect.Effect<unknown, ProviderClientOperationError>,
  ) {
    yield* this.#callWithin("checkTurn", { threadId }, "turn/start");
    let sent = params;
    if (isRecord(params) && Array.isArray(params.input)) {
      this.#context.noteStop(threadId, params);
      const blocks = this.#context.take(threadId).map((text) => ({ type: "text", text }));
      sent = { ...params, input: [...blocks, ...params.input] };
    }
    return yield* send(sent).pipe(Effect.onError(() => Effect.sync(() => this.#context.resend(threadId))));
  });

  notify(method: string, params: unknown = {}): void {
    this.#send("notify", { method, params });
  }

  respond(id: RequestId, result: unknown): void {
    this.#answer(id, { result });
  }

  respondError(id: RequestId, error: RpcError): void {
    this.#answer(id, { error });
  }

  #answer(id: RequestId, answer: { result: unknown } | { error: RpcError }): void {
    this.#toolCalls.delete(id);
    if (this.#openRequests.delete(id)) this.#send("respond", { id, ...answer });
  }

  readonly releaseThread = Effect.fn("CodexDaemon.releaseThread")(function* (
    this: CodexDaemonClient,
    threadId: string,
    resumes = false,
  ) {
    if (!resumes) this.#context.forget(threadId);
    if (this.running) yield* this.#callWithin("releaseThread", { threadId }, "thread/unsubscribe");
  });

  readonly holdsBackgroundWork = Effect.fn("CodexDaemon.holdsBackgroundWork")(function* (
    this: CodexDaemonClient,
    threadId: string,
  ) {
    const params = { threadId, limit: 1 };
    const { data } = yield* this.request("thread/backgroundTerminals/list", params, decodeTerminals);
    return data.length > 0;
  });

  readonly replaceForNextTurn = Effect.fn("CodexDaemon.replaceForNextTurn")(function* (
    this: CodexDaemonClient,
    threadIds: readonly string[],
  ) {
    return (yield* this.#call("replaceForNextTurn", { threadIds }).pipe(Effect.orElseSucceed(() => false))) === true;
  });

  readonly archiveThread = Effect.fn("CodexDaemon.archiveThread")(function* (this: CodexDaemonClient, threadId: string) {
    if (this.running) yield* this.request("thread/archive", { threadId }, decodeRecordResponse);
  });

  readonly nameThread = Effect.fn("CodexDaemon.nameThread")(function* (
    this: CodexDaemonClient,
    threadId: string,
    name: string,
  ) {
    if (this.running) yield* this.request("thread/name/set", { threadId, name }, decodeRecordResponse);
  });

  readonly threadProjectId = Effect.fn("CodexDaemon.threadProjectId")(function* (
    this: CodexDaemonClient,
    threadId: string,
  ) {
    if (!this.running) return null;
    const response = yield* this.request("thread/read", { threadId, includeTurns: false }, decodeRecordResponse);
    return getString(getRecord(response, "thread"), "projectId") || null;
  });

  readonly newestTurnId = Effect.fn("CodexDaemon.newestTurnId")(function* (this: CodexDaemonClient, threadId: string) {
    const turnId = yield* this.#call("newestTurn", { threadId });
    return isString(turnId) ? turnId : null;
  });

  readonly readHistory: ReadProviderHistory = Effect.fn("CodexDaemon.readHistory")(
    function* (this: CodexDaemonClient, request, consume) {
      const history = yield* this.#call("openHistory", request);
      const next = Effect.gen({ self: this }, function* () {
        const fragment = yield* this.#call("nextHistory", history);
        if (!isRecord(fragment)) return false;
        return yield* consume(requireNative(nativeDocument<ProviderHistoryFragment>("json", JSON.stringify(fragment))));
      });
      yield* next.pipe(
        Effect.repeat({ while: (more) => more }),
        Effect.ensuring(this.#call("closeHistory", history).pipe(Effect.ignore)),
      );
    },
  );
}

export function createCodexAppServerClient(
  executable: string,
  timeoutMs?: number,
  environment?: Readonly<Record<string, string>>,
  context?: TurnContext,
  configOverrides?: readonly string[],
  modelAddressVariable?: string,
  cliVersion?: string,
): AgentClient {
  return new CodexDaemonClient(
    requireNative(daemonBinary("codex") ?? undefined),
    executable,
    timeoutMs,
    environment,
    context,
    configOverrides,
    modelAddressVariable,
    cliVersion,
  );
}
