import type {
  AgentClientFactory,
  CliSignInCommand,
  ConfinedClient,
  OwnProcess,
  ProviderIdleRelease,
  ProviderPort,
  WakeCli,
} from "./provider-runtime-types";

export type { AgentClientFactory, ProviderIdleRelease, ProviderPort } from "./provider-runtime-types";

import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { statSync } from "node:fs";
import { stat } from "node:fs/promises";
import { basename } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import type {
  AccountUsage,
  AccountUsageLimit,
  AgentEvent,
  AgentModelId,
  AgentModelOption,
  AgentProviderStatus,
  AgentStatus,
  AgentSummary,
  CapabilityState,
  CustomAgentUsage,
  CustomProviderHarness,
  CustomProviderRestart,
  McpServerConfig,
  ProviderAccountCodeLoginStatus,
  ProviderAccountPool,
  ProviderAccountPoolStrategy,
  ProviderAccountStatus,
  ProviderCodeLoginStart,
  ProviderUsageResetOutcome,
  ProviderUsageResets,
} from "@openbot/contracts/ipc";
import {
  AGENT_PROVIDERS,
  accountUsageCoversModel,
  agentProviderDescriptor,
  COMPUTER_USE_MCP_SERVER_ID,
  CUSTOM_AGENT_DEFAULT_MODEL,
  CUSTOM_AGENT_LIMITS,
  DEFAULT_PROVIDER_ACCOUNT_ID,
  GITHUB_CONNECTOR_MCP_SERVER_ID,
  isAgentProvider,
  isCustomProviderHarness,
  isKeyOnlyProvider,
  isProviderEnvironmentProvider,
  workspaceAccessEnforced,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { matchingSourceKeys, sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText } from "@openbot/logging";
import { classifyFailure } from "@openbot/telemetry";
import { classifyUserError } from "@openbot/user-errors";
import { Deferred, Effect, Exit, Fiber, Result, Schema, Scope, Semaphore } from "effect";
import { isOpenCodeInternalFailure, isOpenCodeStarting, OPENCODE_INTERNAL_FAILURE } from "./../acp-flavor-opencode";
import { devinSignInPageRelayed, googleSignInByOpenBot, startAcpAuthentication } from "./../acp-sign-in";
import * as n0 from "./../agent-client";
import * as n1 from "./../cli";
import { AppServerError } from "./../codex-app-server-error";
import { createCodexAppServerClient } from "./../codex-daemon-client";
import { readCursorUsage } from "./../cursor-usage";
import { CUSTOM_AGENT_MODELS_LISTED } from "./../custom-acp-agents-client";
import { DISK_RESTORE_WAIT_MS, diskRestoring, providerCheckTimeoutMs } from "../disk-restore";
import { causeHelpers } from "../effect-boundary";
import { isPythonKimiCli, type SignInRegion } from "../kimi-region";
import { readKimiUsage } from "../kimi-usage";
import { McpHandoffLog } from "./../mcp-handoff-log";
import { nativeInlineAdapter, requireNative } from "../native-request";
import { customProvidersOn, openCodeSignInMessage } from "./../opencode-config";
import { readOpenCodeGoUsage } from "./../opencode-usage";
import type { ProcessConfinement } from "../process-confinement";
import type { RunningProcess } from "../process-launch";
import * as n2 from "./../protocol";
import { ProviderSignInError } from "../provider-client-effects";
import * as n3 from "./../provider-drivers";
import { ProviderTempDiskSpaceError } from "../provider-temp";
import { startProviderTerminalLogin } from "../provider-terminal-login";
import { recordRestartActivity } from "../restart-activity";
import { bridgeValue } from "../rust-backend";
import { rustLogic } from "../rust-logic";
import { shortenDiagnostic } from "./../stderr-diagnostics";
import type { StoresRustContract } from "../stores-rust-contract";
import { stopProcessTree } from "../windows-process-tree";
import { normalizeAccountUsage, usageWindowHasReset, usageWindowResetSince } from "./account-usage";
import { agentTerms } from "./agent-catalog";
import { captureBrowser, signInPageByOpenBot } from "./browser-capture";
import { CliCodeLoginFailed, type CliCodePrompt, PROMPT_TIMEOUT_MS, startCliCodeLogin } from "./cli-code-login";
import { CliLoginFailed, CliLoginFlow, type CliLoginProcess, toCliLoginFailed } from "./cli-login-flow";
import { CodexLoginFlow, codexWorkspaceMissing, toCodexLoginFailed } from "./codex-login";
import { readCodexRoutesToOpenai } from "./codex-model-source";
import type { ConversationRuntime } from "./conversation-runtime";
import type { FailureContext } from "./failure-signal";
import { ModelCatalog } from "./model-catalog";
import { startMuseDeviceLogin } from "./muse-login";
import type { PoolCandidate } from "./provider-account-pool";
import type { ProviderAccountStore } from "./provider-account-store";
import { defaultUsageModel, ownApiKeyNotice, ProviderAccountFailed, ProviderAccounts } from "./provider-accounts";
import * as n4 from "./provider-diagnostics";
const callNative = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED"); const operations = callNative.required;
import * as n5 from "./provider-status";
import { hasZeroRealtimeLimit } from "./realtime-limit";
import { providerForAgent, providerLabel } from "./thread-items";
import { UsageReadGate } from "./usage-read-gate";
import { checkAgentFolders, workspaceExcludedFolders, workspaceWritableRoots } from "./workspace-sandbox";

const e = createOpenBotLogger("provider-runtime");
const t = createOpenBotLogger("provider-stderr");
const storeRules = rustLogic<StoresRustContract>("storeRules");
const usageProviderRows = (a: AgentStatus) =>
  (a.providers ?? []).flatMap(({ id, off, connectionState, signInPending, state }) =>
    isAgentProvider(id)
      ? [
          {
            id,
            order: agentProviderDescriptor(id).pickerOrder,
            off: Boolean(off),
            connecting: connectionState === "connecting",
            signInPending: Boolean(signInPending),
            available: state === "available",
            accounts: Boolean(ProviderAccounts.support(id)),
          },
        ]
      : [],
  );
const w = 30_000;
const H = 5_000;
const I = 20_000;
const J: ReadonlySet<n0.AgentProvider> = new Set(["codex"]);
const Q = (a: n0.AgentProvider) => (a === "codex" ? n2.decodeCodexAccountReadResult : n2.decodeAccountReadResult);
const S = 180_000;
const Z = 10 * 60_000;
const _ = 30 * 60_000;
const $: ReadonlySet<n0.AgentProvider> = new Set(["codex", "devin"]);
const aa = 60_000;
const ab = 60_000;
const ad = (a: n0.AgentProvider, b: ProviderIdleRelease | null): number =>
  operations.idleReleaseMsNative({
      hasIdleRelease: b !== null,
      afterMs: b?.afterMs ?? null,
      isSlowWake: $.has(a),
      slowMs: _,
      normalMs: Z,
    });
const ae = 2;
const af = 2_000;
const ag: readonly number[] = [5_000, 10_000, 20_000];
const a_ = (a: n0.AgentProvider, b: string): string => operations.releasedUsageKeyNative(a, b);
function a$(a: readonly string[]): string {
  const b = a.map((a) => {
    try {
      const b = statSync(a, { throwIfNoEntry: false });
      return b ? ba(b) : "missing";
    } catch {
      return "unreadable";
    }
  });
  return operations.versionsJoinNative(b);
}
const ba = (a: { ino: number; size: number; mtimeMs: number }): string => `${a.ino}:${a.size}:${a.mtimeMs}`;
function bd(a: unknown): boolean {
  const b = a instanceof Error && "code" in a ? a.code : null;
  return operations.missingEntryCodeNative(typeof b === "string" ? b : null);
}
const be = (a: readonly string[]) =>
  Effect.forEach(a, (a) =>
    Effect.tryPromise({ try: () => stat(a), catch: (a) => a }).pipe(
      Effect.map(ba),
      Effect.catch((a) => Effect.succeed(bd(a) ? "missing" : "unreadable")),
    ),
  ).pipe(Effect.map((a) => operations.versionsJoinNative(a)));
const bf = (provider: n0.AgentProvider, atHost: boolean): boolean =>
  operations.fromAnotherDeviceNative({ provider, atHost, isWin32: process.platform === "win32" });
const bg = 3;
const bh = (a: string, b: string): boolean =>
  operations.sameMajorVersionNative.from(
      n1.isVersion(a),
      n1.isVersion(b),
      a.split(".")[0] ?? "",
      b.split(".")[0] ?? "",
    );
const bi: readonly string[] = [
  sourceText("error.provider.realtimeLimitZero"),
  sourceText("error.provider.cpuUnsupported"),
  sourceText("error.provider.largeMemoryPages"),
  sourceText("error.provider.ipv6Missing"),
  sourceText("error.provider.geminiSettingsUnreadable"),
  sourceText("error.provider.geminiAccountSettingsUnreadable"),
  sourceText("error.provider.grokDefaultModelNotAllowed"),
];
const bj = new Set(["workspace routing discovery failed", "workspace routing discovery timed out"]);
const bk = (a: unknown): boolean => a instanceof AppServerError && bj.has(a.message);
function bl(a: ProviderOperationFailed): ProviderOperationFailed {
  e.warn("A provider could not read its account.", {
    provider: "codex",
    message: a.cause instanceof Error ? a.cause.message : null,
  });
  return new ProviderOperationFailed({
    cause: new Error(sourceText("error.provider.serviceUnreachableTryAgain", { provider: providerLabel("codex") }), {
      cause: a.cause,
    }),
  });
}
function bm(a: ProviderOperationFailed): ProviderOperationFailed {
  const b = codexWorkspaceMissing(a.cause);
  const c = operations.signInMissingWorkspaceNative(b !== null);
  return c && b ? new ProviderOperationFailed({ cause: b }) : a;
}
const bn = 1_000;
const bo = 30_000;
const bp = 4 * 60 * 60_000;
const bq = [2_000, 15_000];
const bs = Z;
const bt: readonly n0.AgentProvider[] = agentTerms("spawnEnvironmentProviders");
export interface ProviderHooks {
  bindClient(client: n0.AgentClient): void;
  onProvidersReady(): Effect.Effect<void, ProviderOperationFailed>;
  onProviderLost(client: n0.AgentClient): void;
  onClientStopped(client: n0.AgentClient): Effect.Effect<void>;
  isStopping(): boolean;
  isProviderBusy(provider: n0.AgentProvider): boolean;
  isProviderBusyApartFrom?(provider: n0.AgentProvider, agentId: string): boolean;
  isAgentBusy(agentId: string): boolean;
  isProviderAssigned(provider: n0.AgentProvider): boolean;
  afterIdleCheck?(): Effect.Effect<void>;
  onAgentClientLost(agentId: string, client: n0.AgentClient): Effect.Effect<void>;
  sharedRoot(): string;
  onProviderResumed(provider: n0.AgentProvider): void;
  onProviderHeld?(provider: n0.AgentProvider): void;
  releasePersonWaits?(provider: n0.AgentProvider): void;
  endDroppedTurns?(provider: n0.AgentProvider): Effect.Effect<void>;
  onProviderActivated(provider: n0.AgentProvider, configRevision: number): Effect.Effect<void, ProviderOperationFailed>;
  onModelsRelisted?(provider: n0.AgentProvider, configRevision: number): void;
  onAccountModelsListed?(provider: n0.AgentProvider, accountId: string): Effect.Effect<void>;
  onAccountSignedIn?(provider: n0.AgentProvider, accountId: string): Effect.Effect<void>;
  onAccountsChanged?(): void;
  onProvidersUnready?(): void;
  captureConfigRevision(): number;
  endpointsPending?(harness: CustomProviderHarness): boolean;
}
const bu: AgentStatus = {
  phase: "idle",
  cliVersion: null,
  auth: { kind: "unknown" },
  providers: AGENT_PROVIDERS.map((id) => ({ id, state: "not-started", version: null, message: null })),
  capabilities: { chat: "unavailable", browser: "ready", computerUse: "unavailable" },
  message: null,
  fullAccess: true,
};
type ProviderRuntimeSetName =
  | "replacingCli"
  | "restartsKeepingTurns"
  | "updatesWhenIdle"
  | "environmentReloadPending"
  | "usageUnreported"
  | "usageReadFailed"
  | "relisting"
  | "lateRelists"
  | "reportedMcpFailures"
  | "released"
  | "firstSignInFailureRechecked"
  | "startWaitsForUser"
  | "exitRecovery";
type ProviderRuntimeMapName =
  | "restartWaitsSince"
  | "environmentReloadWaitsSince"
  | "lastUsed"
  | "restartAttempts"
  | "startFailures"
  | "slowStarts"
  | "activatedAt"
  | "usageForgets"
  | "poolInUse"
  | "activations"
  | "ownResetCredits"
  | "lastErrors"
  | "cli"
  | "cliSources"
  | "passedOverClis"
  | "accounts"
  | "lastUsage"
  | "compactionModes"
  | "customAgentUsage"
  | "signInFiles";
type ProviderRuntimeNumberMapName =
  | "restartWaitsSince"
  | "environmentReloadWaitsSince"
  | "lastUsed"
  | "restartAttempts"
  | "startFailures"
  | "slowStarts"
  | "activatedAt"
  | "usageForgets"
  | "activations"
  | "ownResetCredits";
interface ProviderRuntimeLastError {
  message: string;
  at: number;
  serial: number;
}
interface ProviderRuntimeCustomUsage {
  prompt: string;
  text: string | null;
  readAt: number;
}
interface ProviderRuntimeSignInFile {
  paths: readonly string[];
  seen: string;
}
const bv = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "providerRuntime.drop", instance });
  } catch {
    return;
  }
});
function br(a: string, b: DynamicRecord) {
  return JSON.parse(JSON.stringify(bridgeValue({ op: `providerRuntime.${a}`, ...b })));
}
function bw(a: string, b: DynamicRecord) {
  return JSON.parse(JSON.stringify(bridgeValue({ op: `providerRuntimeLogic.${a}`, ...b })));
}
type PRLog = { level: string; message: string; fields: DynamicRecord };
function bx(a: ReturnType<typeof createOpenBotLogger>, b: readonly PRLog[]): void {
  for (const c of b) (c.level === "info" ? a.info : a.warn).call(a, c.message, c.fields);
}
function by(a: ProviderRuntime): number {
  const b = bridgeValue({ op: "providerRuntime.create" });
  if (!isDynamicRecord(b) || typeof b.instance !== "number") throw new Error("Native operation is unavailable.");
  bv.register(a, b.instance);
  return b.instance;
}
const bz = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "providerRuntimeState.drop", instance });
  } catch {
    return;
  }
});

type ProviderRuntimeExtraStatePayload = {
  instance?: number;
  provider?: n0.AgentProvider;
  offProviders?: readonly n0.AgentProvider[];
  installedCliProviders?: readonly n0.AgentProvider[];
};

function bA<T>(op: string, a: ProviderRuntimeExtraStatePayload): T {
  const b = JSON.parse(JSON.stringify({ op, ...a }));
  if (!isDynamicRecord(b)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(b)));
}

function bB(
  a: ProviderRuntime,
  b: readonly n0.AgentProvider[] | undefined,
  c: readonly n0.AgentProvider[] | undefined,
): number {
  const d = bridgeValue({
    op: "providerRuntimeState.create",
    offProviders: b ? [...b] : [],
    installedCliProviders: c ? [...c] : [],
  });
  if (!isDynamicRecord(d) || typeof d.instance !== "number") throw new Error("Native operation is unavailable.");
  bz.register(a, d.instance);
  return d.instance;
}

export class ProviderRuntime implements ProviderPort {
  readonly #cR = by(this);
  readonly #cb: number;
  #cL(name: ProviderRuntimeSetName, value: string): boolean {
    return br("setHas", { instance: this.#cR, name, value });
  }
  #cM(name: ProviderRuntimeSetName, value: string): void {
    br("setAdd", { instance: this.#cR, name, value });
  }
  #cn(name: ProviderRuntimeSetName, value: string): boolean {
    return br("setDelete", { instance: this.#cR, name, value });
  }
  #cz(name: ProviderRuntimeSetName): void {
    br("setClear", { instance: this.#cR, name });
  }
  #cF(name: ProviderRuntimeSetName): number {
    return br("setSize", { instance: this.#cR, name });
  }
  #cG(name: ProviderRuntimeSetName): n0.AgentProvider[] {
    return br("setKeys", { instance: this.#cR, name });
  }
  #co(name: ProviderRuntimeNumberMapName, key: n0.AgentProvider): number | undefined {
    return br("mapGet", { instance: this.#cR, name, key }) ?? undefined;
  }
  #bE(name: ProviderRuntimeNumberMapName, key: n0.AgentProvider, value: number | null): void {
    br("mapSet", { instance: this.#cR, name, key, value });
  }
  #cH(name: "poolInUse", key: n0.AgentProvider): string | undefined {
    return br("mapGet", { instance: this.#cR, name, key }) ?? undefined;
  }
  #cc(name: "poolInUse", key: n0.AgentProvider, value: string | null): void {
    br("mapSet", { instance: this.#cR, name, key, value });
  }
  #cp(a: n0.AgentProvider): ProviderRuntimeLastError | undefined {
    return (
      br("mapGet", {
        instance: this.#cR,
        name: "lastErrors",
        key: a,
      }) ?? undefined
    );
  }
  #cA<T>(name: ProviderRuntimeMapName, key: n0.AgentProvider): T | undefined {
    return br("mapGet", { instance: this.#cR, name, key }) ?? undefined;
  }
  #bQ<T>(name: ProviderRuntimeMapName, key: n0.AgentProvider, value: T): void {
    br("mapSet", { instance: this.#cR, name, key, value });
  }
  #cd<T>(name: ProviderRuntimeMapName): Array<[n0.AgentProvider, T]> {
    return br("mapEntries", { instance: this.#cR, name });
  }
  #ah(a: n0.AgentProvider): n0.AgentClient["contextCompaction"] | undefined {
    return this.#cA("compactionModes", a);
  }
  #ai(a: n0.AgentProvider, b: NonNullable<n0.AgentClient["contextCompaction"]>): void {
    this.#bQ("compactionModes", a, b);
  }
  #bR(a: string): ProviderRuntimeCustomUsage | undefined {
    return (
      br("mapGet", {
        instance: this.#cR,
        name: "customAgentUsage",
        key: a,
      }) ?? undefined
    );
  }
  #bd(a: string, value: ProviderRuntimeCustomUsage): void {
    br("mapSet", {
      instance: this.#cR,
      name: "customAgentUsage",
      key: a,
      value,
    });
  }
  #bo(a: n0.AgentProvider): boolean {
    return this.#cN("signInFiles", a);
  }
  #bp(a: n0.AgentProvider, b: ProviderRuntimeSignInFile): void {
    this.#bQ("signInFiles", a, b);
  }
  #aN(): number {
    return br("mapSize", { instance: this.#cR, name: "signInFiles" });
  }
  #aj(): Array<[n0.AgentProvider, ProviderRuntimeSignInFile]> {
    return this.#cd("signInFiles");
  }
  #au(): void {
    this.#cB("signInFiles");
  }
  #cO(a: n0.AgentProvider): n1.AgentCliInfo | undefined {
    return this.#cA("cli", a);
  }
  #cq(a: n0.AgentProvider): void {
    this.#cr("cli", a);
  }
  #bF(a: n0.AgentProvider, b: Pick<n1.AgentCliInfo, "source" | "incomplete">): void {
    this.#bQ("cliSources", a, b);
  }
  #aO(a: n0.AgentProvider): void {
    this.#cr("cliSources", a);
  }
  #bq(a: n0.AgentProvider): { source: n1.AgentCliInfo["source"]; version: string; incomplete?: boolean } | undefined {
    return this.#cA("passedOverClis", a);
  }
  #av(a: n0.AgentProvider, b: { source: n1.AgentCliInfo["source"]; version: string; incomplete?: boolean }): void {
    this.#bQ("passedOverClis", a, b);
  }
  #H(a: n0.AgentProvider): void {
    this.#cr("passedOverClis", a);
  }
  #ce(a: n0.AgentProvider): n2.AccountReadResult["account"] | undefined {
    return this.#cA("accounts", a);
  }
  #cf(a: n0.AgentProvider): boolean {
    return this.#cN("accounts", a);
  }
  #cg(a: n0.AgentProvider, b: n2.AccountReadResult["account"]): void {
    this.#bQ("accounts", a, b);
  }
  #br(a: n0.AgentProvider): void {
    this.#cr("accounts", a);
  }
  #bG(a: n0.AgentProvider): AccountUsage["limits"][number] | undefined {
    return this.#cA("lastUsage", a);
  }
  #bH(a: n0.AgentProvider, b: AccountUsage["limits"][number]): void {
    this.#bQ("lastUsage", a, b);
  }
  #cN(name: ProviderRuntimeMapName, key: n0.AgentProvider): boolean {
    return br("mapHas", { instance: this.#cR, name, key });
  }
  #cB(name: ProviderRuntimeMapName): void {
    br("mapClear", { instance: this.#cR, name });
  }
  #cr(name: ProviderRuntimeMapName, key: n0.AgentProvider): void {
    br("mapDelete", { instance: this.#cR, name, key });
  }
  readonly #bI: ConversationRuntime;
  readonly #cS: ProviderHooks;
  readonly #cU: (event: AgentEvent) => void;
  readonly #cs: (code: string, error: unknown, agentId?: string, context?: FailureContext) => void;
  readonly #aw: number;
  readonly #R: number;
  readonly #bs: AgentClientFactory | null;
  readonly #S: n1.BundledProviderExecutables;
  readonly #bS: n3.ProviderClientContext;
  readonly #cI = new Map<n0.AgentProvider, n0.AgentClient>();
  readonly #cC = new Map<string, ConfinedClient>();
  readonly #be = new Map<string, Deferred.Deferred<n0.AgentClient, ProviderOperationFailed>>();
  readonly #I = new WeakSet<n0.AgentClient>();
  readonly #ch: McpHandoffLog;
  readonly #ct: (text: string) => string;
  readonly #aP: ((provider: n0.AgentProvider, server: string, signInText: string) => void) | null;
  readonly #u: ((config: McpServerConfig) => void) | null;
  readonly #aQ = new WeakMap<n0.AgentClient, number>();
  readonly #cD = new Map<n0.AgentProvider, WakeCli>();
  readonly #bf = new Map<n0.AgentProvider, Deferred.Deferred<void, ProviderOperationFailed>>();
  #J = false;
  readonly #f = new Map<n0.AgentProvider, Deferred.Deferred<void, ProviderOperationFailed>>();
  #v = false;
  readonly #ax = new Map<n0.AgentProvider, NodeJS.Timeout | null>();
  #h = false;
  readonly #ay = new Map<n0.AgentProvider, unknown>();
  readonly #A = new WeakSet<n0.AgentClient>();
  readonly #bJ = new WeakMap<n0.AgentClient, number | null>();
  readonly #az = new WeakMap<n0.AgentClient, boolean>();
  readonly #K = new WeakMap<n0.AgentClient, boolean>();
  readonly #w = new WeakMap<n0.AgentClient, string>();
  readonly #ci = new Map<n0.AgentProvider, UsageReadGate>();
  readonly #bt = new Map<string, { gate: UsageReadGate; usage: AccountUsage }>();
  readonly #B = Semaphore.makeUnsafe(1);
  #cu: NodeJS.Timeout | null = null;
  #bT: NodeJS.Timeout | null = null;
  #bg = false;
  #cP: AgentStatus = structuredClone(bu);
  #aR: Deferred.Deferred<AgentStatus, ProviderOperationFailed> | null = null;
  readonly #cj: CodexLoginFlow;
  readonly #cE: CliLoginFlow;
  #T = Semaphore.makeUnsafe(1);
  #cT = Scope.makeUnsafe();
  #ak: n0.AgentProvider;
  #bh: AgentModelId | null;
  readonly #bi = new Map<n0.AgentProvider, { attempts: number; timer: NodeJS.Timeout | null }>();
  readonly #bu = new Map<n0.AgentProvider, NodeJS.Timeout>();
  #cv = 0;
  readonly #bK: ModelCatalog;
  readonly #aS: (provider: n0.AgentProvider, on: boolean) => Effect.Effect<void, ProviderOperationFailed>;
  readonly #bU: ProviderIdleRelease | null;
  readonly #L: (provider: n0.AgentProvider, installed: boolean) => Effect.Effect<void, ProviderOperationFailed>;
  readonly #aA: ProviderAccounts | null;
  constructor(a: {
    offProviders?: readonly n0.AgentProvider[];
    saveProviderUse?: (provider: n0.AgentProvider, on: boolean) => Effect.Effect<void, ProviderOperationFailed>;
    installedCliProviders?: readonly n0.AgentProvider[];
    saveInstalledCliChoice?: (
      provider: n0.AgentProvider,
      installed: boolean,
    ) => Effect.Effect<void, ProviderOperationFailed>;
    conversation: ConversationRuntime;
    hooks: ProviderHooks;
    emit: (event: AgentEvent) => void;
    emitError: (code: string, error: unknown, agentId?: string, context?: FailureContext) => void;
    requestTimeoutMs: number;
    longStartTimeoutMs?: number;
    preferredProvider: n0.AgentProvider;
    preferredModel?: AgentModelId | null;
    clientFactory: AgentClientFactory | null;
    bundledExecutables: n1.BundledProviderExecutables;
    credentials: n3.ProviderClientContext;
    mcpHandoff?: McpHandoffLog;
    redactMcp: (text: string) => string;
    reportMcpSignIn?: (provider: n0.AgentProvider, server: string, signInText: string) => void;
    recordMcpStartFailure?: (config: McpServerConfig) => void;
    accounts?: ProviderAccountStore;
    idleRelease?: ProviderIdleRelease;
  }) {
    this.#cb = bB(this, a.offProviders, a.installedCliProviders);
    this.#bU = a.idleRelease ?? null;
    this.#aS = a.saveProviderUse ?? (() => Effect.void);
    this.#L = a.saveInstalledCliChoice ?? (() => Effect.void);
    this.#bI = a.conversation;
    this.#cS = a.hooks;
    this.#cU = a.emit;
    this.#cs = a.emitError;
    this.#aw = a.requestTimeoutMs;
    this.#R = a.longStartTimeoutMs ?? S;
    this.#ak = a.preferredProvider;
    this.#bh = a.preferredModel ?? null;
    this.#bs = a.clientFactory;
    this.#S = { ...a.bundledExecutables };
    this.#bS = a.credentials;
    this.#ch = a.mcpHandoff ?? new McpHandoffLog();
    this.#ct = a.redactMcp;
    this.#aP = a.reportMcpSignIn ?? null;
    this.#u = a.recordMcpStartFailure ?? null;
    this.#cj = new CodexLoginFlow({
      bundledExecutable: () => this.#S.codex,
      installedChosen: () =>
        bA<boolean>("providerRuntimeState.installedAny", {
          instance: this.#cb,
          provider: "codex",
        }),
      createClient: (a) => {
        const b = this.#bs
          ? this.#bs("codex", a)
          : createCodexAppServerClient(
              a.executable,
              this.#aw,
              n1.cliPathEnvironment(a),
              this.#bS.codexTurnContext,
              [],
              undefined,
              a.version,
            );
        this.#ck(b);
        return b;
      },
      hasActiveClient: (a) => (a ? this.#cI.get("codex") === a : this.#cI.has("codex")),
      activate: (a, b, c, d) => this.#p("codex", a, b, c, d).pipe(toCodexLoginFailed),
      setConnecting: () => this.#g("codex", "connecting", true),
      isConnecting: () => this.#cP.providers?.find((a) => a.id === "codex")?.connectionState === "connecting",
      clearConnectionState: () => this.#b("codex"),
      setFailure: (a, b) => this.#c("codex", a, b),
    });
    this.#cE = new CliLoginFlow({
      scope: () => this.#cT,
      resolveCli: (a) => this.#U(a).pipe(toCliLoginFailed),
      authenticate: (a, b) => this.#V(a, b, { startTimeoutMs: this.#aT(a) }).pipe(toCliLoginFailed),
      activate: (a, b, c, d, e) => this.#p(a, b, c, d, e).pipe(toCliLoginFailed),
      setConnecting: (a) => this.#g(a, "connecting", true),
      clearConnectionState: (a) => this.#b(a),
      setFailure: (a, b, c) => this.#c(a, b, c),
    });
    this.#aA = a.accounts
      ? new ProviderAccounts(a.accounts, {
          scope: () => this.#cT,
          cli: (a) => (this.#cI.has(a) || this.#cL("released", a) ? this.#cO(a) : undefined),
          defaultLogin: (a) => {
            const b = this.#ce(a);
            return b ? { email: b.email ?? null, organization: b.organization ?? null } : null;
          },
          apiKey: (a) => this.#bS.apiKey(a),
          accountKey: (a, b) => this.#bS.accountKeys?.get(a, b) ?? null,
          saveAccountKey: (a, b, c) =>
            this.#bS.accountKeys
              ? this.#bS.accountKeys
                  .set(a, b, c)
                  .pipe(Effect.mapError((a) => new ProviderAccountFailed({ cause: a.cause })))
              : Effect.fail(
                  new ProviderAccountFailed({
                    cause: new Error(sourceText("error.provider.accountsUnsupported", { provider: providerLabel(a) })),
                  }),
                ),
          defaultUsesApiKey: (a) => this.ownSignInUsesKey(a),
          signInTemp: (a) => {
            const b = a === "antigravity" ? n3.antigravityTemp(this.#bS) : undefined;
            return b && { ...b, provider: providerLabel(a) };
          },
          signInVariables: (a) => this.#aU(a),
          providerVariables: (a) => (isProviderEnvironmentProvider(a) ? (this.#bS.providerEnvironment?.(a) ?? {}) : {}),
          launchProcess: this.#bS.launchProcess,
          authenticate: (a, b, accountEnvironment, c) =>
            this.#V(a, b, {
              accountEnvironment,
              interruptibleStart: true,
              ...(c ? { startTimeoutMs: this.#aT(a) } : {}),
            }).pipe(Effect.mapError((a) => new ProviderAccountFailed({ cause: a.cause }))),
          stopClient: (a) =>
            Effect.gen({ self: this }, function* () {
              yield* a.stop().pipe(Effect.ignore);
              yield* this.#cS.onClientStopped(a).pipe(Effect.ignore);
            }),
          agentClient: (a, b) =>
            [...this.#cC.values()].find((c) => c.client.provider === a && c.accountId === b)?.client ?? null,
          isAccountBusy: (a, b) =>
            [...this.#cC].some(([c, d]) => d.client.provider === a && d.accountId === b && this.#cS.isAgentBusy(c)),
          stopAgentClients: (a, b) =>
            Effect.forEach(
              [...this.#cC].filter(([, c]) => c.client.provider === a && c.accountId === b),
              ([a, b]) => this.#bL(a, b).pipe(Effect.ignore),
              { concurrency: "unbounded", discard: true },
            ),
          readUsage: (a, b) =>
            this.#bM(a, b, false).pipe(Effect.mapError((a) => new ProviderAccountFailed({ cause: a.cause }))),
          readIdleUsage: (a, b, c) =>
            this.#bv(a, b, c)?.pipe(Effect.mapError((a) => new ProviderAccountFailed({ cause: a.cause }))),
          readModels: (a) => {
            const b = n3.requireProviderDriver(a.provider).catalog;
            return this.#bK.read(a, b).pipe(
              Effect.catch((c) =>
                n5.isProviderTimeout(c.cause) && !b?.slowList ? this.#bK.read(a, b, this.#aw) : Effect.fail(c),
              ),
              Effect.map(({ models }) => models),
              Effect.catch((b) =>
                Effect.sync(() => {
                  e.warn("A provider account did not list its models.", {
                    provider: a.provider,
                    timeout: n5.isProviderTimeout(b.cause),
                  });
                  return null;
                }),
              ),
            );
          },
          resetCredits: (a) => this.#bJ.get(a),
          consumeUsageReset: (a) =>
            this.#al(a).pipe(Effect.mapError((a) => new ProviderAccountFailed({ cause: a.cause }))),
          changed: () => {
            this.#cw({});
            this.#cS.onAccountsChanged?.();
          },
          modelsListed: (a, b) =>
            (this.#cS.onAccountModelsListed?.(a, b) ?? Effect.void).pipe(Effect.forkIn(this.#cT), Effect.asVoid),
          signedIn: (a, b) => this.#cS.onAccountSignedIn?.(a, b) ?? Effect.void,
          usageChanged: (a) => this.#cU({ type: "usage-changed", usage: { limits: [structuredClone(a)] } }),
          redact: (a) => this.#ct(redactText(a)),
        })
      : null;
    this.#bK = new ModelCatalog({
      client: (provider) =>
        bA<boolean>("providerRuntimeState.offHas", {
          instance: this.#cb,
          provider,
        })
          ? undefined
          : this.#cI.get(provider),
      isSignedOut: (a) => this.signInRequired(a),
      requestTimeoutMs: this.#aw,
      recordProviderError: (a, b) => this.#M(a, b),
      startSettingsChanged: (a) =>
        this.startSettingsChanged(a).pipe(Effect.ignore, Effect.forkIn(this.#cT), Effect.asVoid),
    });
  }
  accountKind(a: n0.AgentProvider): { type: string; planType: string | null } | null {
    const b = this.#ce(a);
    return b ? { type: b.type, planType: b.planType ?? null } : null;
  }
  status(): AgentStatus {
    const a = structuredClone(this.#cP);
    if (!a.providers) return a;
    const extras: Record<
      string,
      { accounts: unknown; pool: unknown; liveVoiceAccount: string | null; endpointsPending: boolean | null }
    > = {};
    for (const b of a.providers) {
      const a =
        b.state === "available" && b.id !== "acp"
          ? this.#aA?.rows(b.id, b.email ?? null, ownApiKeyNotice(this.#ce(b.id)))?.map((a) => this.#bV(b.id, a))
          : undefined;
      const pool = a ? this.accountPool(b.id) : null;
      const liveVoiceAccount = a && b.id === "codex" ? this.liveVoiceAccount() : null;
      const endpointsPending =
        isCustomProviderHarness(b.id) && this.#cS.endpointsPending ? this.#cS.endpointsPending(b.id) : null;
      if (a !== undefined || pool !== null || liveVoiceAccount !== null || endpointsPending !== null)
        extras[b.id] = { accounts: a ?? null, pool, liveVoiceAccount, endpointsPending };
    }
    const modelSources = a.providers.flatMap((a) => {
      const b = this.#bK.source(a.id);
      return b !== undefined && b !== null ? [[a.id, b]] : [];
    });
    const providers = JSON.parse(
      JSON.stringify(
        operations.statusRowsNative({
            rows: a.providers,
            off: bA<n0.AgentProvider[]>("providerRuntimeState.offList", {
              instance: this.#cb,
            }),
            cli: this.#cd("cli"),
            cliSources: this.#cd("cliSources"),
            passedOver: this.#cd("passedOverClis"),
            lastErrors: this.#cd("lastErrors"),
            accounts: this.#cd("accounts"),
            modelSources,
            antigravityKey: this.#bS.apiKey("antigravity") !== null,
            museKey: this.#bS.apiKey("muse") !== null,
            museUnverifiedMessage: sourceText("error.provider.museAuthUnverified"),
            extras,
            restarting: [...this.#ax.keys()],
          }),
      ),
    );
    return { ...a, providers };
  }
  lastError(a: n0.AgentProvider): string | null {
    return this.#cp(a)?.message ?? null;
  }
  requireProviderOn(provider: n0.AgentProvider): void {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      throw new Error(sourceText("error.provider.off", { provider: providerLabel(provider) }));
  }
  readonly setProviderOn = Effect.fn("ProviderRuntime.setProviderOn")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: boolean,
  ) {
    if (provider === "acp")
      return yield* new ProviderOperationFailed({ cause: new Error("Invalid built-in provider.") });
    if (
      a ===
      !bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return this.status();
    if (!a) {
      if (this.#cS.isProviderAssigned(provider) || this.#cS.isProviderBusy(provider))
        return yield* new ProviderOperationFailed({
          cause: new Error(sourceText("error.provider.inUse", { provider: providerLabel(provider) })),
        });
      if (
        this.#aR ||
        this.#bf.has(provider) ||
        this.#f.has(provider) ||
        this.#cP.providers?.some((a) => a.id === provider && a.state === "checking") ||
        (provider === "codex" && this.#cj.pending) ||
        this.#cE.has(provider)
      )
        return yield* new ProviderOperationFailed({ cause: new Error(sourceText("error.provider.useBusy")) });
      bA<boolean>("providerRuntimeState.offAdd", {
        instance: this.#cb,
        provider,
      });
    }
    yield* this.#aS(provider, a).pipe(
      Effect.tapError(() =>
        Effect.sync(() => {
          if (!a)
            bA<boolean>("providerRuntimeState.offDelete", {
              instance: this.#cb,
              provider,
            });
          this.#cw({});
        }),
      ),
    );
    if (a) {
      bA<boolean>("providerRuntimeState.offDelete", {
        instance: this.#cb,
        provider,
      });
      yield* this.refreshProvider(provider);
    } else {
      this.#bw(provider);
      this.#cr("startFailures", provider);
      this.cancelProviderRestart(provider);
      this.#cn("released", provider);
      this.#cn("exitRecovery", provider);
      this.#cr("lastErrors", provider);
      yield* this.#W(provider);
      this.#cq(provider);
      this.#br(provider);
      this.#bW(provider);
      this.#cw({
        providers: n5.updateProviderStatus(this.#cP.providers, provider, {
          state: "not-started",
          version: null,
          message: null,
        }),
      });
      const a = [...this.#cI.keys(), ...this.#cG("released")];
      const b = a.includes(this.#ak) ? this.#ak : a[0];
      this.#cw({
        phase: b ? "ready" : "blocked",
        cliVersion: b ? (this.#cP.providers?.find((a) => a.id === b)?.version ?? null) : null,
        auth: b ? n3.requireProviderDriver(b).authState(this.#ce(b) ?? null) : { kind: "unknown" },
        message: null,
        capabilities: { ...this.#cP.capabilities, chat: b ? "ready" : "unavailable" },
      });
    }
    return this.status();
  }, Effect.uninterruptible).bind(this);
  readonly #U = Effect.fn("ProviderRuntime.resolveCli")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    { preferInstalled = true, wake = false }: { preferInstalled?: boolean; wake?: boolean } = {},
  ) {
    return yield* Effect.gen({ self: this }, function* () {
      yield* bC(() => this.requireProviderOn(a));
      if (a === "acp" && n3.savedCustomAgents(this.#bS).length === 0)
        return yield* new ProviderOperationFailed({
          cause: new n1.CodexCliError(sourceText("error.provider.customAgentNone"), "missing"),
        });
      const b = n3.requireProviderDriver(a);
      const c = b.cliProvider ?? a;
      const d = {
        bundledExecutable: this.#S[c],
        installedChosen: bA<boolean>("providerRuntimeState.installedAny", {
          instance: this.#cb,
          provider: c,
        }),
        preferInstalled,
      };
      const e = wake ? this.#aB(a, d) : null;
      if (e) return e;
      this.#cD.delete(a);
      const { cli, passedOver } = yield* n1
        .chooseInstalledFirst(
          (a) => b.resolveCli({ ...a, launchProcess: this.#bS.launchProcess }),
          d.bundledExecutable,
          preferInstalled,
          d.installedChosen,
          this.#cT,
        )
        .pipe(toProviderOperationFailed);
      this.#bF(a, cli);
      if (passedOver) this.#av(a, passedOver);
      else this.#H(a);
      this.#cD.set(a, { cli, fileVersion: a$([cli.executable]), ...d });
      return cli;
    }).pipe(
      Effect.onError(() =>
        Effect.sync(() => {
          this.#aO(a);
          this.#H(a);
          this.#cD.delete(a);
        }),
      ),
    );
  });
  #aB(a: n0.AgentProvider, choice: Omit<WakeCli, "cli" | "fileVersion">): n1.AgentCliInfo | null {
    const b = this.#cD.get(a);
    const c = operations.unchangedWakeCliPlanNative({
        saved: b ?? null,
        choice,
        cliSame: this.#cO(a) === b?.cli,
        fileVersion: b ? a$([b.cli.executable]) : null,
      });
    return c.useSaved === true && b ? b.cli : null;
  }
  isReady(): boolean {
    return this.#cP.phase === "ready";
  }
  signInRequired(a: n0.AgentProvider): boolean {
    return this.#cP.providers?.some((b) => b.id === a && b.state === "sign-in-required") ?? false;
  }
  hasPendingOperation(): boolean {
    return this.#bf.size + this.#f.size + this.#cF("replacingCli") > 0;
  }
  activeProcessCount(): number {
    return (
      this.#cE.size +
      this.#bf.size +
      this.#f.size +
      this.#cF("replacingCli") +
      this.#ax.size +
      this.#cF("updatesWhenIdle") +
      (this.#cj.pending ? 1 : 0)
    );
  }
  currentClient(a: n0.AgentProvider): n0.AgentClient | null {
    return this.#cI.get(a) ?? null;
  }
  clientFor(a: n0.AgentProvider): n0.AgentClient | null {
    const b = this.#cI.get(a) ?? null;
    if (b) this.#bE("lastUsed", a, Date.now());
    return b;
  }
  readonly #C = Effect.fn("ProviderRuntime.releaseIdleProviders")(function* (this: ProviderRuntime) {
    if (this.#cS.isStopping() || this.#cP.phase !== "ready") return;
    if (this.#h && !this.#cS.isProviderBusy("acp")) yield* this.reloadCustomAgents();
    for (const a of this.#cG("environmentReloadPending")) if (!this.#cS.isProviderBusy(a)) yield* this.#q(a);
    const a = Date.now();
    for (const [provider, b] of this.#cI) {
      if (b.canReleaseProcess?.() === false) {
        this.#bE("lastUsed", provider, a);
        continue;
      }
      if (this.#bx(provider)) {
        this.#bE("lastUsed", provider, a);
        continue;
      }
      const c = this.#co("lastUsed", provider);
      if (c === undefined) {
        this.#bE("lastUsed", provider, a);
        continue;
      }
      const d = this.#cS.isProviderAssigned(provider) ? ad(provider, this.#bU) : aa;
      if (a - c < d) continue;
      e.info("Stopped an idle provider CLI.", { provider });
      yield* this.#by(provider, b);
    }
    for (const [agentId, b] of this.#cC) {
      if (b.client.canReleaseProcess?.() === false) {
        b.lastUsed = a;
        continue;
      }
      if (this.#cS.isAgentBusy(agentId)) b.lastUsed = a;
      if (a - b.lastUsed < ad(b.client.provider, this.#bU)) continue;
      e.info("Stopped an idle Workspace only provider process.", { provider: b.client.provider, agentId });
      yield* this.#bL(agentId, b);
    }
  }, Effect.uninterruptible);
  #aU(a: n0.AgentProvider): Readonly<Record<string, string>> {
    return a === "antigravity" ? (this.#bS.providerEnvironment?.("antigravity") ?? {}) : {};
  }
  #bx(a: n0.AgentProvider, b?: string): boolean {
    const c =
      b === undefined
        ? this.#cS.isProviderBusy(a)
        : (this.#cS.isProviderBusyApartFrom?.(a, b) ?? this.#cS.isProviderBusy(a));
    return (
      c ||
      this.#bf.has(a) ||
      this.#f.has(a) ||
      this.isReplacingCli(a) ||
      this.#cE.has(a) ||
      (a === "codex" && this.#cj.pending)
    );
  }
  readonly #by = Effect.fn("ProviderRuntime.releaseClient")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: n0.AgentClient,
  ) {
    this.#cI.delete(a);
    this.#cM("released", a);
    this.#cr("startFailures", a);
    this.#bI.unloadClientThreads(b);
    yield* b.stop().pipe(toProviderOperationFailed).pipe(Effect.ignore);
    yield* this.#cS.onClientStopped(b);
  });
  readonly releaseSharedProcess = Effect.fn("ProviderRuntime.releaseSharedProcess")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
  ) {
    const a = this.#cI.get(provider);
    if (!a || this.#cS.isStopping() || this.#cP.phase !== "ready") return false;
    if (this.keepsSharedProcess(provider)) {
      e.info("Kept a provider CLI that holds a deleted agent's folder, because work uses it.", { provider });
      return true;
    }
    e.info("Stopped a provider CLI that holds a deleted agent's folder.", { provider });
    yield* this.#by(provider, a);
    return false;
  }, Effect.uninterruptible).bind(this);
  readonly releaseFolderProcesses = Effect.fn("ProviderRuntime.releaseFolderProcesses")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: string,
  ) {
    const b = this.#cI.get(provider);
    if (!b?.releaseFolderProcesses || this.#cS.isStopping() || this.#cP.phase !== "ready") return null;
    const c = yield* b.releaseFolderProcesses(a);
    if (c === null) return null;
    e.info(
      c
        ? "Kept a provider process that holds a deleted agent's folder, because work uses it."
        : "Stopped the provider processes that hold a deleted agent's folder.",
      { provider },
    );
    return c;
  }, Effect.uninterruptible).bind(this);
  keepsSharedProcess(a: n0.AgentProvider): boolean {
    const b = this.#cI.get(a);
    return b !== undefined && (b.canReleaseProcess?.() === false || this.#bx(a));
  }
  #N(a: n0.AgentProvider, b: number): boolean {
    if (Date.now() - b >= bp) return false;
    return this.#cI.get(a)?.runsBackgroundWork?.() === true;
  }
  readonly releaseIdleThreads = Effect.fn("ProviderRuntime.releaseIdleThreads")(function* (this: ProviderRuntime) {
    for (const a of this.#cI.values()) if (a.releaseIdleThreads) yield* a.releaseIdleThreads();
    for (const { client } of this.#cC.values()) if (client.releaseIdleThreads) yield* client.releaseIdleThreads();
  }).bind(this);
  readonly releaseQuietBackgroundThreads = Effect.fn("ProviderRuntime.releaseQuietBackgroundThreads")(function* (
    this: ProviderRuntime,
  ) {
    for (const a of this.#cI.values()) if (a.releaseQuietBackgroundThreads) yield* a.releaseQuietBackgroundThreads();
    for (const { client } of this.#cC.values())
      if (client.releaseQuietBackgroundThreads) yield* client.releaseQuietBackgroundThreads();
  }).bind(this);
  listModels(): AgentModelOption[] {
    return this.#bK.list().filter(
      (a) =>
        !bA<boolean>("providerRuntimeState.offHas", {
          instance: this.#cb,
          provider: a.provider,
        }),
    );
  }
  readonly refreshModels = Effect.fn("ProviderRuntime.refreshModels")(function* (this: ProviderRuntime) {
    const a = yield* this.#O();
    this.#cw({});
    return a;
  }).bind(this);
  createProfileClient(a: n0.AgentProvider, b?: string): n0.AgentClient {
    return this.#cl(a, b, "profile");
  }
  createMediaClient(a: n0.AgentProvider, b?: string): n0.AgentClient {
    return this.#cl(a, b, "media");
  }
  #cl(a: n0.AgentProvider, b: string | undefined, c: "profile" | "media"): n0.AgentClient {
    this.requireProviderOn(a);
    const d = this.#cO(a);
    const e = this.#aA?.account(a, b) ?? null;
    const f = n3.requireProviderDriver(a);
    const o = br("sideClientPlanApply", { instance: this.#cR,
      aO: a,
      g: this.#v,
      h: this.#cI.has(a),
      i: e !== null,
      j: e !== null ? this.#aA?.supported(a) === true : false,
      k: Boolean(this.#bs),
      l: c === "media",
      m: Boolean(f.createMediaClient),
      n: Boolean(f.createProfileClient),
    });
    if (o === "removeBusy") throw new Error(sourceText("error.provider.registryRemoveBusy"));
    if (o === "connectFirst") throw new Error(sourceText("error.provider.connectBeforeProfile"));
    if (o === "unsupported")
      throw new Error(sourceText("error.provider.accountsUnsupported", { provider: providerLabel(a) }));
    if (!d) throw new Error(sourceText("error.provider.connectBeforeProfile"));
    const p = e ? this.#aA?.environment(e) : undefined;
    if (o === "factory" && this.#bs) return this.#bs(a, d, undefined, p);
    const q = p ? { ...this.#bS, accountEnvironment: p } : this.#bS;
    if (o === "media" && f.createMediaClient) return f.createMediaClient(d, this.#aw, q);
    if (o === "profile" && f.createProfileClient) return f.createProfileClient(d, this.#aw, q);
    return f.createClient(d, this.#aw, q);
  }
  preferredProvider(): n0.AgentProvider {
    return this.#ak;
  }
  preferredModel(): AgentModelId | null {
    return this.#bh;
  }
  readonly usage = Effect.fn("ProviderRuntime.usage")(function* (
    this: ProviderRuntime,
    a?: { provider: n0.AgentProvider; model: string; accountId?: string },
    b?: n0.AgentProvider,
  ) {
    const c = Effect.timeoutOrElse({
      duration: w,
      orElse: () => Effect.fail(new ProviderOperationFailed({ cause: new Error("Usage read timed out.") })),
    });
    if (!a) {
      const f = storeRules("usageTargets", { providers: usageProviderRows(this.status()), only: b ?? null });
      const g = new Map<string, AccountUsage["limits"][number]>();
      const h = (a: n0.AgentProvider) => this.#aV(a);
      const i = (a: n0.AgentProvider) => {
        if (this.#cL("usageUnreported", a)) return null;
        const b = this.#bG(a);
        if (b && !usageWindowResetSince(b, this.#cx(a).readAt)) return b;
        return this.#cL("usageReadFailed", a) ? bI(a) : null;
      };
      const j = (a: n0.AgentProvider) =>
        Effect.gen({ self: this }, function* () {
          let b: AccountUsage;
          if (a === "opencode")
            b = normalizeAccountUsage(
              yield* readOpenCodeGoUsage(this.#bS.apiKey("opencode")).pipe(toProviderOperationFailed, c),
            );
          else if (a === "cursor")
            b = normalizeAccountUsage(yield* readCursorUsage().pipe(toProviderOperationFailed, c));
          else if (a === "kimi") {
            const d = this.#cO(a);
            if (!d) return null;
            const e = { ...process.env, ...this.#bS.agentEnvironment?.() };
            b = normalizeAccountUsage(yield* readKimiUsage(isPythonKimiCli(d), e).pipe(toProviderOperationFailed, c));
          } else {
            if (!agentProviderDescriptor(a).reportsUsage) return null;
            const d = a === "codex" ? this.#ce(a)?.type : undefined;
            if (d === "apiKey" || d === n2.CODEX_MODEL_PROVIDER_ACCOUNT_TYPE) return null;
            const e = this.#cL("released", a) && !this.#cI.has(a);
            const f = this.#aC(a);
            const g = e ? this.#bG(a) : undefined;
            const h = g && usageWindowHasReset(g) ? this.#bv(a) : undefined;
            if (f) b = yield* this.#am(a, f, defaultUsageModel(a)).pipe(c);
            else if (h) b = yield* h.pipe(c);
            else {
              if (g && !usageWindowHasReset(g)) return g;
              if (e && this.#cL("usageUnreported", a)) return null;
              const d = ProviderAccounts.support(a);
              if (e && d && !n3.isKeyAccountSupport(d) && d.usageLeavesSession) return null;
              if (this.#bX(a)) return i(a);
              if (!this.#cI.has(a)) yield* this.ensureProvider(a);
              const f = this.#cI.get(a);
              if (!f) return null;
              b = yield* this.#bM(f, defaultUsageModel(a), false).pipe(c);
              const h = b.limits[0];
              const j = this.#bG(a);
              if (j && !h?.primary && !h?.secondary && !usageWindowHasReset(j)) return j;
            }
          }
          const d = b.limits[0];
          if (!d || (!d.primary && !d.secondary)) {
            this.#cM("usageUnreported", a);
            this.#cn("usageReadFailed", a);
            return null;
          }
          this.#cy(a, b);
          return { ...d, id: a };
        });
      const k = (a: n0.AgentProvider) =>
        Effect.gen({ self: this }, function* () {
          const c = this.#co("usageForgets", a) ?? 0;
          const d = yield* this.#cx(a)
            .run({
              read: j(a),
              kept: () => i(a),
              stale: (b) => {
                const c = this.#bG(a);
                return c !== undefined && usageWindowResetSince(c, b);
              },
            })
            .pipe(
              Effect.catch((b) =>
                Effect.fail(b).pipe(
                  this.#aV(a),
                  Effect.map(() => {
                    this.#D(a, b, c);
                    return i(a);
                  }),
                ),
              ),
            );
          if (!d) return;
          g.set(a, d);
          if (b === undefined) this.#cU({ type: "usage-changed", usage: { limits: [...g.values()] } });
        });
      const l = (a: n0.AgentProvider) =>
        Effect.gen({ self: this }, function* () {
          const c = yield* this.#bz(a);
          if (c.length === 0) return;
          for (const b of c) g.set(`${a}:${b.accountId ?? ""}`, b);
          if (b === undefined) this.#cU({ type: "usage-changed", usage: { limits: [...g.values()] } });
        });
      yield* Effect.forEach(
        f,
        (a) =>
          Effect.gen(function* () {
            const { id, connecting, available } = a;
            if (connecting) {
              const b = available ? i(id) : null;
              if (b && !usageWindowHasReset(b)) g.set(id, b);
              return;
            }
            if (available) yield* k(id).pipe(h(id));
            yield* l(id).pipe(h(id));
          }),
        { concurrency: "unbounded", discard: true },
      );
      return { limits: structuredClone([...g.values()]) };
    }
    if (!accountUsageCoversModel(a.provider, a.model)) return { limits: [] };
    const d = this.#aA?.account(a.provider, a.accountId);
    if (d && this.#aA) return yield* this.#aA.usageFor(a.provider, d.id, a.model).pipe(toProviderOperationFailed);
    const e = this.#cI.get(a.provider);
    const f = e ? undefined : this.#aC(a.provider);
    const read = e
      ? this.#bM(e, a.model, false)
      : f
        ? this.#X(a.provider, a.model, this.#am(a.provider, f, a.model).pipe(c))
        : undefined;
    if (!read) return { limits: [] };
    return yield* this.#cx(a.provider).unlessWaiting({
      read,
      waiting: (): AccountUsage => ({ limits: [] }),
    });
  }).bind(this);
  #aC(a: n0.AgentProvider): n1.AgentCliInfo | undefined {
    const b = ProviderAccounts.support(a);
    return (
      br("releasedUsageCli", { instance: this.#cR,
        aO: a,
        u: agentProviderDescriptor(a).reportsUsage,
        q: Boolean(b),
        r: b ? n3.isKeyAccountSupport(b) : false,
        s: b && !n3.isKeyAccountSupport(b) ? b.usageLeavesSession === true : false,
        h: this.#cI.has(a),
      }) ?? undefined
    );
  }
  #bv(
    a: n0.AgentProvider,
    accountEnvironment?: Readonly<Record<string, string>>,
    b = defaultUsageModel(a),
  ): Effect.Effect<AccountUsage, ProviderOperationFailed> | undefined {
    const c = ProviderAccounts.support(a);
    const d = c && !n3.isKeyAccountSupport(c) && c.usageLeavesSession && c.readIdleUsage;
    const e = this.#cO(a);
    if (!d || !e) return undefined;
    const f = accountEnvironment ? { ...this.#bS, accountEnvironment } : this.#bS;
    return d(e, f, b ?? null).pipe(
      toProviderOperationFailed,
      Effect.map((a) => normalizeAccountUsage(a)),
    );
  }
  #X<E, R>(a: n0.AgentProvider, b: string, c: Effect.Effect<AccountUsage, E, R>): Effect.Effect<AccountUsage, E, R> {
    const d = a_(a, b);
    const e = this.#bt.get(d) ?? { gate: new UsageReadGate(), usage: { limits: [] } };
    this.#bt.set(d, e);
    return e.gate.run({
      read: c.pipe(
        Effect.tap((a) =>
          Effect.sync(() => {
            e.usage = a;
          }),
        ),
      ),
      kept: () => structuredClone(e.usage),
    });
  }
  readonly #am = Effect.fn("ProviderRuntime.readReleasedUsage")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: n1.AgentCliInfo,
    c: string | undefined,
  ) {
    return yield* Effect.acquireUseRelease(
      this.#V(a, b, { interruptibleStart: true }),
      ({ client, account }) =>
        this.#bM(client, c, false).pipe(Effect.tap(() => this.#aW(a, account, () => !this.#cI.has(a)))),
      ({ client }) =>
        client.stop().pipe(Effect.ignore, Effect.andThen(this.#cS.onClientStopped(client)), Effect.ignore),
    );
  });
  readonly accountUsage = Effect.fn("ProviderRuntime.accountUsage")(function* (this: ProviderRuntime) {
    const a = storeRules("accountUsageTargets", { providers: usageProviderRows(this.status()) });
    const b = yield* Effect.forEach(
      a,
      (a) =>
        this.#bz(a).pipe(
          this.#aV(a),
          Effect.map((a) => a ?? []),
        ),
      { concurrency: "unbounded" },
    );
    return { limits: b.flat() };
  }).bind(this);
  #bz(a: n0.AgentProvider) {
    if (!this.#aA || !ProviderAccounts.support(a) || !agentProviderDescriptor(a).reportsUsage)
      return Effect.succeed([]);
    return this.#aA.usage(a, defaultUsageModel(a)).pipe(
      Effect.timeoutOrElse({
        duration: w,
        orElse: () => Effect.fail(new ProviderOperationFailed({ cause: new Error("Usage read timed out.") })),
      }),
    );
  }
  readonly usageResets = Effect.fn("ProviderRuntime.usageResets")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
  ) {
    const a: ProviderUsageResets[] = [];
    if (
      !J.has(provider) ||
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return a;
    const b = this.#cI.get(provider);
    if (b)
      yield* this.#bM(b, defaultUsageModel(provider), false).pipe(
        Effect.timeoutOrElse({
          duration: w,
          orElse: () => Effect.fail(new ProviderOperationFailed({ cause: new Error("Usage read timed out.") })),
        }),
        this.#aV(provider),
      );
    const c = this.#co("ownResetCredits", provider);
    if (typeof c === "number") a.push({ provider, accountId: DEFAULT_PROVIDER_ACCOUNT_ID, available: c });
    if (this.#aA && ProviderAccounts.support(provider))
      a.push(...(yield* this.#aA.usageResets(provider, defaultUsageModel(provider))));
    return a;
  }).bind(this);
  readonly resetUsage = Effect.fn("ProviderRuntime.resetUsage")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string,
  ) {
    if (!J.has(a))
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.usageResetUnsupported", { provider: providerLabel(a) })),
      });
    yield* bC(() => this.requireProviderOn(a));
    if (b !== DEFAULT_PROVIDER_ACCOUNT_ID) {
      const c = yield* this.#aX(a);
      const { outcome, limit } = yield* c.resetUsage(a, b, defaultUsageModel(a)).pipe(toProviderOperationFailed);
      if (limit) this.#cU({ type: "usage-changed", usage: { limits: [structuredClone(limit)] } });
      return outcome;
    }
    if (!this.#cI.has(a)) yield* this.ensureProvider(a);
    const c = this.#cI.get(a);
    if (!c)
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.accountNeedsConnection", { provider: providerLabel(a) })),
      });
    const d: ProviderUsageResetOutcome = yield* this.#al(c);
    const e = yield* this.#bM(c, defaultUsageModel(a), false).pipe(this.#aV(a));
    const f = e ? e.limits[0] : undefined;
    if (f && (f.primary || f.secondary)) {
      const b = { ...f, id: a };
      this.#bH(a, b);
      this.#cU({ type: "usage-changed", usage: { limits: [structuredClone(b)] } });
    }
    return d;
  }).bind(this);
  #al(a: n0.AgentClient) {
    return a
      .request(
        "account/rateLimitResetCredit/consume",
        { idempotencyKey: randomUUID() },
        n2.decodeRateLimitResetCreditConsumeResult,
      )
      .pipe(toProviderOperationFailed);
  }
  readonly customAgentUsage = Effect.fn("ProviderRuntime.customAgentUsage")(function* (
    this: ProviderRuntime,
  ): Effect.fn.Return<CustomAgentUsage[]> {
    return yield* this.#B.withPermit(this.#E());
  }).bind(this);
  readonly #E = Effect.fn("ProviderRuntime.readCustomAgentUsage")(function* (
    this: ProviderRuntime,
  ): Effect.fn.Return<CustomAgentUsage[]> {
    const agents = n3
      .savedCustomAgents(this.#bS)
      .flatMap((a) => (a.usagePrompt === null ? [] : [{ id: a.id, prompt: a.usagePrompt }]));
    const a = br("customUsagePlan", { instance: this.#cR,
      agents,
      A: bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider: "acp",
      }),
      B: this.#cI.has("acp"),
      v: Date.now(),
    });
    if (!a.read) return a.kept;
    if (a.ensure) yield* this.ensureProvider("acp").pipe(this.#aV("acp"));
    const b = this.#cI.get("acp");
    const c = b?.readUsageText?.bind(b);
    if (!c) return a.kept;
    yield* Effect.forEach(
      agents,
      ({ id, prompt }) =>
        c(`${id}/${CUSTOM_AGENT_DEFAULT_MODEL}`, prompt).pipe(
          toProviderOperationFailed,
          Effect.timeoutOrElse({
            duration: w,
            orElse: () => Effect.fail(new ProviderOperationFailed({ cause: new Error("Usage read timed out.") })),
          }),
          Effect.map((a) => a?.slice(0, CUSTOM_AGENT_LIMITS.usageAnswer) ?? null),
          Effect.catch((a: ProviderOperationFailed) =>
            Effect.sync(() => {
              e.warn("Could not read custom agent usage.", {
                provider: "acp",
                message: a.cause instanceof Error ? this.#ct(a.cause.message) : "unknown",
              });
              const b = this.#bR(id);
              return b?.prompt === prompt ? b.text : null;
            }),
          ),
          Effect.tap((text) =>
            Effect.sync(() => {
              this.#bd(id, { prompt, text, readAt: Date.now() });
            }),
          ),
        ),
      { concurrency: "unbounded", discard: true },
    );
    return br("customUsageKept", { instance: this.#cR, agents });
  });
  #cy(a: n0.AgentProvider, usage: AccountUsage): void {
    br("usageKeep", { instance: this.#cR, aO: a, usage });
  }
  #D(a: n0.AgentProvider, b: { readonly cause: unknown }, forgets: number): void {
    br("usageNoteReadFailure", { instance: this.#cR,
      aO: a,
      forgets,
      x: bJ(b),
      y: this.#cx(a).readAt,
      v: Date.now(),
    });
  }
  #bW(a: n0.AgentProvider): void {
    this.#cx(a).reset();
    br("forgetUsageApply", { instance: this.#cR, aO: a });
    for (const b of [...this.#bt.keys()]) if (b.startsWith(a_(a, ""))) this.#bt.delete(b);
  }
  #cx(a: n0.AgentProvider): UsageReadGate {
    let b = this.#ci.get(a);
    if (!b) {
      b = new UsageReadGate();
      this.#ci.set(a, b);
    }
    return b;
  }
  #aV(provider: n0.AgentProvider) {
    return Effect.catch((a: ProviderOperationFailed | ProviderAccountFailed) =>
      Effect.sync(() => {
        e.warn("Could not read provider usage.", {
          provider,
          message: a.cause instanceof Error ? this.#ct(a.cause.message) : "unknown",
        });
      }),
    );
  }
  readonly start = Effect.fn("ProviderRuntime.start")(function* (this: ProviderRuntime) {
    if (this.#cT.state._tag === "Closed") this.#cT = Scope.makeUnsafe();
    this.#cu ??= setInterval(
      () =>
        Effect.runFork(
          Effect.exit(this.#C()).pipe(
            Effect.andThen(Effect.exit(this.#cS.afterIdleCheck?.() ?? Effect.void)),
            Effect.andThen(this.#bN()),
            Effect.forkIn(this.#cT),
          ),
        ),
      this.#bU?.checkMs ?? ab,
    );
    this.#cu.unref?.();
    this.#aD();
    const a = n3.BUILT_IN_PROVIDER_DRIVERS.map(({ id: provider, cliProvider }) => ({
      id: provider,
      cliProvider: cliProvider ?? null,
      starts:
        !bA<boolean>("providerRuntimeState.offHas", {
          instance: this.#cb,
          provider,
        }) && !this.#bO(provider),
    }));
    const { first: c, rest: e, othersFollow } = storeRules("startOrder", { drivers: a, preferred: this.#ak });
    this.#J = othersFollow;
    const f = Deferred.makeUnsafe<void, ProviderOperationFailed>();
    let g: n0.AgentProvider[] = [];
    let h = false;
    const i = Effect.gen({ self: this }, function* () {
      h = true;
      this.#J = false;
      yield* Deferred.succeed(f, undefined);
      for (const a of g) if (this.#bf.get(a) === f) this.#bf.delete(a);
    });
    const j = yield* Effect.exit(
      Effect.gen({ self: this }, function* () {
        if (c)
          yield* this.#cJ(
            "starting",
            [c],
            othersFollow ? { othersFollow, refreshRuntimeInBackground: true, skipReadyHook: true } : {},
          );
        g = e.filter((a) => !this.#cI.has(a) && !this.#bf.has(a));
        for (const a of g) this.#bf.set(a, f);
        yield* this.#cJ("starting", g, {
          concurrency: ae,
          afterStarts: i,
        });
        if (h || !othersFollow) return;
        this.#J = false;
        if (this.#cI.size > 0) yield* this.#cS.onProvidersReady().pipe(toProviderOperationFailed);
      }),
    );
    this.#J = false;
    yield* Deferred.done(f, j);
    for (const a of g) if (this.#bf.get(a) === f) this.#bf.delete(a);
    yield* j;
  }).bind(this);
  #aD(): void {
    for (const a of n3.BUILT_IN_PROVIDER_DRIVERS) {
      const paths = a.signInFiles?.() ?? [];
      if (paths.length > 0 && !this.#bo(a.id)) this.#bp(a.id, { paths, seen: a$(paths) });
    }
    if (this.#aN() === 0) return;
    this.#bT ??= setInterval(() => this.#aE(), af);
    this.#bT.unref?.();
  }
  #aE(): void {
    if (this.#bg) return;
    const a = this.#aj().filter(([a]) => this.#Y(a));
    if (a.length === 0) return;
    this.#bg = true;
    Effect.runFork(
      this.#n(a).pipe(
        Effect.ensuring(
          Effect.sync(() => {
            this.#bg = false;
          }),
        ),
        Effect.forkIn(this.#cT),
      ),
    );
  }
  readonly #n = Effect.fn("ProviderRuntime.checkSignInFiles")(function* (
    this: ProviderRuntime,
    a: readonly (readonly [n0.AgentProvider, { paths: readonly string[]; seen: string }])[],
  ) {
    for (const [b, c] of a) {
      const a = yield* be(c.paths);
      if (a === c.seen || !this.#Y(b)) continue;
      c.seen = a;
      yield* this.#bA(b, { preserveCheckErrors: true }).pipe(Effect.ignore, Effect.forkIn(this.#cT));
    }
  });
  #Y(a: n0.AgentProvider): boolean {
    if (this.#cP.phase === "starting" || this.#cP.phase === "restarting" || this.#aR) return false;
    const b = this.#cP.providers?.find((b) => b.id === a);
    if (b?.state !== "sign-in-required") return false;
    return !(this.#cE.has(a) || this.#f.has(a) || (a === "codex" && this.#cj.pending));
  }
  readonly setPreferredProvider = Effect.fn("ProviderRuntime.setPreferredProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: boolean,
    c: AgentModelId | null,
  ) {
    this.#ak = a;
    this.#bh = c;
    if (!b) return;
    yield* this.ensureProvider(a).pipe(Effect.ignore);
    const d = this.#ce(a);
    if (!this.#cI.has(a) || !d) return;
    this.#cw({
      cliVersion: this.#cO(a)?.version ?? null,
      auth: n3.requireProviderDriver(a).authState(d),
    });
  }).bind(this);
  readonly ensureProvider = Effect.fn("ProviderRuntime.ensureProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    if (a === "acp" && this.#v)
      return yield* new ProviderOperationFailed({ cause: new Error(sourceText("error.provider.registryRemoveBusy")) });
    yield* bC(() => this.requireProviderOn(a));
    this.#bE("lastUsed", a, Date.now());
    if (this.#cI.has(a)) return;
    const b = this.#cL("released", a);
    yield* this.#bA(
      a,
      b
        ? {
            notifyReady: false,
            startTimeoutMs: this.#aT(a),
            wake: true,
            refreshRuntimeInBackground: !isCustomProviderHarness(a),
          }
        : {},
    );
    if (this.#cI.has(a)) return;
    const c = this.#cP.providers?.find((b) => b.id === a);
    return yield* new ProviderOperationFailed({
      cause: new Error(c?.message ?? sourceText("error.provider.cliNotReady", { provider: providerLabel(a) })),
    });
  }).bind(this);
  readonly refreshProviders = Effect.fn("ProviderRuntime.refreshProviders")(function* (
    this: ProviderRuntime,
    a: { automatic: boolean },
  ) {
    if (!a.automatic) {
      this.#cB("startFailures");
      n1.forgetWindowsLookups();
    }
    if (a.automatic && (this.#cj.pending || this.#cE.size > 0 || this.#f.size > 0)) return this.status();
    if (this.#aR) return yield* Deferred.await(this.#aR);
    if (this.#cP.phase === "starting" || this.#cP.phase === "restarting") return this.status();
    const b = Deferred.makeUnsafe<AgentStatus, ProviderOperationFailed>();
    this.#aR = b;
    const c = yield* Effect.exit(this.#aF(a.automatic));
    yield* Deferred.done(b, c);
    if (this.#aR === b) this.#aR = null;
    return yield* c;
  }, Effect.uninterruptible).bind(this);
  readonly refreshProvider = Effect.fn("ProviderRuntime.refreshProvider")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
  ) {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      }) ||
      this.#cI.has(provider)
    )
      return this.status();
    this.#bw(provider);
    this.#cr("startFailures", provider);
    yield* this.#bA(provider, { preserveCheckErrors: true, refreshRuntimeInBackground: true });
    return this.status();
  }).bind(this);
  readonly #bA = Effect.fn("ProviderRuntime.startProvider")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: {
      notifyReady?: boolean;
      preserveCheckErrors?: boolean;
      refreshRuntimeInBackground?: boolean;
      startTimeoutMs?: number;
      wake?: boolean;
    },
    b: "starting" | "restarting" = "starting",
  ) {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      }) ||
      (provider === "acp" && this.#v)
    )
      return;
    const c = this.#bf.get(provider);
    if (c) return yield* Deferred.await(c);
    const d = Deferred.makeUnsafe<void, ProviderOperationFailed>();
    this.#bf.set(provider, d);
    recordRestartActivity();
    const e = yield* Effect.exit(this.#cJ(b, [provider], a));
    yield* Deferred.done(d, e);
    if (this.#bf.get(provider) === d) this.#bf.delete(provider);
    return yield* e;
  }, Effect.uninterruptible);
  readonly connectProvider = Effect.fn("ProviderRuntime.connectProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: (url: string) => Promise<void>,
    c: SignInRegion = "global",
  ) {
    return yield* this.#aY(a, b, false, c);
  }).bind(this);
  readonly #aY = Effect.fn("ProviderRuntime.connectProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: (url: string) => Promise<void>,
    c: boolean,
    d: SignInRegion = "global",
  ) {
    const e = () => this.#cP.providers?.find((b) => b.id === a)?.state;
    const f = e();
    this.#cr("startFailures", a);
    const g = this.#bf.get(a);
    if (g) yield* Deferred.await(g);
    if (g && this.#cI.has(a) && this.#cf(a)) return this.status();
    let h = false;
    while (this.#aR) {
      h = true;
      yield* Deferred.await(this.#aR).pipe(Effect.ignore);
    }
    if (h && f !== "available" && f !== "checking" && e() === "available") return this.status();
    if (!g && ["starting", "restarting"].includes(this.#cP.phase)) return this.status();
    const i = n3.requireProviderDriver(a).signIn;
    return yield* this.#d(a, () => this.#cQ(a, i, b, c, d));
  });
  readonly #cQ = Effect.fn("ProviderRuntime.signIn")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: ReturnType<typeof n3.requireProviderDriver>["signIn"],
    c: (url: string) => Promise<void>,
    d: boolean,
    e: SignInRegion,
  ) {
    switch (b.kind) {
      case "browser":
        yield* this.#cj.cancel(null);
        yield* this.#cj.startBrowser(c).pipe(toProviderOperationFailed);
        return this.status();
      case "cli-command":
        yield* this.#bj(a);
        yield* this.#cE
          .start(a, (a) =>
            Effect.gen(function* () {
              const f = signInPageByOpenBot(d, b.command) ? yield* captureBrowser(c) : {};
              return yield* bD(a, b.command, e, f);
            }),
          )
          .pipe(toProviderOperationFailed);
        return this.status();
      case "acp-authenticate": {
        const e =
          a === "antigravity" &&
          this.#cP.providers?.find((b) => b.id === a)?.state === "available" &&
          !this.#bS.apiKey("antigravity");
        if (e && this.#cS.isProviderBusy(a))
          return yield* new ProviderOperationFailed({
            cause: new Error(sourceText("error.provider.cliBusyReconnect", { provider: providerLabel(a) })),
          });
        yield* this.#bj(a);
        const f = this.#cv;
        const g = a === "antigravity" ? n3.antigravityTemp(this.#bS) : undefined;
        yield* this.#cE
          .start(a, (h) => {
            let i = false;
            return startAcpAuthentication({
              executable: h.executable,
              argv: b.argv,
              env: { ...b.env, ...this.#aU(a) },
              methodId: b.methodId,
              timeoutMs: b.timeoutMs,
              ...(e
                ? {
                    logout: true,
                    onLoggedOut: () => {
                      i = true;
                    },
                  }
                : {}),
              privateTemp: g && { ...g, provider: providerLabel(a) },
              launchProcess: this.#bS.launchProcess,
              ...(a === "antigravity" && googleSignInByOpenBot(d)
                ? { openSignInPage: { site: "google", open: c, localGoogleOnboarding: !d } }
                : {}),
              ...(a === "devin" && d && devinSignInPageRelayed() ? { openSignInPage: { site: "devin", open: c } } : {}),
            }).pipe(
              Effect.map((b) => ({
                ...b,
                done: b.done.pipe(Effect.onError(() => (i ? this.#Z(a, f) : Effect.void))),
              })),
            );
          })
          .pipe(toProviderOperationFailed);
        return this.status();
      }
      case "external":
        return yield* this.#aZ(a);
      case "terminal":
        yield* this.#bj(a);
        yield* this.#cE.start(a, (a) => startProviderTerminalLogin(a, b.timeoutMs)).pipe(toProviderOperationFailed);
        return this.status();
      case "muse-device": {
        const d = yield* this.#an(a, b, false);
        if (d.kind !== "code") return this.status();
        yield* Effect.tryPromise({
          try: () => c(d.verificationUrlComplete ?? d.verificationUrl),
          catch: (cause) => new ProviderOperationFailed({ cause }),
        }).pipe(Effect.tapError(() => this.#bj(a).pipe(Effect.ignore)));
        return this.status();
      }
    }
  });
  readonly connectProviderAccount = Effect.fn("ProviderRuntime.connectProviderAccount")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string | null,
    c: (url: string) => Promise<void>,
  ) {
    yield* bC(() => this.requireProviderOn(a));
    const d = yield* this.#aX(a);
    const e = yield* d.connect(a, b, c, false).pipe(toProviderOperationFailed);
    if (b === null)
      yield* e.ended.pipe(
        Effect.tap((b) =>
          Effect.sync(() => {
            if (b) this.#cs(`${a}_account_sign_in_failed`, b);
          }),
        ),
        Effect.forkIn(this.#cT),
      );
    return this.status();
  }).bind(this);
  readonly connectProviderAccountKey = Effect.fn("ProviderRuntime.connectProviderAccountKey")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string | null,
    c: string,
  ) {
    yield* bC(() => this.requireProviderOn(a));
    const d = yield* this.#aX(a);
    yield* d.connectKey(a, b, c).pipe(toProviderOperationFailed);
    return this.status();
  }).bind(this);
  readonly signInProviderAccountOnHost = Effect.fn("ProviderRuntime.signInProviderAccountOnHost")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string | null,
    c: (url: string) => Promise<void>,
    d = false,
  ) {
    yield* bC(() => this.requireProviderOn(a));
    const e = yield* this.#aX(a);
    const f = yield* Effect.acquireUseRelease(
      e.connect(a, b, c, bf(a, d)).pipe(toProviderOperationFailed),
      (a) => a.ended,
      (b, c) => (Exit.hasInterrupts(c) ? e.cancel(a, b.accountId, b.signIn) : Effect.void),
    );
    if (f) return yield* new ProviderOperationFailed({ cause: new Error(f) });
  }).bind(this);
  readonly startProviderAccountCodeLogin = Effect.fn("ProviderRuntime.startProviderAccountCodeLogin")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string | null,
  ) {
    yield* bC(() => this.requireProviderOn(a));
    const c = yield* this.#aX(a);
    return yield* c.connectWithCode(a, b).pipe(toProviderOperationFailed);
  }).bind(this);
  submitProviderAccountCodeLogin(a: n0.AgentProvider, b: string, c: string): void {
    const d = this.#aA;
    if (!d || a === "acp") throw new Error(sourceText("error.provider.codeLoginNotWaiting"));
    d.submitCode(a, b, c);
  }
  providerAccountCodeLoginStatus(a: n0.AgentProvider, b: string): ProviderAccountCodeLoginStatus {
    const c = this.#aA;
    if (c && a !== "acp") return c.codeSignInStatus(a, b);
    return {
      result: { error: sourceText("error.provider.accountsUnsupported", { provider: providerLabel(a) }) },
    };
  }
  readonly cancelProviderAccountSignIn = Effect.fn("ProviderRuntime.cancelProviderAccountSignIn")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string,
  ) {
    const c = yield* this.#aX(a);
    yield* c.cancel(a, b);
    return this.status();
  }).bind(this);
  readonly renameProviderAccount = Effect.fn("ProviderRuntime.renameProviderAccount")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string,
    c: string | null,
  ) {
    const d = yield* this.#aX(a);
    yield* d.rename(a, b, c).pipe(toProviderOperationFailed);
    return this.status();
  }).bind(this);
  readonly setProviderAccountPool = Effect.fn("ProviderRuntime.setProviderAccountPool")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: boolean,
    c: readonly string[],
    d?: ProviderAccountPoolStrategy,
  ) {
    const e = yield* this.#aX(a);
    yield* e.setPool(a, b, c, d).pipe(toProviderOperationFailed);
    if (!b) this.#cr("poolInUse", a);
    return this.status();
  }).bind(this);
  readonly setLiveVoiceAccount = Effect.fn("ProviderRuntime.setLiveVoiceAccount")(function* (
    this: ProviderRuntime,
    a: string | null,
  ) {
    const b = yield* this.#aX("codex");
    yield* b.setLiveVoiceAccount(a).pipe(toProviderOperationFailed);
    return this.status();
  }).bind(this);
  liveVoiceAccount(): string | null {
    return this.#aA?.liveVoiceAccount() ?? null;
  }
  accountModelsRevision(): number {
    return this.#aA?.modelsRevision() ?? 0;
  }
  codexPlanAccountInPlaceOfKey(): string | undefined {
    if (this.#ce("codex")?.type !== "apiKey") return undefined;
    return this.#aA?.planAccounts("codex")[0];
  }
  otherCodexAccounts(a: string): boolean {
    const b =
      this.status().providers?.find((a) => a.id === "codex")?.state === "available" && !this.ownSignInUsesKey("codex");
    const c = [...(b ? [DEFAULT_PROVIDER_ACCOUNT_ID] : []), ...(this.#aA?.planAccounts("codex") ?? [])];
    return c.some((b) => b !== a);
  }
  accountPool(a: n0.AgentProvider): ProviderAccountPool | null {
    const b = this.#aA?.pool(a);
    if (!b) return null;
    return {
      leftOut: [...b.leftOut],
      inUse: this.#cH("poolInUse", a) ?? null,
      ...(b.strategy ? { strategy: b.strategy } : {}),
      accountModels: true,
    };
  }
  poolStrategy(a: n0.AgentProvider): ProviderAccountPoolStrategy {
    return this.#aA?.pool(a)?.strategy ?? "fillFirst";
  }
  poolMembers(a: n0.AgentProvider, model: string): PoolCandidate[] {
    const b = this.#aA?.pool(a);
    if (b && this.#aA) {
      const c =
        this.#cI.has(a) || this.#cL("released", a)
          ? this.status().providers?.find((b) => b.id === a)?.state === "available" && !this.ownSignInUsesKey(a)
          : false;
      const members = [
        ...(c
          ? [
              {
                accountId: DEFAULT_PROVIDER_ACCOUNT_ID,
                limit: this.#cL("usageUnreported", a) ? null : (this.#bG(a) ?? null),
              },
            ]
          : []),
        ...this.#aA.planAccounts(a).map((accountId) => ({ accountId, limit: this.#aA?.keptUsage(accountId) ?? null })),
      ].map((b) => ({
        ...b,
        removing: this.#aA?.removing(a, b.accountId) ?? false,
      }));
      return JSON.parse(JSON.stringify(operations.poolMembersPlanNative({ model, members, leftOut: b.leftOut })));
    }
    throw new Error("Native operation is unavailable.");
  }
  setPoolInUse(a: n0.AgentProvider, b: string | null): void {
    if ((this.#cH("poolInUse", a) ?? null) === b) return;
    this.#cc("poolInUse", a, b);
    this.#cw({});
  }
  accountRemoving(a: n0.AgentProvider, b: string): boolean {
    return this.#aA?.removing(a, b) ?? false;
  }
  setAccountRemoving(a: n0.AgentProvider, b: string, c: boolean): void {
    this.#aA?.setRemoving(a, b, c);
  }
  readPoolUsage(a: n0.AgentProvider): Effect.Effect<void> {
    return this.usage(undefined, a).pipe(Effect.ignore);
  }
  readonly removeProviderAccount = Effect.fn("ProviderRuntime.removeProviderAccount")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: string,
  ) {
    const c = yield* this.#aX(a);
    yield* c.remove(a, b).pipe(toProviderOperationFailed);
    return this.status();
  }, Effect.uninterruptible).bind(this);
  readonly signOutProvider = Effect.fn("ProviderRuntime.signOutProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    const b = this.#aA;
    if (!b || !ProviderAccounts.signOutCommand(a))
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.signOutUnsupported", { provider: providerLabel(a) })),
      });
    const c = n3.requireProviderDriver(a).signIn.kind === "browser";
    return yield* this.#d(a, () =>
      Effect.gen({ self: this }, function* () {
        if (this.#cS.isProviderBusy(a))
          return yield* new ProviderOperationFailed({
            cause: new Error(sourceText("error.provider.cliBusySignOut", { provider: providerLabel(a) })),
          });
        yield* c ? this.#cj.cancel(null) : this.#bj(a);
        const d = this.#cv;
        yield* b.signOutDefault(a).pipe(toProviderOperationFailed);
        this.#cM("firstSignInFailureRechecked", a);
        this.#bW(a);
        yield* this.#Z(a, d);
        return this.status();
      }),
    );
  }, Effect.uninterruptible).bind(this);
  hasProviderKey(a: n0.AgentProvider): boolean {
    return this.#bS.apiKey(a) !== null;
  }
  ownSignInUsesKey(a: n0.AgentProvider): boolean {
    return this.#ce(a)?.type === n2.CLAUDE_API_KEY_ACCOUNT_TYPE;
  }
  providerKeyChanged(a: n0.AgentProvider): Effect.Effect<AgentStatus> {
    return (this.#aA?.keyChanged(a) ?? Effect.void).pipe(Effect.map(() => this.status()));
  }
  #bV(a: n0.AgentProvider, b: ProviderAccountStatus): ProviderAccountStatus {
    if (!b.models) return b;
    const models = b.models.filter((b) => !this.#bK.lists(a, b.id));
    return { ...b, models };
  }
  accountModels(provider: n0.AgentProvider, a: string | undefined): AgentModelOption[] {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return [];
    return this.#aA?.models(provider, a) ?? [];
  }
  listedAccountModels(provider: n0.AgentProvider, a: string | undefined): AgentModelOption[] | null {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return [];
    return this.#aA?.listedModels(provider, a) ?? [];
  }
  accountReady(provider: n0.AgentProvider, a: string): boolean {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return false;
    const b = this.#cP.providers?.find((a) => a.id === provider);
    if (b?.state !== "available") return false;
    if (provider === "muse" && this.#ce(provider)?.type === "muse-unverified") return false;
    const c = provider === "acp" ? undefined : this.#aA?.connected(provider, a);
    return c ?? a === DEFAULT_PROVIDER_ACCOUNT_ID;
  }
  hasProviderAccount(a: n0.AgentProvider, b: string): boolean {
    return this.#aA?.account(a, b) != null;
  }
  #aX(a: n0.AgentProvider): Effect.Effect<ProviderAccounts, ProviderOperationFailed> {
    const b = this.#aA;
    if (b && a !== "acp" && ProviderAccounts.support(a)) return Effect.succeed(b);
    return Effect.fail(
      new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.accountsUnsupported", { provider: providerLabel(a) })),
      }),
    );
  }
  readonly signInProviderOnHost = Effect.fn("ProviderRuntime.signInProviderOnHost")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: (url: string) => Promise<void>,
    c = false,
  ) {
    yield* this.#aY(a, b, bf(a, c));
    const d = n3.requireProviderDriver(a).signIn.kind === "browser" ? this.#cj.settled() : this.#cE.settled(a);
    const e = (yield* d) ?? (this.#cI.has(a) && this.#cf(a));
    if (e) return;
    const f = this.#cP.providers?.find((b) => b.id === a)?.message;
    return yield* new ProviderOperationFailed({
      cause: new Error(f ?? sourceText("error.provider.hostSignInEnded", { provider: providerLabel(a) })),
    });
  }).bind(this);
  readonly cancelProviderSignIn = Effect.fn("ProviderRuntime.cancelProviderSignIn")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    const b = n3.requireProviderDriver(a).signIn.kind === "browser";
    return yield* this.#d(a, () => (b ? this.#cj.cancel(null) : this.#bj(a)).pipe(Effect.map(() => this.status())));
  }).bind(this);
  readonly startProviderCodeLogin = Effect.fn("ProviderRuntime.startProviderCodeLogin")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b = false,
  ) {
    const c = n3.requireProviderDriver(a).codeSignIn;
    if (!c) throw new Error(sourceText("error.provider.noCodeSignIn", { provider: providerLabel(a) }));
    const d = this.#bf.get(a);
    if (d) yield* Deferred.await(d);
    return yield* this.#d(a, () => this.#an(a, c, b));
  }).bind(this);
  readonly saveCodexApiKey = Effect.fn("ProviderRuntime.saveCodexApiKey")(function* (this: ProviderRuntime, a: string) {
    yield* this.#cj.cancel(null);
    yield* this.#cj.saveApiKey(a).pipe(toProviderOperationFailed);
  }).bind(this);
  readonly #an = Effect.fn("ProviderRuntime.startCodeLogin")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: NonNullable<ReturnType<typeof n3.requireProviderDriver>["codeSignIn"]>,
    c: boolean,
  ): Effect.fn.Return<ProviderCodeLoginStart, ProviderOperationFailed> {
    if (b.kind === "codex-device") {
      yield* this.#cj.cancel(null);
      return yield* this.#cj.startDevice().pipe(toProviderOperationFailed);
    }
    yield* this.#bj(a);
    if (b.kind === "muse-device")
      return yield* this.#cE
        .startCode(a, (cli) => startMuseDeviceLogin({ cli, timeoutMs: b.timeoutMs }), b.timeoutMs)
        .pipe(toProviderOperationFailed);
    if (b.kind === "acp-delegated") {
      const c = Deferred.makeUnsafe<string>();
      return yield* this.#cE
        .startCode(
          a,
          (a) =>
            startAcpAuthentication({
              executable: a.executable,
              argv: b.argv,
              env: { ...b.env },
              methodId: b.methodId,
              timeoutMs: b.timeoutMs,
              launchProcess: this.#bS.launchProcess,
              onSignInUrl: (a) => Deferred.doneUnsafe(c, Effect.succeed(a)),
            }).pipe(Effect.map(({ child, done }) => bG(c, child, done))),
          b.timeoutMs,
        )
        .pipe(toProviderOperationFailed);
    }
    const d = n3.requireProviderDriver(a).signIn;
    if (c && d.kind === "cli-command" && bE(a))
      return yield* this.#cE.startCode(a, (a) => bF(a, d.command), d.command.timeoutMs).pipe(toProviderOperationFailed);
    const { command, flow } = b;
    const e = this.#aU(a);
    return yield* this.#cE
      .startCode(
        a,
        (a) =>
          Effect.gen(function* () {
            const argv = typeof command.argv === "function" ? yield* command.argv(a, "global") : command.argv;
            const env = { ...n1.cliPathEnvironment(a), ...command.env(a, "global"), ...e };
            return yield* startCliCodeLogin({
              flow,
              executable: a.executable,
              argv,
              env,
              timeoutMs: command.timeoutMs,
              ...(command.closeInput ? { closeInput: true } : {}),
              ...(command.pipedInput ? { pipedInput: true } : {}),
              ...(command.savedSignIn ? { savedSignIn: command.savedSignIn(a, { ...process.env, ...env }) } : {}),
            });
          }),
        command.timeoutMs,
      )
      .pipe(toProviderOperationFailed);
  }, Effect.uninterruptible);
  submitProviderCodeLogin(a: n0.AgentProvider, b: string): AgentStatus {
    this.#cE.submit(a, b);
    return this.status();
  }
  readonly cancelProviderCodeLogin = Effect.fn("ProviderRuntime.cancelCodeLogin")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    const b = n3.requireProviderDriver(a).codeSignIn;
    if (!b) return this.status();
    return yield* this.#d(a, () =>
      Effect.gen({ self: this }, function* () {
        if (b.kind === "codex-device") yield* this.#cj.cancel(null);
        else yield* this.#bj(a);
        return this.status();
      }),
    );
  }).bind(this);
  #e(a: n0.AgentProvider): string | null {
    const b = a === "opencode" ? customProvidersOn(this.#bS.customProviders, "opencode")().length : 0;
    return b > 0 ? openCodeSignInMessage(b) : null;
  }
  readonly reloadCustomProviderConfig = Effect.fn("ProviderRuntime.reloadCustomProviderConfig")(function* (
    this: ProviderRuntime,
    harness: CustomProviderHarness,
  ): Effect.fn.Return<CustomProviderRestart> {
    const a = br("reloadConfigStartApply", { instance: this.#cR,
      harness,
      h: this.#cI.has(harness),
      E: this.#aG(harness),
    });
    if (a === "ensure") {
      yield* this.ensureProvider(harness).pipe(Effect.ignore, Effect.forkIn(this.#cT));
      return "not-running";
    }
    if (a === "start") {
      yield* this.#bA(harness, { preserveCheckErrors: true }).pipe(Effect.ignore, Effect.forkIn(this.#cT));
      return "restarted";
    }
    if (a === "none") return "not-running";
    if (this.#cS.isProviderBusy(harness)) {
      br("reloadConfigFailureApply", { instance: this.#cR, harness, F: true, h: true });
      return "skipped-busy";
    }
    const b = yield* Effect.result(this.#d(harness, () => this.#o(harness)));
    if (Result.isFailure(b)) {
      const a = br("reloadConfigFailureApply", { instance: this.#cR,
        harness,
        F: this.#cS.isProviderBusy(harness),
        h: this.#cI.has(harness),
      });
      if (a.status === "skipped-busy") return "skipped-busy";
      if (a.wake) yield* this.#F(harness);
    }
    return "restarted";
  }, Effect.uninterruptible).bind(this);
  readonly #o = Effect.fn("ProviderRuntime.reprobeWithNewEndpoints")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    this.#ba(a);
    return yield* this.#aZ(a, { releaseOldClientOnFailure: true });
  });
  readonly #F = Effect.fn("ProviderRuntime.wakeReleasedProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    if (this.#cI.has(a) || !this.#cL("released", a)) return;
    yield* this.ensureProvider(a).pipe(Effect.ignore, Effect.forkIn(this.#cT));
  });
  #aG(a: CustomProviderHarness): boolean {
    return (
      !bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider: a,
      }) &&
      this.signInRequired(a) &&
      !this.#cE.has(a) &&
      !this.#f.has(a) &&
      customProvidersOn(this.#bS.customProviders, a)().length > 0
    );
  }
  readonly reloadAgentEnvironment = Effect.fn("ProviderRuntime.reloadAgentEnvironment")(function* (
    this: ProviderRuntime,
  ) {
    yield* Effect.forEach(bt, (a) => this.#q(a), {
      concurrency: "unbounded",
      discard: true,
    });
  }).bind(this);
  readonly #q = Effect.fn("ProviderRuntime.reloadEnvironmentForProvider")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
  ) {
    if (
      bA<boolean>("providerRuntimeState.offHas", {
        instance: this.#cb,
        provider,
      })
    )
      return;
    const a = this.#co("environmentReloadWaitsSince", provider) ?? Date.now();
    const b = br("reloadEnvBeginApply", { instance: this.#cR,
      aO: provider,
      v: a,
      h: this.#cI.has(provider),
      F: this.#cS.isProviderBusy(provider),
      G: this.#N(provider, a),
    });
    if (!b) return;
    const c = isCustomProviderHarness(provider);
    const d = yield* Effect.result(this.#d(provider, () => (c ? this.#o(provider) : this.#aZ(provider))));
    if (Result.isFailure(d)) {
      const a = br("reloadEnvFailureApply", { instance: this.#cR,
        aO: provider,
        F: this.#cS.isProviderBusy(provider),
        E: c,
        h: this.#cI.has(provider),
      });
      if (a.wake) yield* this.#F(provider);
    }
  }, Effect.uninterruptible);
  readonly reloadCustomAgents = Effect.fn("ProviderRuntime.reloadCustomAgents")(function* (this: ProviderRuntime) {
    this.#h = false;
    const a = yield* this.#aa();
    if (a === "skipped-busy") this.#h = true;
    return a;
  }, Effect.uninterruptible).bind(this);
  readonly #aa = Effect.fn("ProviderRuntime.reloadCustomAgentProcess")(function* (
    this: ProviderRuntime,
  ): Effect.fn.Return<CustomProviderRestart, ProviderOperationFailed> {
    if (!this.#cI.has("acp")) {
      if (n3.savedCustomAgents(this.#bS).length === 0) return "not-running";
      if (this.#cL("released", "acp")) {
        yield* this.ensureProvider("acp").pipe(Effect.ignore, Effect.forkIn(this.#cT));
        return "not-running";
      }
      yield* this.refreshProvider("acp").pipe(toProviderOperationFailed);
      return this.#cI.has("acp") ? "restarted" : "not-running";
    }
    if (this.#cS.isProviderBusy("acp")) return "skipped-busy";
    const a = yield* Effect.result(this.#d("acp", () => this.#aZ("acp")));
    if (Result.isFailure(a)) {
      if (this.#cS.isProviderBusy("acp")) return "skipped-busy";
      if (n3.savedCustomAgents(this.#bS).length === 0) yield* this.#W("acp");
    }
    return "restarted";
  }, Effect.uninterruptible);
  withCustomAgentRuntimeRemoval<T>(
    a: () => Effect.Effect<T, ProviderOperationFailed>,
  ): Effect.Effect<T, ProviderOperationFailed> {
    return this.#d(
      "acp",
      () =>
        Effect.gen({ self: this }, function* () {
          this.#v = true;
          this.#cM("replacingCli", "acp");
          this.#cS.onProviderHeld?.("acp");
          recordRestartActivity();
          return yield* Effect.gen({ self: this }, function* () {
            const b = this.#bf.get("acp");
            if (b) yield* Deferred.await(b).pipe(Effect.ignore);
            for (const a of this.#be.values()) yield* Deferred.await(a).pipe(Effect.ignore);
            if (this.#cS.isProviderBusy("acp"))
              return yield* new ProviderOperationFailed({
                cause: new Error(sourceText("error.provider.registryRemoveBusy")),
              });
            yield* this.#W("acp");
            return yield* a();
          }).pipe(
            Effect.ensuring(
              Effect.sync(() => {
                this.#v = false;
                this.#cn("replacingCli", "acp");
                this.#cS.onProviderResumed("acp");
              }),
            ),
          );
        }),
      false,
    );
  }
  readonly #W = Effect.fn("ProviderRuntime.stopProviderClient")(function* (this: ProviderRuntime, a: n0.AgentProvider) {
    const b = this.#cI.get(a);
    if (b) {
      yield* bC(() => {
        this.#cI.delete(a);
        this.#cq(a);
        this.#br(a);
        this.#bI.unloadClientThreads(b);
      });
      yield* b.stop().pipe(Effect.catch(() => Effect.void));
      yield* this.#cS.onClientStopped(b);
    }
    yield* Effect.forEach(
      [...this.#cC].filter(([, b]) => b.client.provider === a),
      ([a, b]) => this.#bL(a, b),
      { concurrency: "unbounded", discard: true },
    );
  }, Effect.uninterruptible);
  changeProviderCredential(
    a: n0.AgentProvider,
    b: () => Effect.Effect<void, ProviderOperationFailed>,
  ): Effect.Effect<AgentStatus, ProviderOperationFailed> {
    return this.#d(a, () => this.#aH(a, b));
  }
  readonly #aH = Effect.fn("ProviderRuntime.changeCredential")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: () => Effect.Effect<void, ProviderOperationFailed>,
  ) {
    const c = this.#bf.get(a);
    if (c) yield* Deferred.await(c);
    if (this.#cS.isProviderBusy(a))
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.cliBusyRetry", { provider: providerLabel(a) })),
      });
    this.#cM("replacingCli", a);
    this.#cS.onProviderHeld?.(a);
    recordRestartActivity();
    yield* b().pipe(
      Effect.tapError(() =>
        Effect.sync(() => {
          this.#cn("replacingCli", a);
          this.#cS.onProviderResumed(a);
        }),
      ),
    );
    this.#ba(a);
    this.#bW(a);
    return yield* this.#aZ(a, { releaseOldClientOnFailure: true });
  }, Effect.uninterruptible);
  readonly #a = Effect.fn("ProviderRuntime.releaseClientWithOldCredential")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
  ) {
    const a = this.#cI.get(provider);
    if (!a || this.#cS.isProviderBusy(provider)) return;
    e.info("Stopped a provider CLI that still uses the previous credential.", { provider });
    yield* this.#by(provider, a);
  });
  updateProviderCli(
    a: n0.AgentProvider,
    b: () => Effect.Effect<string, ProviderOperationFailed>,
    c: AbortSignal,
    d: () => void,
  ): Effect.Effect<AgentStatus, ProviderOperationFailed> {
    return this.#i(a, b, c, d).pipe(Effect.ensuring(Effect.sync(() => this.#ao(a))));
  }
  readonly #i = Effect.fn("ProviderRuntime.updateCliWhenIdle")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: () => Effect.Effect<string, ProviderOperationFailed>,
    c: AbortSignal,
    d: () => void,
  ) {
    const e = Date.now();
    while (true) {
      yield* this.#ab(a, c, d, e);
      const f = yield* this.#d(a, () => this.#ap(a, b));
      if (f) return f;
    }
  });
  readonly #ab = Effect.fn("ProviderRuntime.awaitIdleForUpdate")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: AbortSignal,
    c: () => void,
    d: number,
  ) {
    let e = false;
    while (true) {
      if (b.aborted) return yield* new ProviderOperationFailed({ cause: b.reason });
      if (this.#cS.isStopping())
        return yield* new ProviderOperationFailed({ cause: new Error(sourceText("error.provider.closing")) });
      const f = this.#cS.isProviderBusy(a);
      if (!f && !this.#N(a, d)) return;
      if (!e && !this.#cL("updatesWhenIdle", a)) c();
      e = true;
      if (f) {
        if (!this.#cL("updatesWhenIdle", a)) {
          this.#cM("updatesWhenIdle", a);
          recordRestartActivity();
        }
      } else if (this.#cn("updatesWhenIdle", a)) this.#cS.onProviderResumed(a);
      yield* Effect.sleep(bn);
    }
  });
  #ao(a: n0.AgentProvider): void {
    if (!this.#cn("updatesWhenIdle", a)) return;
    if (this.#ax.get(a) && this.#cS.isProviderBusy(a)) {
      this.cancelProviderRestart(a);
      this.#cM("environmentReloadPending", a);
    }
    this.#cS.onProviderResumed(a);
  }
  readonly #ap = Effect.fn("ProviderRuntime.updateCli")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: () => Effect.Effect<string, ProviderOperationFailed>,
  ) {
    const c = this.#bf.get(provider);
    if (c) yield* Deferred.await(c);
    const d = sourceText("error.provider.realtimeLimitZero");
    const f = this.#cP.providers?.find((a) => a.id === provider);
    if (f?.message === d && (yield* bC(hasZeroRealtimeLimit)))
      return yield* new ProviderOperationFailed({ cause: new Error(d) });
    const g = this.#cO(provider)?.version ?? null;
    const h = this.#S[provider];
    const i = yield* bC(() => !h || !statSync(h, { throwIfNoEntry: false }));
    const j = f?.state === "available";
    let k = false;
    const l = yield* Effect.acquireUseRelease(
      bC(() => {
        if ((provider === "codex" && this.#cj.pending) || this.#cE.has(provider))
          throw new Error(sourceText("error.provider.cliSigningIn", { provider: providerLabel(provider) }));
        if (this.#cS.isProviderBusy(provider)) return false;
        br("cliUpdateAcquireApply", { instance: this.#cR, aO: provider });
        this.#g(provider, "connecting", false);
        this.#cS.onProviderHeld?.(provider);
        recordRestartActivity();
        return true;
      }),
      (b) =>
        Effect.gen({ self: this }, function* () {
          if (!b) return false;
          const c = yield* a();
          k = true;
          n1.forgetWindowsLookups();
          this.#S[provider] = c;
          const d = yield* this.#U(provider, { preferInstalled: false });
          if (d.source !== "managed" || d.executable !== c)
            return yield* new ProviderOperationFailed({
              cause: new Error(sourceText("error.provider.cliSelectFailed")),
            });
          yield* this.#aq(provider, d, i);
          this.cancelProviderRestart(provider);
          br("cliUpdateCleanupApply", { instance: this.#cR, aO: provider });
          bA<boolean>("providerRuntimeState.installedFallbackDelete", {
            instance: this.#cb,
            provider,
          });
          if (
            bA<boolean>("providerRuntimeState.installedChosenDelete", {
              instance: this.#cb,
              provider,
            })
          )
            yield* this.#L(provider, false).pipe(
              Effect.catch(() => Effect.sync(() => e.warn("The provider CLI choice did not save.", { provider }))),
            );
          return true;
        }).pipe(
          Effect.mapError((a) => {
            const b = k && i;
            if (!b)
              if (h === undefined) delete this.#S[provider];
              else this.#S[provider] = h;
            const cause = a.cause;
            const c = new Error(
              sourceText("error.provider.cliUpdateFailed", {
                provider: providerLabel(provider),
                reason:
                  cause instanceof Error && matchingSourceKeys(cause.message).length > 0
                    ? redactText(cause.message)
                    : sourceText("error.provider.tryAgain"),
              }),
              { cause },
            );
            this.#c(provider, c, g, k, !k && j);
            return new ProviderOperationFailed({ cause: c });
          }),
        ),
      (a) =>
        Effect.sync(() => {
          if (!a) return;
          this.#cn("replacingCli", provider);
          this.#cS.onProviderResumed(provider);
        }),
    );
    if (!l) return null;
    const m = br("cliUpdateTargetsApply", { instance: this.#cR,
      aO: provider,
      C: n3.BUILT_IN_PROVIDER_DRIVERS.map((a) => ({ id: a.id, cliProvider: a.cliProvider ?? "" })),
      b: bA<n0.AgentProvider[]>("providerRuntimeState.offList", {
        instance: this.#cb,
      }),
    });
    for (const a of m) yield* (this.#cI.has(a) ? this.#bb(a, false) : this.#aZ(a)).pipe(Effect.ignore);
    return this.status();
  }, Effect.uninterruptible);
  clientForAgent(a: AgentSummary): n0.AgentClient | null {
    const b = this.#cC.get(a.id);
    if (b) {
      b.lastUsed = Date.now();
      return b.client;
    }
    return this.#bB(a) ? null : this.clientFor(providerForAgent(a));
  }
  lastCompactionMode(a: AgentSummary): n0.AgentClient["contextCompaction"] | undefined {
    return this.#ah(providerForAgent(a));
  }
  historyClientForAgent(a: AgentSummary): n0.AgentClient | null {
    const b = providerForAgent(a);
    const c = this.#aA?.account(b, a.providerAccountId);
    if (!c) return this.clientFor(b);
    const d = this.#cC.get(a.id);
    return d?.accountId === c.id ? d.client : null;
  }
  runsOnOwnProcess(a: string): boolean {
    return this.#cC.has(a) || this.#be.has(a);
  }
  readonly stopAgentProcess = Effect.fn("ProviderRuntime.stopAgentProcess")(function* (
    this: ProviderRuntime,
    a: string,
  ) {
    yield* this.#ac(a);
    const b = this.#cC.get(a);
    if (b) yield* this.#bL(a, b);
  }, Effect.uninterruptible).bind(this);
  readonly #ac = Effect.fn("ProviderRuntime.awaitConfinedStart")(function* (this: ProviderRuntime, a: string) {
    for (let b = this.#be.get(a); b; b = this.#be.get(a)) {
      const a = b;
      yield* Deferred.await(a).pipe(Effect.ignore);
    }
  });
  requireReadyClientForAgent(a: AgentSummary): n0.AgentClient {
    const b = providerForAgent(a);
    if (b === "acp" && this.#v) throw new Error(sourceText("error.provider.registryRemoveBusy"));
    if (!this.#cC.has(a.id) && !this.#bB(a)) return this.requireReadyClient(b);
    const c = this.clientForAgent(a);
    if (!c) throw new Error(sourceText("error.provider.noAgentProcess", { provider: providerLabel(b) }));
    return c;
  }
  agentClientCurrent(a: AgentSummary): boolean {
    const b = this.#cC.get(a.id);
    if (!b) return true;
    const c = this.#bB(a);
    return c !== null && b.key === this.#bY(providerForAgent(a), c);
  }
  agentClientRunning(a: AgentSummary): boolean {
    const b = providerForAgent(a);
    if (!this.#cI.has(b)) return false;
    const c = this.#bB(a);
    return c === null || this.#cC.get(a.id)?.key === this.#bY(b, c);
  }
  runningAgentClient(a: AgentSummary): n0.AgentClient | null {
    if (!this.agentClientRunning(a)) return null;
    const b = providerForAgent(a);
    return this.#bB(a) ? (this.#cC.get(a.id)?.client ?? null) : (this.#cI.get(b) ?? null);
  }
  reloadPending(a: n0.AgentProvider): boolean {
    return this.#cL("environmentReloadPending", a);
  }
  readonly ensureAgentClient = Effect.fn("ProviderRuntime.ensureAgentClient")(function* (
    this: ProviderRuntime,
    a: AgentSummary,
  ) {
    const provider = providerForAgent(a);
    const b = this.#cI.get(provider);
    if (
      b &&
      !this.#bx(provider, a.id) &&
      (yield* this.#bZ(b)) &&
      this.#cI.get(provider) === b &&
      !this.#bx(provider, a.id)
    ) {
      e.info("Replaced a provider CLI that still runs a stopped turn.", { provider });
      yield* this.#by(provider, b);
    }
    yield* this.ensureProvider(provider);
    for (;;) {
      yield* this.#ac(a.id);
      if (provider === "acp" && this.#v)
        return yield* new ProviderOperationFailed({
          cause: new Error(sourceText("error.provider.registryRemoveBusy")),
        });
      yield* checkAgentFolders(a);
      const b = this.#bB(a);
      const c = this.#cC.get(a.id);
      const d = b ? this.#bY(provider, b) : null;
      if (c && c.key === d && !(yield* this.#bZ(c.client))) {
        c.lastUsed = Date.now();
        return c.client;
      }
      if (c) {
        yield* this.#bL(a.id, c);
        continue;
      }
      if (!b || !d) return yield* bC(() => this.requireReadyClient(provider));
      if (this.#be.has(a.id)) continue;
      const e = Deferred.makeUnsafe<n0.AgentClient, ProviderOperationFailed>();
      this.#be.set(a.id, e);
      const f = yield* Effect.exit(this.#bC(a.id, provider, b, d));
      yield* Deferred.done(e, f);
      if (this.#be.get(a.id) === e) this.#be.delete(a.id);
      return yield* f;
    }
  }, Effect.uninterruptible).bind(this);
  #bZ(a: n0.AgentClient): Effect.Effect<boolean> {
    return a.replaceForNextTurn?.(this.#bI.clientThreads(a)) ?? Effect.succeed(false);
  }
  #ba(a: n0.AgentProvider): void {
    this.#bE("activations", a, (this.#co("activations", a) ?? 0) + 1);
  }
  #bB(a: AgentSummary): OwnProcess | null {
    const b = providerForAgent(a);
    const c = workspaceAccessEnforced(a) && agentProviderDescriptor(b).workspaceEnforcement === "confined-process";
    const account = this.#aA?.account(b, a.providerAccountId) ?? null;
    const d = operations.ownProcessDecisionNative.from(c, account !== null);
    if (d.code === "none") return null;
    return {
      ...(c
        ? {
            confinement: {
              writableRoots: workspaceWritableRoots(a, this.#cS.sharedRoot()),
              excludedFolders: workspaceExcludedFolders(a),
            },
          }
        : {}),
      ...(account ? { account } : {}),
    };
  }
  #bY(a: n0.AgentProvider, b: OwnProcess): string {
    const c = this.#cO(a);
    return JSON.stringify([
      c?.executable ?? null,
      c?.version ?? null,
      this.#co("activations", a) ?? 0,
      b.confinement?.writableRoots ?? null,
      b.confinement?.excludedFolders ?? null,
      b.account?.id ?? null,
    ]);
  }
  readonly #bC = Effect.fn("ProviderRuntime.startConfined")(function* (
    this: ProviderRuntime,
    agentId: string,
    provider: n0.AgentProvider,
    a: OwnProcess,
    key: string,
  ) {
    const b = this.#cO(provider);
    if (!b)
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.cliNotReady", { provider: providerLabel(provider) })),
      });
    if (a.account && !this.#aA?.supported(provider))
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.accountsUnsupported", { provider: providerLabel(provider) })),
      });
    const c = this.#cv;
    const accountEnvironment = a.account ? this.#aA?.environment(a.account) : undefined;
    const { client } = yield* this.#V(provider, b, {
      startTimeoutMs: this.#aT(provider),
      ...(a.confinement ? { confinement: a.confinement } : {}),
      ...(accountEnvironment ? { accountEnvironment } : {}),
    }).pipe(
      Effect.mapError((b) => {
        const c = b.cause;
        if (!a.account || !(c instanceof ProviderSignInError) || c.message !== this.#aI(provider)) return b;
        const message = this.#aA?.foundSignedOut(a.account);
        return message ? new ProviderOperationFailed({ cause: new ProviderSignInError({ message }) }) : b;
      }),
    );
    if (c !== this.#cv || this.#cS.isStopping()) {
      yield* client.stop().pipe(Effect.catch(() => Effect.void));
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.stoppedBeforeAgentProcess", { provider: providerLabel(provider) })),
      });
    }
    this.#cC.set(agentId, { client, key, accountId: a.account?.id ?? null, lastUsed: Date.now() });
    this.#ai(provider, client.contextCompaction ?? "unsupported");
    e.info("Started an agent's own provider process.", {
      provider,
      agentId,
      confined: a.confinement !== undefined,
      account: a.account !== undefined,
    });
    return client;
  }, Effect.uninterruptible);
  readonly #bL = Effect.fn("ProviderRuntime.stopConfined")(function* (
    this: ProviderRuntime,
    a: string,
    b: ConfinedClient,
  ) {
    yield* bC(() => {
      if (this.#cC.get(a) === b) this.#cC.delete(a);
      this.#bI.unloadClientThreads(b.client);
    });
    yield* b.client.stop().pipe(Effect.catch(() => Effect.void));
    yield* this.#cS.onClientStopped(b.client);
  }, Effect.uninterruptible);
  #ad(a: n0.AgentClient, b: Error): boolean {
    const c = [...this.#cC].find(([, b]) => b.client === a);
    if (!c) return false;
    const [d] = c;
    this.#cC.delete(d);
    if (this.#cS.isStopping()) return true;
    Effect.runFork(a.stop().pipe(Effect.ignore, Effect.forkIn(this.#cT)));
    this.#bI.unloadClientThreads(a);
    Effect.runFork(this.#cS.onAgentClientLost(d, a).pipe(Effect.forkIn(this.#cT)));
    this.#ar(a.provider, "exited", new Error(this.#ct(b.message)), d);
    return true;
  }
  isReplacingCli(a: n0.AgentProvider): boolean {
    return this.#cL("replacingCli", a) || (this.#ax.has(a) && !this.#cL("restartsKeepingTurns", a));
  }
  readonly restartProviderWhenIdle = Effect.fn("ProviderRuntime.restartProviderWhenIdle")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    return yield* this.#bb(a, true);
  }).bind(this);
  readonly #bb = Effect.fn("ProviderRuntime.restartWhenIdle")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: boolean,
  ) {
    if (this.#ax.has(a)) {
      if (b && this.#cn("restartsKeepingTurns", a)) {
        this.#cS.onProviderHeld?.(a);
        this.#cw({});
      }
      return this.status();
    }
    this.#cr("startFailures", a);
    if (!this.#cI.has(a)) {
      if (this.#cL("released", a)) {
        yield* this.ensureProvider(a).pipe(toProviderOperationFailed).pipe(Effect.ignore);
        return this.status();
      }
      return yield* this.refreshProvider(a).pipe(toProviderOperationFailed);
    }
    yield* bC(() => {
      this.#ax.set(a, null);
      this.#bE("restartWaitsSince", a, Date.now());
      if (b) this.#cS.onProviderHeld?.(a);
      else this.#cM("restartsKeepingTurns", a);
      recordRestartActivity();
      this.#cw({});
    });
    yield* this.#G(a);
    return this.status();
  }).bind(this);
  readonly spawnSettingsChanged = Effect.fn("ProviderRuntime.spawnSettingsChanged")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    yield* bC(() => this.#ba(a));
    return yield* this.restartProviderWhenIdle(a);
  }).bind(this);
  readonly startSettingsChanged = Effect.fn("ProviderRuntime.startSettingsChanged")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ) {
    yield* bC(() => this.#ba(a));
    return yield* this.#bb(a, false);
  }).bind(this);
  readonly chooseInstalledCli = Effect.fn("ProviderRuntime.chooseInstalledCli")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: boolean,
  ) {
    yield* bC(() => this.requireProviderOn(provider));
    bA<boolean>("providerRuntimeState.installedFallbackDelete", {
      instance: this.#cb,
      provider,
    });
    if (
      a !==
      bA<boolean>("providerRuntimeState.installedChosenHas", {
        instance: this.#cb,
        provider,
      })
    ) {
      yield* this.#L(provider, a);
      if (a)
        bA<boolean>("providerRuntimeState.installedChosenAdd", {
          instance: this.#cb,
          provider,
        });
      else
        bA<boolean>("providerRuntimeState.installedChosenDelete", {
          instance: this.#cb,
          provider,
        });
    }
    return yield* this.restartProviderWhenIdle(provider);
  }).bind(this);
  cancelProviderRestart(a: n0.AgentProvider): AgentStatus {
    const b = this.#ax.get(a);
    if (!b) return this.status();
    clearTimeout(b);
    this.#ae(a);
    return this.status();
  }
  readonly #G = Effect.fn("ProviderRuntime.checkRestartWhenIdle")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
  ): Effect.fn.Return<void> {
    if (!this.#ax.has(a)) return;
    const b =
      this.#cP.phase !== "ready" ||
      this.#cS.isProviderBusy(a) ||
      (this.#cL("restartsKeepingTurns", a) && this.#N(a, this.#co("restartWaitsSince", a) ?? 0)) ||
      this.#bf.has(a) ||
      this.#f.has(a) ||
      this.#cL("replacingCli", a) ||
      this.#cE.has(a) ||
      (a === "codex" && this.#cj.pending);
    if (b) {
      if (this.#cS.isProviderBusy(a) && !this.#cL("restartsKeepingTurns", a)) {
        this.#cS.releasePersonWaits?.(a);
        yield* this.#cS.endDroppedTurns?.(a) ?? Effect.void;
        if (!this.#ax.has(a)) return;
      }
      const b = setTimeout(() => Effect.runFork(this.#G(a).pipe(Effect.forkIn(this.#cT))), bn);
      b.unref?.();
      this.#ax.set(a, b);
      return;
    }
    this.#ax.set(a, null);
    const c = this.#cn("restartsKeepingTurns", a);
    if (c) this.#cS.onProviderHeld?.(a);
    const d = this.#cv;
    yield* this.#d(a, () => (this.#cI.has(a) ? this.#aZ(a).pipe(Effect.asVoid) : Effect.void)).pipe(
      Effect.match({ onSuccess: () => true, onFailure: () => !this.#cS.isProviderBusy(a) }),
      Effect.flatMap((b) => {
        if (d !== this.#cv || !this.#ax.has(a)) return Effect.void;
        if (b) return Effect.sync(() => this.#ae(a));
        if (c) {
          this.#cM("restartsKeepingTurns", a);
          this.#cS.onProviderResumed(a);
        }
        return this.#G(a);
      }),
      Effect.forkIn(this.#cT),
    );
  });
  #ae(a: n0.AgentProvider): void {
    this.#ax.delete(a);
    this.#cr("restartWaitsSince", a);
    this.#cn("restartsKeepingTurns", a);
    this.#cw({});
    this.#cS.onProviderResumed(a);
  }
  requireReadyClient(a: n0.AgentProvider): n0.AgentClient {
    if (a === "acp" && this.#v) throw new Error(sourceText("error.provider.registryRemoveBusy"));
    const b = this.clientFor(a);
    if (!b || this.#cP.phase !== "ready")
      throw new Error(this.#cP.message ?? sourceText("error.provider.cliNotReady", { provider: providerLabel(a) }));
    return b;
  }
  readonly completeCodexLogin = Effect.fn("ProviderRuntime.completeCodexLogin")(function* (
    this: ProviderRuntime,
    a: unknown,
    b: n0.AgentClient,
    c: (params: unknown) => n2.AccountLoginCompletedResult,
  ) {
    const d = yield* Effect.result(bC(() => c(a)));
    if (Result.isFailure(d)) return yield* this.#cj.failUnverified();
    yield* this.#d("codex", () => this.#cj.complete(d.success, b));
  }).bind(this);
  setComputerUseCapability(computerUse: CapabilityState): void {
    this.#cw({ capabilities: { ...this.#cP.capabilities, computerUse } });
  }
  applyPushedUsage(a: n0.AgentClient, b: unknown): void {
    const c = a.provider;
    let rateLimits: unknown = null;
    try {
      rateLimits = n2.decodeAccountRateLimitsUpdated(b);
    } catch {}
    const d = br("applyPushedUsage", { instance: this.#cR,
      aO: c,
      K: this.#cI.get(c) === a,
      L: this.#K.get(a) === false,
      rateLimits,
    });
    if (!d.proceed) return;
    this.#ca(a, d.limit);
    this.#cU({ type: "usage-changed", usage: { limits: d.limits } });
  }
  #ca(a: n0.AgentClient, b: AccountUsage["limits"][number] | undefined): void {
    const c = b?.creditsAvailable;
    if (c === undefined || this.#az.get(a) === c) return;
    this.#az.set(a, c);
    this.#cU({ type: "usage-credits-changed" });
  }
  readonly refreshUsageAfterLimit = Effect.fn("ProviderRuntime.refreshUsageAfterLimit")(function* (
    this: ProviderRuntime,
    a: n0.AgentClient,
  ) {
    if (!agentProviderDescriptor(a.provider).reportsUsage) return;
    const b = this.#cI.get(a.provider);
    if (!b || this.#I.has(b)) return;
    this.#I.add(b);
    yield* this.#bM(b, undefined, false).pipe(
      Effect.tap((usage) =>
        Effect.sync(() => {
          if (usage.limits.length === 0) return;
          if (defaultUsageModel(a.provider) !== undefined) this.#cx(a.provider).reset();
          this.#cU({ type: "usage-changed", usage });
        }),
      ),
      Effect.ignore,
      Effect.ensuring(Effect.sync(() => this.#I.delete(b))),
      Effect.forkIn(this.#cT),
    );
  }).bind(this);
  readonly dispose = Effect.fn("ProviderRuntime.dispose")(function* (this: ProviderRuntime) {
    this.#cv += 1;
    for (const a of this.#bu.values()) clearTimeout(a);
    this.#bu.clear();
    for (const a of [...this.#bi.keys()]) this.#aJ(a);
    for (const a of this.#ax.values()) if (a) clearTimeout(a);
    this.#ax.clear();
    this.#cz("restartsKeepingTurns");
    if (this.#cu) clearInterval(this.#cu);
    this.#cu = null;
    if (this.#bT) clearInterval(this.#bT);
    this.#bT = null;
    this.#au();
    this.#cz("released");
    const a = this.#cj.dispose();
    const b = this.#cE.dispose();
    this.#f.clear();
    yield* b;
    const c = [...this.#cI.values(), ...[...this.#cC.values()].map((a) => a.client), ...(a ? [a] : [])];
    this.#cI.clear();
    this.#cC.clear();
    yield* Scope.close(this.#cT, Exit.void);
    return c;
  }, Effect.uninterruptible).bind(this);
  markStopped(): void {
    this.#cw({ phase: "stopped", message: null });
  }
  readonly #d = Effect.fn("ProviderRuntime.connectionCommand")(function* <T>(
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: () => Effect.Effect<T, ProviderOperationFailed>,
    c = true,
  ) {
    if (c) yield* bC(() => this.requireProviderOn(a));
    const d = this.#f.get(a);
    const e = Deferred.makeUnsafe<void, ProviderOperationFailed>();
    this.#f.set(a, e);
    recordRestartActivity();
    if (d) yield* Deferred.await(d).pipe(Effect.ignore);
    const f = yield* Effect.exit(
      Effect.gen({ self: this }, function* () {
        if (c) yield* bC(() => this.requireProviderOn(a));
        return yield* Effect.suspend(b);
      }),
    );
    yield* Deferred.done(e, Exit.asVoid(f));
    if (this.#f.get(a) === e) this.#f.delete(a);
    return yield* f;
  }, Effect.uninterruptible);
  readonly #aF = Effect.fn("ProviderRuntime.refreshProviders")(function* (this: ProviderRuntime, automatic: boolean) {
    yield* Effect.forEach(
      n3.BUILT_IN_PROVIDER_DRIVERS.filter(
        (a) =>
          !bA<boolean>("providerRuntimeState.offHas", {
            instance: this.#cb,
            provider: a.id,
          }),
      ),
      (a) =>
        this.#d(a.id, () => (a.signIn.kind === "browser" ? this.#cj.settleForRefresh() : this.#bj(a.id))).pipe(
          toProviderOperationFailed,
        ),
      { concurrency: "unbounded", discard: true },
    );
    const c = [...this.#cI];
    if (c.length > 0) {
      const { providers } = br("refreshCheckingApply", { instance: this.#cR,
        N: c.map(([a]) => a),
        a: this.#cP.providers ?? [],
      });
      this.#cw({ providers });
    }
    yield* Effect.forEach(c, ([a, b]) => this.#bk(a, b), {
      concurrency: "unbounded",
      discard: true,
    });
    const d: n0.AgentProvider[] = br("refreshProvidersSelect", { instance: this.#cR,
      N: n3.BUILT_IN_PROVIDER_DRIVERS.map((a) => a.id),
      b: bA<n0.AgentProvider[]>("providerRuntimeState.offList", {
        instance: this.#cb,
      }),
      M: [...this.#cI.keys()],
      automatic,
    });
    const e = () => d.flatMap((a) => this.#bf.get(a) ?? []);
    for (let a = e(); a.length > 0; a = e())
      yield* Effect.forEach(a, (a) => Deferred.await(a).pipe(Effect.ignore), {
        concurrency: "unbounded",
        discard: true,
      });
    const f = d.filter((a) => !this.#cI.has(a));
    for (const a of f) this.#bw(a);
    const g = Deferred.makeUnsafe<void, ProviderOperationFailed>();
    for (const a of f) this.#bf.set(a, g);
    const h = yield* Effect.exit(
      this.#cJ("starting", d, { preserveCheckErrors: true, refreshRuntimeInBackground: true }),
    );
    yield* Deferred.done(g, h);
    for (const a of f) if (this.#bf.get(a) === g) this.#bf.delete(a);
    yield* h;
    return this.status();
  }, Effect.uninterruptible);
  readonly #bk = Effect.fn("ProviderRuntime.refreshAccount")(function* (
    this: ProviderRuntime,
    b: n0.AgentProvider,
    c: n0.AgentClient,
  ) {
    const d = yield* Effect.result(
      Effect.gen({ self: this }, function* () {
        const d = yield* c
          .request("account/read", { refreshToken: false }, Q(b), 5_000)
          .pipe(toProviderOperationFailed);
        if (this.#cI.get(b) !== c) return;
        if (d.account) {
          const c = d.account;
          yield* bC(() => n3.requireProviderDriver(b).validateAccount(c));
          const { providers } = br("refreshAccountReadyApply", { instance: this.#cR,
            aO: b,
            O: c,
            a: this.#cP.providers ?? [],
          });
          this.#cw({ providers });
          return;
        }
        const e = this.#cO(b)?.version ?? null;
        this.#cI.delete(b);
        this.#cq(b);
        this.#br(b);
        this.#bW(b);
        const { providers } = br("refreshAccountSignedOutStatusApply", { instance: this.#cR,
          aO: b,
          a: this.#cP.providers ?? [],
          ao: e,
          P: this.#x(b),
        });
        this.#cw({ providers });
        yield* c.stop().pipe(toProviderOperationFailed).pipe(Effect.ignore);
        yield* this.#cS.onClientStopped(c);
        yield* Effect.forEach(
          [...this.#cC].filter(([, a]) => a.client.provider === b),
          ([a, b]) => this.#bL(a, b),
          { concurrency: "unbounded", discard: true },
        );
      }),
    );
    if (Result.isFailure(d) && this.#cI.get(b) === c) {
      const { providers } = br("refreshAccountFailureApply", { instance: this.#cR,
        aO: b,
        a: this.#cP.providers ?? [],
      });
      this.#cw({ providers });
    }
  });
  #bl<E>(a: E): E | n0.AgentProcessExitError {
    if (!(a instanceof n0.AgentProcessExitError)) return a;
    const b = a.withDetail(this.#ct);
    const c = bw("exitDetail", { d: b.message, o: a.message, z: hasZeroRealtimeLimit() });
    return c === null ? b : new n0.AgentProcessExitError(sourceText(c), null, { cause: b });
  }
  readonly #k = Effect.fn("ProviderRuntime.initializeProviderClient")(function* (a: n0.AgentClient, b?: number) {
    yield* a
      .request(
        "initialize",
        {
          clientInfo: { name: "openbot", title: "OpenBot", version: "0.1.0" },
          capabilities: { experimentalApi: true, mcpServerOpenaiFormElicitation: true },
        },
        n2.decodeRecordResponse,
        b,
      )
      .pipe(toProviderOperationFailed);
    yield* bC(() => a.notify("initialized"));
  });
  readonly #V = Effect.fn("ProviderRuntime.authenticateClient")(
    function* (
      this: ProviderRuntime,
      provider: n0.AgentProvider,
      a: n1.AgentCliInfo,
      {
        confinement,
        startTimeoutMs,
        accountEnvironment,
        interruptibleStart,
      }: {
        confinement?: ProcessConfinement;
        startTimeoutMs?: number;
        accountEnvironment?: Readonly<Record<string, string>>;
        interruptibleStart?: boolean;
      } = {},
    ) {
      const b = n3.requireProviderDriver(provider);
      let c = false;
      return yield* Effect.acquireUseRelease(
        bC(() =>
          this.#bs
            ? this.#bs(provider, a, confinement, accountEnvironment)
            : b.createClient(
                a,
                this.#aw,
                accountEnvironment ? { ...this.#bS, accountEnvironment } : this.#bS,
                confinement,
              ),
        ),
        (client) =>
          Effect.gen({ self: this }, function* () {
            yield* bC(() => {
              this.#ck(client);
              client.start();
            });
            const a = performance.now();
            const d = () => Math.round(performance.now() - a);
            const f = this.#k(client, startTimeoutMs);
            const g = interruptibleStart
              ? Effect.forkIn(Effect.exit(f), this.#cT).pipe(
                  Effect.flatMap((a) => Effect.interruptible(Fiber.join(a))),
                  Effect.flatten,
                )
              : f;
            yield* g.pipe(
              Effect.tapError((a) =>
                Effect.sync(() => {
                  const b = this.#bl(a.cause);
                  if (n5.isProviderTimeout(b)) this.#bm(provider, startTimeoutMs);
                  e.warn("A provider did not start.", {
                    provider,
                    stage: "initialize",
                    durationMs: d(),
                    timeout: n5.isProviderTimeout(b),
                    message: shortenDiagnostic(this.#ct(b instanceof Error ? b.message : String(b))),
                  });
                }),
              ),
            );
            e.info("A provider answered initialize.", { provider, durationMs: d() });
            const h = yield* client.request("account/read", { refreshToken: false }, Q(provider)).pipe(
              Effect.retry({
                times: 1,
                while: (a) => provider === "codex" && bk(a.cause),
              }),
              toProviderOperationFailed,
              Effect.mapError((a) => (provider === "codex" && bk(a.cause) ? bl(a) : bm(a))),
            );
            const account = h.account;
            if (!account)
              return yield* new ProviderOperationFailed({
                cause: new ProviderSignInError({ message: this.#aI(provider) }),
              });
            yield* bC(() => b.validateAccount(account));
            c = true;
            return { client, account };
          }),
        (a) => (c ? Effect.void : a.stop().pipe(Effect.catch(() => Effect.void))),
      );
    },
    Effect.mapError((a) => new ProviderOperationFailed({ cause: this.#bl(a.cause) })),
  );
  readonly #p = Effect.fn("ProviderRuntime.activateClient")(function* (
    this: ProviderRuntime,
    b: n0.AgentProvider,
    c: n0.AgentClient,
    d: n1.AgentCliInfo,
    e: NonNullable<n2.AccountReadResult["account"]>,
    f: { isCurrent?: () => boolean; notifyReady?: boolean; disposals?: number } = {},
  ) {
    const g = f.disposals ?? this.#cv;
    const h = () => this.#cS.isStopping() || g !== this.#cv;
    return yield* this.#T.withPermit(
      Effect.gen({ self: this }, function* () {
        const { isCurrent, notifyReady = true } = f;
        const g = c.stop().pipe(Effect.catch(() => Effect.void));
        if ((isCurrent && !isCurrent()) || h()) {
          yield* g;
          return;
        }
        const i = this.#cI.get(b);
        this.#cI.set(b, c);
        const j = br("activationApply", { instance: this.#cR,
          aO: b,
          T: i !== c,
          U: c.contextCompaction ?? "unsupported",
          aD: d,
          O: e,
          v: Date.now(),
        });
        if (j.forgetUsage) this.#bW(b);
        const k = Effect.gen({ self: this }, function* () {
          if (i) this.#cI.set(b, i);
          else this.#cI.delete(b);
          br("activationRestoreApply", { instance: this.#cR,
            aO: b,
            V: j.previousCli,
            W: j.previousAccount,
            X: j.previousActivatedAt,
          });
          if (c !== i) yield* g;
        });
        const l = yield* Effect.result(
          Effect.gen({ self: this }, function* () {
            const f = yield* this.#O();
            if (h()) return null;
            if (isCurrent && !isCurrent()) return false;
            yield* bC(() => {
              const c = br("activationReadyApply", { instance: this.#cR,
                aO: b,
                aD: d,
                O: e,
                a: this.#cP.providers ?? [],
                Y: [...this.#cI.keys()],
                D: this.#ak,
              });
              if (i) this.#bI.unloadClientThreads(i);
              this.#cw({
                phase: "ready",
                cliVersion: c.cliVersion,
                auth: n3.requireProviderDriver(c.primaryProvider).authState(c.primaryAccount ?? null),
                providers: c.providers,
                capabilities: { ...this.#cP.capabilities, chat: "ready", browser: "ready" },
                message: null,
              });
            });
            if (f.has(b))
              yield* this.#cS
                .onProviderActivated(b, this.#aQ.get(c) ?? 0)
                .pipe(Effect.forkIn(this.#cT, { startImmediately: true }));
            return true;
          }),
        );
        if (h()) {
          if (this.#cI.get(b) === c) this.#cI.delete(b);
          yield* g;
          if (i && i !== c) yield* i.stop().pipe(Effect.catch(() => Effect.void));
          return;
        }
        if (Result.isFailure(l)) {
          yield* k;
          return yield* l.failure;
        }
        if (!l.success) {
          yield* k;
          return;
        }
        if (i && i !== c) yield* this.#af(b, i);
        if (h()) return;
        if (b === "codex") yield* this.#bM(c).pipe(Effect.ignore, Effect.forkIn(this.#cT));
        if (this.#aA && b !== "acp") yield* this.#aA.checkAll(b);
        if (notifyReady && !h()) yield* this.#cS.onProvidersReady().pipe(toProviderOperationFailed);
      }),
    );
  }, Effect.uninterruptible);
  #g(b: n0.AgentProvider, connectionState: "connecting", signInPending: boolean): void {
    const { providers } = br("setConnectionStateApply", { instance: this.#cR,
      aO: b,
      a: this.#cP.providers ?? [],
      h: this.#cI.has(b),
      connectionState,
      signInPending,
    });
    this.#cw({ providers });
  }
  #aI(a: n0.AgentProvider): string {
    return this.#e(a) ?? sourceText("error.provider.noAuthenticatedAccount", { provider: providerLabel(a) });
  }
  #x(provider: n0.AgentProvider): string {
    const a = operations.signInMessageNative({
        provider,
        customText: this.#e(provider) ?? null,
        piText: sourceText("error.provider.piSignIn"),
        museText: sourceText("error.provider.museSignIn"),
        inceptionText: sourceText("error.provider.inceptionSignIn"),
        deepseekText: sourceText("error.provider.deepseekSignIn"),
        openrouterText: sourceText("error.provider.openrouterSignIn"),
        hermesText: sourceText("error.provider.hermesSignIn"),
        descriptorText: agentProviderDescriptor(provider).signInMessage,
      });
    const b = a.message;
    if (typeof b !== "string") throw new Error("Native operation is unavailable.");
    return b;
  }
  #b(b: n0.AgentProvider): void {
    const c = br("clearConnectionStateApply", { instance: this.#cR,
      aO: b,
      a: this.#cP.providers ?? [],
      h: this.#cI.has(b),
      ah: this.#x(b),
    });
    if (c) this.#cw({ providers: c.providers });
  }
  #c(
    a: n0.AgentProvider,
    b: unknown,
    c?: string | null,
    cliFailed = b instanceof n0.AgentProcessExitError,
    keepsReleased = false,
  ): void {
    const rawMessage = b instanceof Error ? b.message : String(b);
    const d = br("connectionFailureApply", { instance: this.#cR,
      aO: a,
      rawMessage,
      ai: redactText(rawMessage),
      aj: n5.isProviderTimeout(b),
      ak: matchingSourceKeys(rawMessage).length > 0,
      al: b instanceof ProviderSignInError,
      am: b instanceof n1.CodexCliError,
      an: b instanceof n1.CodexCliError ? b.code : null,
      cliFailed,
      ao: c ?? null,
      keepsReleased,
      ap: this.#cI.has(a),
      aq: this.#cI.size > 0 || this.#cF("released") > 0,
    });
    if (d.recordError) this.#M(a, b);
    this.#cw({
      phase: d.phase,
      providers: d.providers,
      capabilities: { ...this.#cP.capabilities, chat: d.chat },
      message: d.statusMessage,
    });
  }
  readonly #aq = Effect.fn("ProviderRuntime.reloadProviderCli")(function* (
    this: ProviderRuntime,
    b: n0.AgentProvider,
    c: n1.AgentCliInfo,
    firstInstall: boolean,
  ) {
    if (!this.#cI.has(b)) {
      const d = this.#co("slowStarts", b);
      yield* bC(() => {
        this.#b(b);
        br("reloadCliReset", { instance: this.#cR, aO: b });
        this.#bw(b);
      });
      yield* this.#cJ("starting", [b], {
        preserveCheckErrors: true,
        notifyReady: false,
        startTimeoutMs: d ?? this.#R,
        preferInstalled: false,
      });
      const e = br("reloadCliPostStartApply", { instance: this.#cR,
        aO: b,
        firstInstall,
        a: this.status().providers ?? [],
        at: c.version,
        ar: d ?? null,
        au: sourceText("error.provider.codexStateBusy"),
        av: sourceText("error.provider.realtimeLimitZero"),
        aw: OPENCODE_INTERNAL_FAILURE,
        ax: sourceText("error.provider.opencodeStillStarting"),
        ay: this.#bu.has(b),
      });
      if (e.action === "fail") {
        const a = e.message ?? undefined;
        return yield* new ProviderOperationFailed({
          cause:
            a && matchingSourceKeys(a).length > 0
              ? new Error(a)
              : new Error(sourceText("error.provider.cliNewVersionNotStarted"), { cause: a }),
        });
      }
      return;
    }
    const disposals = this.#cv;
    const d = yield* this.#V(b, c, {
      startTimeoutMs: this.#aT(b),
    }).pipe(
      Effect.catchIf(
        (a) => a.cause instanceof ProviderSignInError && a.cause.message === this.#aI(b),
        () => Effect.succeed(null),
      ),
    );
    if (!d) {
      yield* this.#Z(b, disposals, c.version);
      return;
    }
    yield* this.#p(b, d.client, c, d.account, {
      notifyReady: false,
      disposals,
    }).pipe(toProviderOperationFailed);
  }, Effect.uninterruptible);
  readonly #af = Effect.fn("ProviderRuntime.stopReplacedClient")(function* (
    this: ProviderRuntime,
    provider: n0.AgentProvider,
    a: n0.AgentClient,
  ) {
    let b = false;
    const c = Effect.suspend(() => {
      if (b) return Effect.void;
      b = true;
      return this.#cS.onClientStopped(a);
    });
    const d = yield* Effect.forkDetach(a.stop().pipe(Effect.ignore, Effect.andThen(c)), {
      startImmediately: true,
    });
    yield* Effect.interruptible(
      Fiber.join(d).pipe(
        Effect.timeoutOrElse({
          duration: bo,
          orElse: () =>
            Effect.sync(() => e.warn("A replaced provider process did not stop.", { provider })).pipe(
              Effect.andThen(c),
            ),
        }),
      ),
    ).pipe(Effect.forkIn(this.#cT));
  });
  readonly #aZ = Effect.fn("ProviderRuntime.reprobeProvider")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: { releaseOldClientOnFailure?: boolean } = {},
  ) {
    if (this.#cS.isProviderBusy(a))
      return yield* new ProviderOperationFailed({
        cause: new Error(sourceText("error.provider.cliBusyReconnect", { provider: providerLabel(a) })),
      });
    let c: n1.AgentCliInfo | null = null;
    return yield* Effect.acquireUseRelease(
      bC(() => {
        this.#g(a, "connecting", false);
        this.#cM("replacingCli", a);
        this.#cS.onProviderHeld?.(a);
        recordRestartActivity();
      }),
      () =>
        Effect.gen({ self: this }, function* () {
          const disposals = this.#cv;
          const b = yield* this.#U(a);
          c = b;
          const d = yield* this.#V(a, b, {
            startTimeoutMs: this.#aT(a),
          });
          yield* this.#p(a, d.client, b, d.account, {
            notifyReady: false,
            disposals,
          }).pipe(toProviderOperationFailed);
          yield* bC(() => this.#b(a));
          return this.status();
        }).pipe(
          Effect.catch((b) => {
            const d = b.cause;
            if (!(d instanceof ProviderSignInError)) return Effect.fail(b);
            return Effect.gen({ self: this }, function* () {
              yield* this.#W(a);
              this.#c(a, d.message === this.#aI(a) ? new ProviderSignInError({ message: this.#x(a) }) : d, c?.version);
              return this.status();
            });
          }),
          Effect.tapError(() => (b.releaseOldClientOnFailure ? this.#a(a) : Effect.void)),
          Effect.tapError((d) =>
            Effect.sync(() => this.#c(a, d.cause, c?.version, undefined, b.releaseOldClientOnFailure)),
          ),
        ),
      () =>
        Effect.sync(() => {
          this.#cn("replacingCli", a);
          this.#cS.onProviderResumed(a);
        }),
    );
  }, Effect.uninterruptible);
  readonly #Z = Effect.fn("ProviderRuntime.endSignedOutClient")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: number,
    c = this.#cO(a)?.version,
  ) {
    if (b !== this.#cv || this.#cS.isStopping()) return;
    yield* this.#W(a).pipe(Effect.ignore);
    this.#c(a, new ProviderSignInError({ message: this.#x(a) }), c);
  });
  #bj(a: n0.AgentProvider): Effect.Effect<void, ProviderOperationFailed> {
    return this.#cE.cancel(a, null).pipe(toProviderOperationFailed);
  }
  readonly #cJ = Effect.fn("ProviderRuntime.connect")(function* (
    this: ProviderRuntime,
    phase: "starting" | "restarting",
    d: readonly n0.AgentProvider[],
    o: {
      preserveCheckErrors?: boolean;
      refreshRuntimeInBackground?: boolean;
      notifyReady?: boolean;
      startTimeoutMs?: number;
      preferInstalled?: boolean;
      concurrency?: number;
      othersFollow?: boolean;
      afterStarts?: Effect.Effect<void>;
      skipReadyHook?: boolean;
      wake?: boolean;
    } = {},
  ) {
    const f = br("connectFilterApply", { instance: this.#cR,
      az: [...d],
      b: bA<n0.AgentProvider[]>("providerRuntimeState.offList", {
        instance: this.#cb,
      }),
      M: [...this.#cI.keys()],
    });
    for (const p of f.stopped) this.#aK(p);
    d = f.requested;
    if (d.length === 0) return;
    const g = this.#cv;
    const h = () => this.#cS.isStopping() || g !== this.#cv;
    const i = br("connectPrepareApply", { instance: this.#cR,
      az: [...d],
      aA: o.preserveCheckErrors === true,
      a: this.#cP.providers ?? bu.providers ?? [],
      M: [...this.#cI.keys()],
      phase,
      aB: this.#cP.capabilities,
    });
    const j = i.previousVersions;
    this.#cw(i.status);
    const activated: n0.AgentProvider[] = [];
    const k = yield* Effect.forEach(
      d,
      (p) => {
        let b: n0.AgentClient | null = null;
        let c: n1.AgentCliInfo | null = null;
        let stage = "cli";
        let f = performance.now();
        let g: number | undefined;
        const i = () => Math.round(performance.now() - f);
        return Effect.gen({ self: this }, function* () {
          if (this.#cI.has(p)) return null;
          const j = n3.requireProviderDriver(p);
          const k = yield* this.#U(p, {
            preferInstalled: o.preferInstalled ?? true,
            wake: o.wake === true && this.#cL("released", p),
          });
          c = k;
          e.info("Resolved a provider CLI.", {
            provider: p,
            command: basename(k.executable),
            version: k.version,
            source: k.source ?? null,
            durationMs: i(),
          });
          stage = "initialize";
          f = performance.now();
          const l = yield* bC(() => (this.#bs ? this.#bs(p, k) : j.createClient(k, this.#aw, this.#bS)));
          b = l;
          yield* bC(() => {
            this.#ck(l);
            l.start();
          });
          g = o.startTimeoutMs ?? (d.length === 1 ? this.#co("slowStarts", p) : undefined);
          yield* this.#k(l, g ?? this.#y(p));
          e.info("A provider answered initialize.", { provider: p, durationMs: i() });
          stage = "account";
          f = performance.now();
          const n = yield* l
            .request("account/read", { refreshToken: false }, Q(p), providerCheckTimeoutMs(p === "codex" ? I : H))
            .pipe(toProviderOperationFailed, Effect.mapError(bm));
          if (!n.account) {
            const m = this.#x(p);
            yield* l.stop().pipe(Effect.catch(() => Effect.void));
            const { providers } = br("connectNoAccountApply", { instance: this.#cR,
              aO: p,
              a: this.#cP.providers ?? [],
              ao: k.version,
              P: m,
            });
            this.#cw({ providers });
            if (!h())
              this.#bD(
                p,
                br("signInRecheckWoke", { instance: this.#cR, aO: p, aC: n3.requireProviderDriver(p).rechecksFirstSignInFailure }),
              );
            return m;
          }
          const q = n.account;
          yield* bC(() => j.validateAccount(q));
          if (h()) {
            yield* l.stop().pipe(Effect.catch(() => Effect.void));
            return null;
          }
          this.#cI.set(p, l);
          const { providers } = br("connectAccountReadyApply", { instance: this.#cR,
            aO: p,
            aD: k,
            O: n.account,
            U: l.contextCompaction ?? "unsupported",
            v: Date.now(),
            a: this.#cP.providers ?? [],
          });
          activated.push(p);
          this.#cw({ providers });
          if (this.#aA) yield* this.#aA.checkAll(p);
          return null;
        }).pipe(
          Effect.catch((d) =>
            Effect.gen({ self: this }, function* () {
              const f = b;
              if (f) yield* f.stop().pipe(Effect.catch(() => Effect.void));
              const k = d.cause;
              if (this.#cI.has(p)) return null;
              const l = this.#bl(k);
              e.warn("A provider did not start.", {
                provider: p,
                stage,
                durationMs: i(),
                timeout: n5.isProviderTimeout(l),
                message: shortenDiagnostic(this.#ct(l instanceof Error ? l.message : String(l))),
              });
              if (n5.isProviderTimeout(l)) {
                this.#M(p, l);
                const b = br("connectTimeoutApply", { instance: this.#cR,
                  aO: p,
                  stage,
                  as: this.#R,
                  aE: g ?? null,
                  aF: bi,
                  aX: sourceText("error.provider.startPaused", { provider: providerLabel(p) }),
                  aG: h(),
                  ay: this.#bu.has(p),
                  a: this.#cP.providers ?? [],
                  at: c?.version ?? null,
                  aH: j[p] ?? null,
                  aI: sourceText("error.provider.cliTimedOut", { provider: providerLabel(p) }),
                  aJ: sourceText("error.provider.cliTimedOutRefresh", { provider: providerLabel(p) }),
                });
                bx(e, b.logs);
                if (b.clearRestartTimer) {
                  clearTimeout(this.#bu.get(p));
                  this.#bu.delete(p);
                }
                if (b.delayMs !== null) this.#bc(p, b.delayMs, true);
                this.#cw({ providers: b.providers });
                return b.message;
              }
              const m = p === "codex" && stage === "account" && bk(l);
              const n = m && this.#ag(p, !h());
              const o =
                stage === "account" && classifyUserError(l) === "auth"
                  ? new ProviderSignInError({
                      message: sourceText("error.provider.signInExpired", { provider: providerLabel(p) }),
                    })
                  : m
                    ? new Error(
                        sourceText(
                          n ? "error.provider.serviceUnreachable" : "error.provider.serviceUnreachableRefresh",
                          { provider: providerLabel(p) },
                        ),
                        { cause: l },
                      )
                    : l;
              const q = this.#ct(o instanceof Error ? o.message : String(o));
              const r = br("connectFailureStatusApply", { instance: this.#cR,
                aO: p,
                al: o instanceof ProviderSignInError,
                am: o instanceof n1.CodexCliError,
                an: o instanceof n1.CodexCliError ? o.code : null,
                ao: c?.version ?? null,
                aK: this.#ct(redactText(o instanceof Error ? o.message : String(o))),
                a: this.#cP.providers ?? [],
              });
              this.#cw({ providers: r.providers });
              if (!(o instanceof n1.CodexCliError || o instanceof ProviderSignInError)) {
                this.#ar(p, "start_failed", o);
                if (!(o instanceof ProviderTempDiskSpaceError) && !m && this.#as(p, q))
                  return stage === "initialize" && !h() && this.#r(p, c) ? q : this.#aK(p);
              }
              if (p === "opencode" && isOpenCodeInternalFailure(o)) {
                const a = this.#at(p, !h());
                if (isOpenCodeStarting(o)) return this.#j(r.failure, a);
              }
              return q;
            }),
          ),
          Effect.onInterrupt(() => {
            const a = b;
            return a && this.#cI.get(p) !== a ? a.stop().pipe(Effect.catch(() => Effect.void)) : Effect.void;
          }),
        );
      },
      { concurrency: o.concurrency ?? "unbounded" },
    );
    if (o.afterStarts) yield* o.afterStarts;
    if (h()) return;
    const l = k.filter((m): m is string => m !== null);
    const n = br("connectFinalizeApply", { instance: this.#cR,
      az: [...d],
      activated,
      M: [...this.#cI.keys()],
      aL: l,
      aM: o.othersFollow === true,
      aN: o.notifyReady !== false,
      a: this.#cP.providers ?? bu.providers ?? [],
      aB: this.#cP.capabilities,
      D: this.#ak,
    });
    if (n.kind === "status") {
      if (n.status) this.#cw(n.status);
      return;
    }
    for (const p of activated) this.#aJ(p);
    if (!n.primaryProvider)
      return yield* new ProviderOperationFailed({ cause: new Error(sourceText("error.provider.noneReady")) });
    this.#cw({
      phase: "ready",
      cliVersion: n.cliVersion ?? null,
      auth: n3.requireProviderDriver(n.primaryProvider).authState(n.primaryAccount ?? null),
      providers: n.providers,
      capabilities: n.capabilities ?? this.#cP.capabilities,
      message: null,
    });
    const q = Effect.gen({ self: this }, function* () {
      const a = this.#cI.get("codex");
      const b = yield* this.#O();
      for (const p of activated) {
        const c = this.#cI.get(p);
        if (c && b.has(p))
          yield* this.#cS
            .onProviderActivated(p, this.#aQ.get(c) ?? 0)
            .pipe(Effect.forkIn(this.#cT, { startImmediately: true }));
      }
      this.#cw({});
      if (a) yield* this.#bM(a).pipe(Effect.ignore, Effect.forkIn(this.#cT));
      if (o.notifyReady !== false && !o.skipReadyHook && !this.#J)
        yield* this.#cS.onProvidersReady().pipe(toProviderOperationFailed);
    });
    if (o.refreshRuntimeInBackground) {
      yield* q.pipe(
        Effect.catch((a) => Effect.sync(() => this.#cs("provider_metadata_refresh_failed", a.cause))),
        Effect.catchDefect((a) => Effect.sync(() => this.#cs("provider_metadata_refresh_failed", a))),
        Effect.forkIn(this.#cT),
      );
      return;
    }
    yield* q;
  });
  configRevision(a: n0.AgentClient): number {
    return this.#aQ.get(a) ?? 0;
  }
  #ck(a: n0.AgentClient): void {
    this.#aQ.set(a, this.#cS.captureConfigRevision());
    this.#cS.bindClient(a);
    const b = n4.createAcpRequestEchoReader();
    a.on("diagnostic", (c, d) => {
      if (d?.shown) {
        this.#ar(a.provider, "diagnostic", shortenDiagnostic(this.#ct(c)));
        return;
      }
      const e = b(c);
      if (e !== undefined) {
        if (e !== null)
          t.warn("A provider logged an error that it also sent as a reply.", {
            provider: a.provider,
            method: e.method,
            message: e.error === null ? null : shortenDiagnostic(this.#ct(e.error)),
          });
        return;
      }
      if (!/error|failed|warning/i.test(c)) return;
      const redacted = this.#ct(c);
      const f = shortenDiagnostic(redacted);
      const g = br("diagnosticApply", { instance: this.#cR,
        aO: a.provider,
        redacted,
        P: f,
        aP: d?.duringStop === true,
        aQ: d?.stderr === true,
        u: agentProviderDescriptor(a.provider).reportsUsage,
        aR: isKeyOnlyProvider(a.provider),
        aS: this.#bS.mcpServers().map((a) => ({
          id: a.id,
          name: a.name,
          transport: a.transport,
          url: a.transport === "http" ? a.url : "",
        })),
        aT: this.#ch.names(),
      });
      bx(t, g.logs);
      if (g.refreshLimit) Effect.runFork(this.refreshUsageAfterLimit(a));
      if (g.mcp) this.#s(a.provider, g.mcp.server, g.mcp.message);
      if (g.emit !== null) this.#ar(a.provider, "diagnostic", g.emit);
    });
    a.on("notification", (b) => {
      if (b.method === "configWarning") this.#P(a, b.params);
      if (b.method === "mcpServer/startupStatus/updated") this.#t(a, b.params);
      if (b.method === "error") this.#Q(a, b.params);
      if (b.method === CUSTOM_AGENT_MODELS_LISTED) this.#aL(a);
    });
    a.once("exit", (b) => this.#cm(a, b));
  }
  #Q(a: n0.AgentClient, b: unknown): void {
    const c = sourceText("error.provider.signInExpired", { provider: providerLabel(a.provider) });
    if (n2.getString(b, "message") !== c) return;
    const d = [...this.#cC.values()].find((b) => b.client === a)?.accountId;
    const e = d ? this.#aA?.account(a.provider, d) : null;
    if (e) this.#aA?.foundSignedOut(e);
  }
  #P(a: n0.AgentClient, b: unknown): void {
    const c = n2.getString(b, "summary");
    if (!c || !n4.isIgnoredConfigDiagnostic(c)) return;
    e.warn("A provider ignored settings in its configuration.", {
      provider: a.provider,
      message: shortenDiagnostic(this.#ct(c)),
    });
  }
  #t(b: n0.AgentClient, c: unknown): void {
    const d = n2.getString(c, "name");
    const e = n2.getString(c, "status");
    const f = this.#bS.mcpServers();
    const g = br("mcpStartupApply", { instance: this.#cR,
      aO: b.provider,
      key: d ?? null,
      aU: e === "failed",
      a: f.map((a) => ({ id: a.id, name: a.name })),
    });
    if (!g.proceed) return;
    const message = shortenDiagnostic(this.#ct(n2.getString(c, "error") ?? ""));
    const h = typeof g.index === "number" ? f[g.index] : undefined;
    const i = typeof g.server === "string" ? g.server : null;
    t.warn("A provider reported an MCP server failure.", {
      provider: b.provider,
      server: i ?? h?.id ?? null,
      message,
    });
    if (g.reportGitHub) this.#l(b.provider);
    if (g.reportComputer) this.#m(b.provider);
    if (!h || !i) return;
    this.#u?.(h);
    const j = n2.getString(c, "failureReason") === "reauthenticationRequired" || n4.isMcpSignInDiagnostic(message);
    this.#s(b.provider, i, message, j);
  }
  #cm(b: n0.AgentClient, c: Error): void {
    const d = this.#bl(c);
    if (this.#ad(b, d)) return;
    if (this.#cI.get(b.provider) !== b || this.#cS.isStopping()) return;
    this.#cI.delete(b.provider);
    Effect.runFork(b.stop().pipe(Effect.ignore, Effect.forkIn(this.#cT)));
    this.#bI.unloadClientThreads(b);
    this.#cS.onProviderLost(b);
    this.#cM("exitRecovery", b.provider);
    this.#ar(b.provider, "exited", d);
    const f = br("handleExitApply", { instance: this.#cR,
      aO: b.provider,
      aV: d.message,
      ai: this.#ct(d.message),
      v: Date.now(),
      aW: this.#cI.size,
      a: this.#cP.providers ?? bu.providers ?? [],
      aF: bi,
      aX: sourceText("error.provider.startPaused", { provider: providerLabel(b.provider) }),
    });
    bx(e, f.logs);
    if (f.clearRestartTimer) {
      clearTimeout(this.#bu.get(b.provider));
      this.#bu.delete(b.provider);
    }
    this.#cw({
      phase: f.phase,
      providers: f.providers,
      capabilities: { ...this.#cP.capabilities, chat: f.chat },
      message: f.statusMessage,
    });
    if (f.delayMs !== null) this.#bc(b.provider, f.delayMs);
  }
  #bc(a: n0.AgentProvider, b: number, c = false): void {
    clearTimeout(this.#bu.get(a));
    this.#bu.set(
      a,
      setTimeout(() => {
        this.#bu.delete(a);
        Effect.runFork(this.#cK(a, c).pipe(Effect.forkIn(this.#cT)));
      }, b),
    );
  }
  #aT(a: n0.AgentProvider): number {
    return this.#co("slowStarts", a) ?? this.#R;
  }
  #y(a: n0.AgentProvider): number | undefined {
    if (a === "codex") return this.#R;
    return diskRestoring() ? Math.max(this.#aw, DISK_RESTORE_WAIT_MS) : undefined;
  }
  #bm(a: n0.AgentProvider, b: number | undefined): void {
    br("slowStartUpdate", { instance: this.#cR,
      aO: a,
      as: this.#R,
      aY: b ?? null,
    });
  }
  #bX(a: n0.AgentProvider): boolean {
    return (this.#co("startFailures", a) ?? 0) >= bg && !this.#cI.has(a);
  }
  #bO(a: n0.AgentProvider): boolean {
    if ((this.#co("startFailures", a) ?? 0) < bg) return false;
    return this.#cL("startWaitsForUser", a);
  }
  #as(a: n0.AgentProvider, b?: string | null): boolean {
    const c = br("countStartFailureApply", { instance: this.#cR, aO: a, aZ: b ?? null, aF: bi });
    if (c.clearRestartTimer) {
      clearTimeout(this.#bu.get(a));
      this.#bu.delete(a);
    }
    bx(e, c.logs);
    return c.stopped;
  }
  #r(a: n0.AgentProvider, b: n1.AgentCliInfo | null): boolean {
    const cliProvider = n3.requireProviderDriver(a).cliProvider ?? a;
    const c = this.#bq(a);
    const d = br("fallbackToInstalledCliApply", { instance: this.#cR,
      aO: a,
      cliProvider,
      at: b?.version ?? null,
      a0: b?.source ?? null,
      a1: bA<boolean>("providerRuntimeState.installedFallbackHas", {
        instance: this.#cb,
        provider: cliProvider,
      }),
      a2: cliProvider === "opencode",
      a3: b !== null && c !== undefined ? bh(b.version, c.version) : true,
    });
    bx(e, d.logs);
    if (d.action !== "fallback") return false;
    bA<boolean>("providerRuntimeState.installedFallbackAdd", {
      instance: this.#cb,
      provider: cliProvider,
    });
    this.#bw(a);
    this.#bc(a, 0, true);
    return true;
  }
  #aK(b: n0.AgentProvider): string {
    const c = br("showStartStoppedApply", { instance: this.#cR,
      aO: b,
      a: this.#cP.providers ?? [],
      aF: bi,
      aX: sourceText("error.provider.startPaused", { provider: providerLabel(b) }),
    });
    this.#cw({ providers: c.providers });
    return c.message;
  }
  #bw(a: n0.AgentProvider): void {
    this.#cr("restartAttempts", a);
    this.#aJ(a);
    clearTimeout(this.#bu.get(a));
    this.#bu.delete(a);
  }
  readonly #cK = Effect.fn("ProviderRuntime.restart")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b = false,
  ) {
    const c = this.#cv;
    for (let b = this.#bf.get(a); b; b = this.#bf.get(a)) {
      const a = b;
      yield* Deferred.await(a).pipe(Effect.ignore);
    }
    if (this.#cS.isStopping() || c !== this.#cv || this.#cI.has(a)) return;
    const notifyReady = !b || this.#cL("exitRecovery", a) || (this.#cI.size === 0 && this.#cF("released") === 0);
    yield* this.#bA(a, { notifyReady }, "restarting").pipe(
      Effect.catch((b) => Effect.sync(() => this.#ar(a, "restart_failed", b.cause))),
    );
    recordRestartActivity();
  }, Effect.uninterruptible);
  #j(a: Omit<AgentProviderStatus, "id">, b: string): string {
    const message = this.#bu.has("opencode") ? sourceText("error.provider.opencodeStillStarting") : b;
    this.#cw({
      providers: n5.updateProviderStatus(this.#cP.providers, "opencode", { ...a, message }),
    });
    return message;
  }
  #at(a: n0.AgentProvider, b: boolean): string {
    return sourceText(this.#ag(a, b) ? "error.provider.cliTimedOut" : "error.provider.cliTimedOutRefresh", {
      provider: providerLabel(a),
    });
  }
  signInRecheckPending(a: n0.AgentProvider): boolean {
    return this.#bi.has(a);
  }
  #bD(a: n0.AgentProvider, b: boolean): void {
    const c = this.#bi.get(a);
    if ((!c && !b) || c?.timer) return;
    const d = c?.attempts ?? 0;
    const e = ag[d];
    if (e === undefined) {
      this.#bi.delete(a);
      return;
    }
    const timer = setTimeout(() => {
      const b = this.#bi.get(a);
      if (b?.timer !== timer) return;
      b.timer = null;
      if (
        this.#cS.isStopping() ||
        this.#cI.has(a) ||
        this.#cE.has(a) ||
        this.#f.has(a) ||
        (a === "codex" && this.#cj.pending)
      ) {
        this.#bi.delete(a);
        return;
      }
      if (this.#bf.has(a) && n3.requireProviderDriver(a).rechecksFirstSignInFailure) {
        b.attempts -= 1;
        this.#bD(a, false);
        return;
      }
      Effect.runFork(
        this.#bA(a, { preserveCheckErrors: true }).pipe(
          Effect.ensuring(
            Effect.sync(() => {
              if (this.#bi.get(a)?.timer === null) this.#bi.delete(a);
            }),
          ),
          Effect.ignore,
          Effect.forkIn(this.#cT),
        ),
      );
    }, e);
    timer.unref?.();
    this.#bi.set(a, { attempts: d + 1, timer });
  }
  #aJ(a: n0.AgentProvider): void {
    const b = this.#bi.get(a);
    if (b?.timer) clearTimeout(b.timer);
    this.#bi.delete(a);
  }
  #ag(a: n0.AgentProvider, schedule: boolean): boolean {
    const b = br("scheduleStartRetryApply", { instance: this.#cR,
      aO: a,
      schedule,
    });
    if (b.delayMs === null) return false;
    this.#bc(a, b.delayMs, true);
    return true;
  }
  readonly #O = Effect.fn("ProviderRuntime.refreshModelCatalog")(function* (this: ProviderRuntime) {
    const a = br("modelRefreshBegin", { instance: this.#cR, v: Date.now() }).serial;
    const { fresh, timedOut, failed, sourceChanged } = yield* this.#bK.refresh();
    const { changed } = br("modelRefreshFreshApply", { instance: this.#cR, a4: a, N: fresh });
    const b = br("modelTimedOutApply", { instance: this.#cR, N: [...timedOut.keys()] });
    for (const [a, c] of timedOut) if (b.held.includes(a)) this.#ay.set(a, c);
    if (changed || sourceChanged) this.#cw({});
    for (const a of b.start)
      yield* this.#bP(a).pipe(Effect.ensuring(Effect.sync(() => this.#aM(a))), Effect.forkIn(this.#cT));
    for (const a of failed) {
      const b = this.#cI.get(a);
      if (!b || this.#A.has(b)) continue;
      this.#A.add(b);
      yield* Effect.gen({ self: this }, function* () {
        for (const c of bq) {
          yield* Effect.sleep(c);
          if (this.#cI.get(a) !== b) return;
          if (yield* this.#bP(a)) return;
        }
      }).pipe(Effect.forkIn(this.#cT));
    }
    return fresh;
  });
  readonly #bP = Effect.fn("ProviderRuntime.relistModels")(function* (this: ProviderRuntime, a: n0.AgentProvider) {
    const b = br("errorSerialGet", { instance: this.#cR, });
    if (!(yield* this.#bK.relist(a))) return false;
    br("modelRelistFinishApply", { instance: this.#cR, aO: a, a4: b });
    this.#cw({});
    const c = this.#cI.get(a);
    if (c) this.#cS.onModelsRelisted?.(a, this.configRevision(c));
    return true;
  });
  readonly #bN = Effect.fn("ProviderRuntime.rereadModels")(function* (this: ProviderRuntime) {
    if (this.#cS.isStopping() || this.#cP.phase !== "ready") return;
    const a: { providers: n0.AgentProvider[]; serial: number } = br("rereadModelsPlan", { instance: this.#cR,
      v: Date.now(),
      a6: bs,
      N: [...this.#cI.keys()],
      b: bA<n0.AgentProvider[]>("providerRuntimeState.offList", {
        instance: this.#cb,
      }),
      a5: n3.BUILT_IN_PROVIDER_DRIVERS.filter((a) => a.catalog?.relistWhileRunning).map((a) => a.id),
    });
    if (a.providers.length === 0) return;
    const c = (a: n0.AgentProvider) =>
      JSON.stringify([this.#bK.list().filter((b) => b.provider === a), this.#bK.source(a) ?? null]);
    let d = false;
    yield* Effect.forEach(
      a.providers,
      (b) =>
        Effect.gen({ self: this }, function* () {
          const e = c(b);
          const f = () => {
            if (!this.#ay.has(b)) return;
            this.#M(b, this.#ay.get(b));
            d = true;
          };
          if (!(yield* this.#bK.relist(b, { quiet: true, onQuietFailure: f }))) return;
          if (c(b) !== e) d = true;
          const g = br("rereadProviderApply", { instance: this.#cR, aO: b, a4: a.serial });
          if (g.changed) d = true;
        }).pipe(Effect.ensuring(Effect.sync(() => this.#aM(b)))),
      { concurrency: "unbounded", discard: true },
    );
    if (d) this.#cw({});
  });
  #aL(a: n0.AgentClient): void {
    const b = a.provider;
    const c = br("relistLateApply", { instance: this.#cR, aO: b, K: this.#cI.get(b) === a });
    if (c !== "start") return;
    Effect.runFork(this.#bP(b).pipe(Effect.ensuring(Effect.sync(() => this.#aM(b))), Effect.forkIn(this.#cT)));
  }
  #aM(a: n0.AgentProvider): void {
    const b = br("releaseRelistingApply", { instance: this.#cR, aO: a });
    this.#ay.delete(a);
    const c = this.#cI.get(a);
    if (b.late && c) this.#aL(c);
  }
  #ar(a: n0.AgentProvider, b: string, c: unknown, d?: string): void {
    this.#M(a, c);
    let e: FailureContext | undefined;
    if (b === "exited") {
      const a = classifyFailure(c);
      e = { causeCode: a === "unknown" ? "provider_exited" : a };
    }
    this.#cs(`${a}_${b}`, c, d, e);
    this.#cw({});
  }
  #s(a: n0.AgentProvider, b: string, c: string, d = n4.isMcpSignInDiagnostic(c)): void {
    const e = d ? "sign_in" : n4.mcpProviderFailureKind(c);
    const f = [a, b, e].join("\u0000");
    if (this.#cL("reportedMcpFailures", f)) return;
    this.#cM("reportedMcpFailures", f);
    const g = sourceText(n4.MCP_PROVIDER_FAILURE_TEXT[e], { provider: providerLabel(a), name: b });
    if (e === "sign_in" && this.#aP) this.#aP(a, b, g);
    else this.#cs("mcp_server_not_started", g);
  }
  #l(a: n0.AgentProvider): void {
    const b = [a, GITHUB_CONNECTOR_MCP_SERVER_ID].join("\u0000");
    if (this.#cL("reportedMcpFailures", b)) return;
    this.#cM("reportedMcpFailures", b);
    this.#cs(
      "mcp_server_not_started",
      sourceText("error.backend.githubToolsNotStarted", { provider: providerLabel(a) }),
    );
  }
  #m(a: n0.AgentProvider): void {
    const b = [a, COMPUTER_USE_MCP_SERVER_ID].join("\u0000");
    if (this.#cL("reportedMcpFailures", b)) return;
    this.#cM("reportedMcpFailures", b);
    this.#cs(
      `${a}_computer_use_not_started`,
      sourceText("error.backend.computerUseNotStarted", { provider: providerLabel(a) }),
    );
  }
  #M(provider: n0.AgentProvider, a: unknown): void {
    const message = shortenDiagnostic(this.#ct(redactText(a instanceof Error ? a.message : String(a))));
    br("recordProviderError", { instance: this.#cR, aO: provider, P: message, v: Date.now() });
    e.warn("A provider failed.", { provider, message });
  }
  readonly #bM = Effect.fn("ProviderRuntime.refreshUsage")(function* (
    this: ProviderRuntime,
    a: n0.AgentClient,
    model?: string,
    b = true,
  ) {
    const c = this.#cI.get(a.provider) === a;
    if (a.provider === "codex" && !(yield* this.#bn(a))) {
      br("codexRouteFailedApply", { instance: this.#cR, aO: a.provider, K: c });
      return { limits: [] } satisfies AccountUsage;
    }
    const d = yield* a
      .request(
        "account/rateLimits/read",
        a.provider === "codex" ? undefined : { model },
        n2.decodeAccountRateLimitsReadResult,
      )
      .pipe(toProviderOperationFailed);
    if (d.signedInEmail) yield* this.#z(a, d.signedInEmail);
    if (d.rateLimitResetCredits !== undefined) {
      const b = d.rateLimitResetCredits?.availableCount ?? null;
      this.#bJ.set(a, b);
      br("ownResetCreditsApply", { instance: this.#cR, aO: a.provider, K: c, z: b });
    }
    const usage = normalizeAccountUsage(d, a.provider === "codex" ? model : undefined);
    this.#ca(
      a,
      usage.limits.find((b) => b.id === a.provider),
    );
    const e = br("usageRefreshApply", { instance: this.#cR,
      aO: a.provider,
      K: c,
      a8: model === defaultUsageModel(a.provider),
      usage,
    });
    if (e.gateSucceeded) this.#cx(a.provider).succeeded();
    if (b) this.#cU({ type: "usage-changed", usage: structuredClone(usage) });
    return structuredClone(usage);
  });
  readonly #z = Effect.fn("ProviderRuntime.followSignedInAccount")(function* (
    this: ProviderRuntime,
    a: n0.AgentClient,
    b: string,
  ) {
    const { provider } = a;
    const c = this.#ce(provider);
    if (!c || this.#cI.get(provider) !== a) return;
    const d = b.toLowerCase();
    if (c.email?.toLowerCase() === d || this.#w.get(a) === d) return;
    const f = yield* Effect.result(
      a.request("account/read", { refreshToken: false }, Q(provider), 5_000).pipe(
        Effect.tap(({ account }) =>
          bC(() => {
            if (account) n3.requireProviderDriver(provider).validateAccount(account);
          }),
        ),
      ),
    );
    if (Result.isFailure(f)) {
      e.warn("Could not read the provider account after its sign-in changed.", { provider });
      return;
    }
    this.#w.set(a, d);
    const g = f.success.account;
    if (g) yield* this.#aW(provider, g, () => this.#cI.get(provider) === a);
  });
  readonly #aW = Effect.fn("ProviderRuntime.adoptOwnAccount")(function* (
    this: ProviderRuntime,
    a: n0.AgentProvider,
    b: NonNullable<n2.AccountReadResult["account"]>,
    c: () => boolean,
  ) {
    const d = this.#ce(a);
    if (!d || !c() || !bH(d, b)) return;
    this.#cg(a, b);
    this.#bW(a);
    const e = this.#cP.providers?.find((b) => b.id === a);
    if (e)
      this.#cw({
        providers: n5.updateProviderStatus(this.#cP.providers, a, { ...e, email: b.email ?? null }),
      });
    if (this.#aA && a !== "acp") yield* this.#aA.checkAll(a);
  });
  #bn(a: n0.AgentClient) {
    return readCodexRoutesToOpenai(a, providerCheckTimeoutMs(5_000)).pipe(
      Effect.tap((b) => Effect.sync(() => this.#K.set(a, b))),
      Effect.catch(() =>
        Effect.sync(() => {
          e.warn("Codex did not give its model route. OpenBot reads the ChatGPT usage.");
          return this.#K.get(a) ?? true;
        }),
      ),
    );
  }
  #cw(b: Partial<AgentStatus>): void {
    const c = br("setStatusApply", { instance: this.#cR,
      bb: this.#cP.providers ?? [],
      bc: Boolean(b.providers),
      a: b.providers ?? [],
    });
    if (b.providers) {
      for (const a of c.changed) {
        e.info("A provider changed state.", {
          provider: a.provider,
          from: a.from,
          to: a.to,
          connectionState: a.connectionState,
          version: a.version,
          message: a.message === null ? null : shortenDiagnostic(this.#ct(a.message)),
        });
      }
    }
    this.#cP = { ...this.#cP, ...b, capabilities: b.capabilities ?? this.#cP.capabilities };
    this.#cU({ type: "status", status: this.status() });
    for (const a of c.resumed) this.#cS.onProviderResumed(a);
    if (c.unready) this.#cS.onProvidersUnready?.();
  }
}
export class ProviderOperationFailed extends Schema.TaggedError<ProviderOperationFailed>()("ProviderOperationFailed", {
  cause: Schema.Defect(),
}) {}
const { sync: bC, rewrap: toProviderOperationFailed } = causeHelpers(ProviderOperationFailed);
const bD = Effect.fnUntraced(function* (
  a: n1.AgentCliInfo,
  b: CliSignInCommand,
  c: SignInRegion,
  d: Readonly<Record<string, string>>,
) {
  const { argv, savedSignIn } = b;
  const e = n1.cliSpawnTarget(a.executable, typeof argv === "function" ? yield* argv(a, c) : argv);
  const env = { ...process.env, ...n1.cliPathEnvironment(a), ...b.env(a, c), ...d };
  const f = yield* n5.watchSavedSignIn(savedSignIn?.(a, env));
  const child = yield* Effect.acquireRelease(
    Effect.try({
      try: () =>
        spawn(e.command, e.args, {
          cwd: process.cwd(),
          env,
          stdio: b.failureText ? ["ignore", "pipe", "pipe"] : "ignore",
          shell: false,
          windowsHide: process.platform === "win32",
          windowsVerbatimArguments: e.windowsVerbatimArguments,
        }),
      catch: (cause) => new CliLoginFailed({ cause }),
    }),
    (a) => stopProcessTree(a).pipe(Effect.orDie),
  );
  return { child, done: n5.orNewSavedSignIn(n5.waitForSignInProcess(child, b), f, undefined) };
});
const bE = (a: n0.AgentProvider): boolean =>
  process.platform === "win32" && agentProviderDescriptor(a).windowsCodeSignIn === "link";
const bF = Effect.fnUntraced(function* (a: n1.AgentCliInfo, b: CliSignInCommand) {
  const c = Deferred.makeUnsafe<string>();
  const d = yield* captureBrowser((a) => {
    Deferred.doneUnsafe(c, Effect.succeed(a));
    return Promise.resolve();
  });
  const { child, done } = yield* bD(a, b, "global", d);
  const e = yield* Effect.forkScoped(done);
  return bG(c, child, Fiber.join(e));
});
function bG(a: Deferred.Deferred<string>, child: RunningProcess, done: CliLoginProcess["done"]): CliLoginProcess {
  const b = () => new CliCodeLoginFailed({ cause: new Error(sourceText("error.provider.codeLoginNoLink")) });
  return {
    child,
    done,
    prompt: Effect.raceFirst(
      Deferred.await(a).pipe(Effect.map((verificationUrl): CliCodePrompt => ({ flow: "link", verificationUrl }))),
      done.pipe(
        Effect.as(null),
        Effect.mapError((cause) => new CliCodeLoginFailed({ cause })),
      ),
    ).pipe(
      Effect.timeoutOrElse({ duration: PROMPT_TIMEOUT_MS, orElse: () => Effect.fail(b()) }),
      Effect.tapError(() => stopProcessTree(child).pipe(Effect.ignore)),
    ),
    submit() {
      throw new Error(sourceText("error.provider.codeLoginNotWaiting"));
    },
  };
}
const bH = (
  a: NonNullable<n2.AccountReadResult["account"]>,
  b: NonNullable<n2.AccountReadResult["account"]>,
): boolean => operations.accountChangedNative(a, b);
function bI(provider: n0.AgentProvider): AccountUsageLimit {
  return requireNative(callNative<{ limit: AccountUsageLimit }>({ op: "readFailedLimit", provider })).limit;
}
const bJ = (a: { readonly cause: unknown }): boolean =>
  operations.usageReadRefusedNative.from(
      a.cause instanceof RequestError && a.cause.code === -32000,
      classifyUserError(a.cause),
    );

export { toProviderOperationFailed };
