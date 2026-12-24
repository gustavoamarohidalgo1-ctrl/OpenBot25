import { randomUUID } from "node:crypto";
import type {
  AgentApproval,
  AgentApprovalKind,
  AgentEvent,
  AgentPromptQuestion,
  AgentPromptResolution,
  BrowserTab,
  BrowserTakeoverRequest,
  ConversationNearPayment,
  CreditsHold,
  LocalBrowserSecretResponse,
  MediaApprovalChoice,
  MediaApprovalOffer,
  RespondToApprovalInput,
  RespondToBrowserTakeoverInput,
  RespondToCreditsHoldInput,
  RespondToMediaApprovalInput,
  RespondToPromptInput,
} from "@openbot/contracts/ipc";
import {
  AGENT_RUNTIME_ATTENTION_LIMIT,
  AGENT_WELCOME_ITEM_TYPE,
  cardBrand,
  NEAR_PAYMENT_ITEM_TYPE,
  NEAR_WALLET_LIMITS,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isOneOf, isString } from "@openbot/contracts/runtime-values";
import { normalizeTwoStepKey, twoStepKeySecret } from "@openbot/contracts/two-step-code";
import * as n0 from "@openbot/contracts/ui-blocks";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText, registerSecretValue, toLogValue } from "@openbot/logging";
import { Deferred, Effect, Option, Result, Schema } from "effect";
import { getDomain } from "tldts";
import type { AgentApiKeys, SavedApiKey } from "../agent-api-keys";
import type { AgentClient, AgentProvider } from "../agent-client";
import { browserFailure, secureInputFailure } from "../browser-effects";
import type { AgentScriptTab } from "../browser-host";
import type { BrowserCardVault } from "../browser-tool-actions";
import { repairBrowserToolInput } from "../browser-tool-input";
import { type BrowserToolArguments, parseBrowserToolCall } from "../browser-tools";
import { causeHelpers } from "../effect-boundary";
import { LINK_CARD_ID_PREFIX, type LinkWallet } from "../link-wallet";
import { nativeDocument, nativeInlineAdapter, requireNative } from "../native-request";
import type { NearPaymentResult, NearWallet } from "../near-wallet";
import * as n1 from "../password-vault";
import * as n2 from "../protocol";
import { type BridgeValue, bridgeValue } from "../rust-backend";
import * as n3 from "../vault-items";
import * as n4 from "./approval-automation";
import type {
  AgentPersonWait,
  ApprovalReply,
  ApprovalResponder,
  AttentionBrowserHost,
  AttentionConversation,
  AttentionRegistryOptions,
  CodexSubagentParent,
  CreditAnswerVia,
  CreditsHoldAnswer,
  CreditsHoldCall,
  CreditsHoldWallet,
  HostedSiteApprovals,
  LateAnswerTarget,
  LocalAttentionResponse,
  MediaApprovalAnswer,
  OwnerCardCall,
  PendingApproval,
  PendingBrowserTakeover,
  PendingCreditsHold,
  PendingPrompt,
  PromptResponder,
  RoutineAttention,
  RuntimeAttention,
  SurfacedUiBlock,
  ToolAnswer,
  ToolApprovalDecision,
  VaultAgentSave,
} from "./attention-registry-types";
import * as n5 from "./hosted-site-coordinator";
import type { HostedSiteMutationTool } from "./hosted-site-events";
import { ForbiddenAttentionAnswer, InactiveAttentionRequest } from "./inactive-attention-request";
import { nearPaymentText } from "./near-payment-message";
import * as n6 from "./prompts";
import { compactRuntimeApproval, compactRuntimeQuestion } from "./runtime-snapshot";
import { isDynamicToolCall } from "./thread-items";

export type { ApprovalResponder, AttentionBrowserHost, CodexSubagentParent, CreditAnswerVia, CreditsHoldAnswer, CreditsHoldCall, CreditsHoldWallet, LocalAttentionResponse, PromptResponder, ToolApprovalDecision } from "./attention-registry-types";

const logger = createOpenBotLogger("attention-registry");
const native = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1");
const resultNative = (fields: DynamicRecord): n2.DynamicToolResult => native.read("envelope", { op: "result", ...fields }, "");
const attentionText = (kind: string, fields?: DynamicRecord): string => native.read("text", { op: "text", kind, ...fields });
const takeoverText = (code: string, fields?: DynamicRecord): string =>
  attentionText("browserTakeoverMessage", { code, ...fields });
const takeoverError = (code: string, fields?: DynamicRecord): n2.DynamicToolResult =>
  n6.browserTakeoverError(takeoverText(code, fields));
const textError = (kind: string, fields?: DynamicRecord): n2.DynamicToolResult =>
  n6.browserTakeoverError(attentionText(kind, fields));

const outlivesTurn = (pending: PendingPrompt): boolean => pending.detached !== undefined || pending.subagent === true;

function tr<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `toolRouterLogic.${op}`, ...payload }))),
  );
}

function approval(
  requestId: n2.RequestId,
  agentId: string,
  threadId: string,
  turnId: string,
  reason: string,
  fields: DynamicRecord = {},
): AgentApproval {
  return tr<AgentApproval>("approvalObject", { requestId, agentId, threadId, turnId, reason, ...fields });
}

const AUTOMATIC_RESPONDER: PromptResponder = { privileged: true, automatic: true };
const TOOL_APPROVAL_METHOD = "openbot/tool-approval";
const USER_ANSWER_LIMIT_MS = 10 * 60_000;
const decodePasswordArgument = Schema.decodeUnknownOption(Schema.Struct({ password: Schema.String }));
const decodeTwoStepKeyArgument = Schema.decodeUnknownOption(Schema.Struct({ twoStepKey: Schema.String }));
const WAIT_KINDS = ["approval", "answer", "browser"] as const;

const releaseAttentionFlow = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "attentionFlow.drop", instance });
  } catch {
    return;
  }
});

function createAttentionFlow(): number {
  const result = bridgeValue({ op: "attentionFlow.create" });
  if (!isDynamicRecord(result) || typeof result.instance !== "number") {
    throw new Error("Native operation is unavailable.");
  }
  return result.instance;
}

const staticAttentionFlow = createAttentionFlow();

function callFlow(instance: number, action: string, payload: DynamicRecord = {}): BridgeValue {
  return bridgeValue({ op: `attentionFlow.${action}`, instance, ...payload });
}

function callFlowRecord(instance: number, action: string, payload: DynamicRecord = {}): DynamicRecord {
  const value = callFlow(instance, action, payload);
  if (!isDynamicRecord(value)) {
    throw new Error("Native operation is unavailable.");
  }
  return value;
}

function callFlowBool(instance: number, action: string, payload: DynamicRecord = {}): boolean {
  return callFlow(instance, action, payload) === true;
}

function logic<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `messagingOauthLogic.${op}`, ...payload }))),
  );
}

function isRequestId(value: unknown): value is n2.RequestId {
  return typeof value === "string" || typeof value === "number";
}

function toRequestIdList(value: unknown): n2.RequestId[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value.filter(isRequestId);
}

const asCreditsHold = (value: DynamicRecord): CreditsHold => logic<CreditsHold>("asCreditsHold", { value });

const asToolAnswer = (value: DynamicRecord, fallbackDecision: ToolApprovalDecision): ToolAnswer =>
  logic<ToolAnswer>("asToolAnswer", { value, fallbackDecision });

const asCreditsHoldAnswer = (value: unknown): CreditsHoldAnswer | null =>
  logic<CreditsHoldAnswer | null>("asCreditsHoldAnswer", { value });

const asVaultSkipPlan = (
  value: unknown,
): { loginId?: string; skipped: string; card?: BrowserTakeoverRequest["vaultSkip"] } | null =>
  logic<{ loginId?: string; skipped: string; card?: BrowserTakeoverRequest["vaultSkip"] } | null>("asVaultSkipPlan", {
    value,
  });

const INACTIVE_ATTENTION_ERRORS = ["error.backend.approvalInactive", "error.backend.authRequestInactive"] as const;
const FORBIDDEN_ATTENTION_ERRORS = [
  "error.backend.creditsHoldAdminOnly",
  "error.backend.approvalOwnerOnly",
  "error.backend.feedbackNeedsPhone",
] as const;
const PLAIN_ATTENTION_ERRORS = ["error.backend.takeoverInactive", "error.backend.authSubmitting"] as const;

function attentionError(key: string): Error {
  if (isOneOf(INACTIVE_ATTENTION_ERRORS, key)) {
    return new InactiveAttentionRequest(sourceText(key));
  }
  if (isOneOf(FORBIDDEN_ATTENTION_ERRORS, key)) {
    return new ForbiddenAttentionAnswer(sourceText(key));
  }
  if (isOneOf(PLAIN_ATTENTION_ERRORS, key)) {
    return new Error(sourceText(key));
  }
  return new Error(key);
}

function answerVia(responder: ApprovalResponder | undefined): CreditAnswerVia {
  return responder ? "remote" : "local";
}

function toolAnswer(
  decision: ToolApprovalDecision,
  responder?: ApprovalResponder,
  choice?: MediaApprovalChoice,
): ToolAnswer {
  return logic<ToolAnswer>("toolAnswer", {
    flow: staticAttentionFlow,
    decision,
    responder: responder ?? null,
    choice: choice ?? null,
  });
}

function ownerCardCall(
  approval: AgentApproval,
  request: n2.AppServerRequest,
): Omit<OwnerCardCall, "providerRequestId"> | null {
  return logic<Omit<OwnerCardCall, "providerRequestId"> | null>("ownerCardCall", {
    flow: staticAttentionFlow,
    approval,
    params: request.params,
    answerBeforePresent: request.answerBeforeMs !== undefined,
    dynamic: isDynamicToolCall(request.params),
  });
}

const agentScriptNote = (
  tabs: readonly AgentScriptTab[],
  agentId: string,
  agentName: (agentId: string) => string | undefined,
): string =>
  attentionText("agentScriptNote", {
    tabs: tabs.map((tab) => ({
      tabId: tab.tabId,
      ownerAgentId: tab.ownerAgentId,
      ownerName:
        tab.tabId === null && tab.ownerAgentId !== null && tab.ownerAgentId !== agentId
          ? (agentName(tab.ownerAgentId) ?? null)
          : null,
    })),
    agentId,
  });

function httpsHost(address: string): string | null {
  try {
    const url = new URL(address);
    return native.required.httpsHostOkNative(url.protocol, url.hostname);
  } catch {
    return null;
  }
}

function sameSite(address: string, merchant: string): boolean {
  const host = httpsHost(address);
  if (!host) {
    return false;
  }
  const domain = getDomain(host, { allowPrivateDomains: true });
  return domain !== null && domain === getDomain(merchant, { allowPrivateDomains: true });
}

function vaultChange(args: BrowserToolArguments<"save_vault_item">): VaultAgentSave | string {
  const url = args.website ? n1.websiteUrl(args.website) : null;
  return logic<VaultAgentSave | string>("vaultChange", {
    flow: staticAttentionFlow,
    args,
    twoStepKeyInvalid: Boolean(args.twoStepKey && normalizeTwoStepKey(args.twoStepKey) === null),
    urlOrigin: url?.origin ?? null,
    urlHttp: url !== null && n1.isWebProtocol(url),
    urlHostname: url?.hostname ?? null,
  });
}

function vaultFailure(action: "save" | "delete", failure: n1.PasswordVaultError): n2.DynamicToolResult {
  logger.warn(`Unable to ${action} a Vault item for an agent`, { error: toLogValue(failure.cause) });
  const { cause } = failure;
  return n6.browserTakeoverError(
    takeoverText("vaultFailure", {
      action,
      message: cause instanceof Error && !("code" in cause) ? cause.message : null,
    }),
  );
}

const vaultResult = (value: { status: string } & n3.VaultAgentResult): n2.DynamicToolResult => ({
  success: true,
  contentItems: [{ type: "inputText", text: JSON.stringify(value) }],
});

interface EnteredVaultCard extends Omit<Extract<n3.VaultEnteredItem, { kind: "card" }>, "expMonth" | "expYear"> {
  expMonth: number | null;
  expYear: number | null;
}

function enteredVaultItem(
  kind: n0.UiVaultRequestKind,
  values: Readonly<Record<string, n0.UiBlockValue>>,
): n3.VaultEnteredItem | null {
  const item = logic<Exclude<n3.VaultEnteredItem, { kind: "card" }> | EnteredVaultCard | null>("enteredVaultItem", {
    flow: staticAttentionFlow,
    kind,
    values,
  });
  if (item?.kind !== "card") {
    return item;
  }
  return { ...item, expMonth: item.expMonth ?? Number.NaN, expYear: item.expYear ?? Number.NaN };
}

function takeoverCall() {
  const completion = Deferred.makeUnsafe<n2.DynamicToolResult>();
  const resolve = (result: n2.DynamicToolResult) => {
    Deferred.doneUnsafe(completion, Effect.succeed(result));
  };
  return { completion, resolve };
}

export class AttentionRegistry {
  readonly #localHandles = new WeakMap<PendingPrompt | PendingApproval | PendingBrowserTakeover, string>();
  readonly #conversation: AttentionConversation;
  readonly #browser: AttentionBrowserHost;
  readonly #hostedSites: HostedSiteApprovals;
  readonly #routines: RoutineAttention;
  readonly #approvalAutomation: n4.ApprovalAutomationPolicy;
  readonly #workspaceSandboxed: (agentId: string) => boolean;
  readonly #confinedWritesAllowed: (agentId: string, paths: readonly string[]) => boolean;
  readonly #beforeFileChangeAccepted: NonNullable<AttentionRegistryOptions["beforeFileChangeAccepted"]>;
  readonly #messagingThread: (threadId: string) => boolean;
  readonly #messagingRequestTurn: (agentId: string, turnId: string) => boolean;
  readonly #approvalChatThread: (agentId: string, threadId: string) => string;
  readonly #emit: (event: AgentEvent) => void;
  readonly #emitError: (code: string, error: unknown, agentId?: string) => void;
  readonly #emitRuntimeSnapshot: () => void;
  readonly #passwordVault: n1.PasswordVault | null;
  readonly #vaultItems: n3.VaultItems | null;
  readonly #linkWallet: LinkWallet | null;
  readonly #nearWallet: NearWallet | null;
  readonly #agentName: (agentId: string) => string | undefined;
  readonly #noteVaultChange: (agentId: string, threadId: string, turnId: string, text: string) => void;
  readonly #apiKeys: AgentApiKeys | null;
  readonly #codexSubagentParent: (childThreadId: string) => CodexSubagentParent | undefined;
  readonly #lateAnswerTarget: (agentId: string, publicThreadId: string) => LateAnswerTarget | null;
  readonly #sendLateAnswer: NonNullable<AttentionRegistryOptions["sendLateAnswer"]>;
  readonly #userAnswerLimitMs: number;
  readonly #prompts = new Map<n2.RequestId, PendingPrompt>();
  readonly #approvals = new Map<n2.RequestId, PendingApproval>();
  readonly #takeovers = new Map<n2.RequestId, PendingBrowserTakeover>();
  readonly #flow: number;
  #dropped = false;

  constructor(options: AttentionRegistryOptions) {
    this.#conversation = options.conversation;
    this.#browser = options.browser;
    this.#hostedSites = options.hostedSites;
    this.#routines = options.routines;
    this.#approvalAutomation = options.approvalAutomation ?? n4.NO_APPROVAL_AUTOMATION;
    this.#workspaceSandboxed = options.workspaceSandboxed ?? (() => false);
    this.#confinedWritesAllowed = options.confinedWritesAllowed ?? (() => false);
    this.#beforeFileChangeAccepted = options.beforeFileChangeAccepted ?? (() => Effect.void);
    this.#messagingThread = options.messagingThread ?? (() => false);
    this.#messagingRequestTurn = options.messagingRequestTurn ?? (() => false);
    this.#approvalChatThread = options.approvalChatThread ?? ((_agentId, threadId) => threadId);
    this.#emit = options.emit;
    this.#emitError = options.emitError;
    this.#emitRuntimeSnapshot = options.emitRuntimeSnapshot;
    this.#passwordVault = options.passwordVault ?? null;
    this.#vaultItems = options.vaultItems ?? null;
    this.#linkWallet = options.linkWallet ?? null;
    this.#nearWallet = options.nearWallet ?? null;
    this.#agentName = options.agentName ?? (() => undefined);
    this.#noteVaultChange = options.noteVaultChange ?? (() => undefined);
    this.#apiKeys = options.apiKeys ?? null;
    this.#lateAnswerTarget = options.lateAnswerTarget ?? (() => null);
    this.#sendLateAnswer = options.sendLateAnswer ?? (() => undefined);
    this.#userAnswerLimitMs = options.userAnswerLimitMs ?? USER_ANSWER_LIMIT_MS;
    this.#codexSubagentParent = options.codexSubagentParent ?? (() => undefined);
    this.#flow = createAttentionFlow();
    releaseAttentionFlow.register(this, this.#flow, this);
  }

  dispose(): void {
    if (this.#dropped) {
      return;
    }
    this.#dropped = true;
    releaseAttentionFlow.unregister(this);
    callFlow(this.#flow, "drop");
  }

  #sync(client?: AgentClient): void {
    const matches = (owner: AgentClient) => owner === client;
    const prompts = [...this.#prompts.values()].map(
      ({ client: owner, autoAnswer, detach, expireTimer: _timer, ...pending }) => ({
        ...pending,
        provider: owner.provider,
        hasAutoAnswer: autoAnswer !== undefined,
        hasDetach: detach !== undefined,
        clientMatches: matches(owner),
      }),
    );
    const approvals = [...this.#approvals.values()].map(
      ({ client: owner, decide: _decide, hostedSiteMutation: _mutation, creditsHold, media, ...pending }) => ({
        ...pending,
        hasMedia: media !== undefined,
        mediaModels: media ? media.models.map((model) => model.id) : [],
        hasCreditsHold: creditsHold !== undefined,
        creditsHoldCall: creditsHold?.call ?? null,
        clientMatches: matches(owner),
      }),
    );
    const takeovers = [...this.#takeovers.entries()].map(
      ([requestId, { client: owner, secret, resolve: _resolve, ...pending }]) => ({
        ...pending,
        requestId,
        hasSecret: secret !== undefined,
        clientMatches: matches(owner),
      }),
    );
    callFlow(this.#flow, "syncv", { v: tr("syncRows", { prompts, approvals, takeovers }) });
  }

  #vaultAgent(agentId: string): n3.VaultAgent {
    return { id: agentId, name: this.#agentName(agentId) };
  }

  agentIdForRequest(requestId: n2.RequestId): string | undefined {
    return (
      this.#prompts.get(requestId)?.agentId ??
      this.#approvals.get(requestId)?.approval.agentId ??
      this.#takeovers.get(requestId)?.request.agentId
    );
  }

  pendingApproval(requestId: n2.RequestId): AgentApproval | undefined {
    const pending = this.#approvals.get(requestId);
    return pending ? structuredClone(pending.approval) : undefined;
  }

  pendingMediaApproval(agentId: string, requestId: n2.RequestId): MediaApprovalOffer | undefined {
    const pending = this.#approvals.get(requestId);
    if (!pending?.media || pending.approval.agentId !== agentId) {
      return undefined;
    }
    return structuredClone(pending.media);
  }

  pendingCreditsHold(agentId: string, requestId: n2.RequestId, canEnable: boolean): CreditsHold | undefined {
    const pending = this.#approvals.get(requestId);
    if (!pending?.creditsHold || pending.approval.agentId !== agentId) {
      return undefined;
    }
    return this.#creditsHoldSummary(pending, pending.creditsHold, canEnable);
  }

  #creditsHoldGroup(pending: PendingApproval): PendingApproval[] {
    this.#sync();
    const { agentId, threadId, turnId } = pending.approval;
    const ids = toRequestIdList(callFlow(this.#flow, "creditsHoldGroup", { agentId, threadId, turnId }));
    const group: PendingApproval[] = [];
    for (const id of ids) {
      const match = this.#approvals.get(id);
      if (match) {
        group.push(match);
      }
    }
    return group;
  }

  #creditsHoldSummary(pending: PendingApproval, hold: PendingCreditsHold, canEnable: boolean): CreditsHold {
    this.#sync();
    const { agentId, threadId, turnId } = pending.approval;
    return asCreditsHold(
      callFlowRecord(this.#flow, "creditsHoldSummary", {
        agentId,
        threadId,
        turnId,
        balance: hold.balance,
        walletAllowed: hold.wallet.agentsAllowed(),
        canEnable,
      }),
    );
  }

  #resolveCreditsHolds(group: readonly PendingApproval[], answer: CreditsHoldAnswer): void {
    for (const pending of group) {
      if (this.#approvals.get(pending.id) !== pending) {
        continue;
      }
      this.#approvals.delete(pending.id);
      this.#routines.markRunningForTurn(pending.approval.turnId);
      this.#emitInputResolved("approval", pending.id, pending.approval.agentId);
      pending.creditsHold?.answer(answer);
    }
    this.#emitRuntimeSnapshot();
  }

  readonly respondToCreditsHold = Effect.fn("AttentionRegistry.respondToCreditsHold")(function* (
    this: AttentionRegistry,
    input: RespondToCreditsHoldInput,
    responder?: ApprovalResponder,
    automatic = false,
  ) {
    const { pending, hold, canEnable, skipAnswer, continueAnswer } = yield* attentionStep(() => {
      this.#sync();
      const start = callFlowRecord(this.#flow, "creditsHoldStart", {
        requestId: input.requestId,
        agentId: input.agentId,
        action: input.action,
        automatic,
        responder: responder ?? null,
        responderPresent: responder !== undefined,
        canAdminister: responder?.person?.canAdminister ?? null,
        owner: responder?.owner === true,
      });
      if (start.kind === "error" && isString(start.key)) {
        throw attentionError(start.key);
      }
      const value = this.#approvals.get(input.requestId);
      if (!value?.creditsHold) {
        throw new InactiveAttentionRequest(sourceText("error.backend.approvalInactive"));
      }
      const parsedSkip = asCreditsHoldAnswer(start.skipAnswer);
      const parsedContinue = asCreditsHoldAnswer(start.continueAnswer);
      return {
        pending: value,
        hold: value.creditsHold,
        canEnable: start.canEnable === true,
        skipAnswer: {
          ...(parsedSkip ?? {
            action: input.action === "mute" ? "mute" : "skip",
            via: automatic ? "automatic" : answerVia(responder),
          }),
          ...(responder ? { responder } : {}),
        },
        continueAnswer: {
          ...(parsedContinue ?? { action: "continue", via: automatic ? "automatic" : answerVia(responder) }),
          ...(responder ? { responder } : {}),
        },
      };
    });
    if (input.action === "skip" || input.action === "mute") {
      this.#resolveCreditsHolds(this.#creditsHoldGroup(pending), skipAnswer);
      return null;
    }
    if (input.action === "enable" && !hold.wallet.agentsAllowed()) {
      yield* hold.wallet.enableAgents().pipe(Effect.mapError((cause) => new AttentionOperationFailed({ cause })));
    }
    if (!hold.wallet.agentsAllowed()) {
      return this.#creditsHoldSummary(pending, hold, canEnable);
    }
    const balance = yield* hold.wallet.balance();
    this.#sync();
    const { agentId, threadId, turnId } = pending.approval;
    const outcome = callFlowRecord(this.#flow, "creditsHoldOutcome", {
      agentId,
      threadId,
      turnId,
      balance,
    });
    const group: PendingApproval[] = [];
    for (const id of toRequestIdList(outcome.ids)) {
      const match = this.#approvals.get(id);
      if (match) {
        group.push(match);
      }
    }
    if (outcome.short === true) {
      for (const other of group) {
        if (other.creditsHold) {
          other.creditsHold.balance = balance;
        }
      }
      return this.#creditsHoldSummary(pending, hold, canEnable);
    }
    this.#resolveCreditsHolds(group, continueAnswer);
    return null;
  }, Effect.uninterruptible).bind(this);

  recheckCreditsHolds(): void {
    this.#sync();
    const targets = callFlow(this.#flow, "creditsHoldRecheckTargets");
    if (!Array.isArray(targets)) {
      return;
    }
    for (const raw of targets) {
      if (!isDynamicRecord(raw) || !isRequestId(raw.requestId) || !isString(raw.agentId)) {
        continue;
      }
      const requestId = raw.requestId;
      const agentId = raw.agentId;
      const pending = this.#approvals.get(requestId);
      if (!pending) {
        continue;
      }
      const report = (error: unknown) =>
        Effect.sync(() => {
          if (this.#approvals.get(requestId) === pending) {
            this.#emitError("credits_hold_recheck_failed", error, agentId);
          }
        });
      Effect.runFork(
        this.respondToCreditsHold({ agentId, requestId, action: "continue" }, undefined, true).pipe(
          Effect.catch(report),
          Effect.catchDefect(report),
        ),
      );
    }
  }

  hasAttentionFor(agentId: string): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "hasAttentionFor", { agentId });
  }

  waitsFor(agentId: string): AgentPersonWait[] {
    this.#sync();
    const value = callFlow(this.#flow, "waitsFor", { agentId });
    if (!Array.isArray(value)) {
      return [];
    }
    const kinds: AgentPersonWait[] = [];
    for (const item of value) {
      if (isOneOf(WAIT_KINDS, item)) {
        kinds.push(item);
      }
    }
    return kinds;
  }

  waitsForPersonInTurn(agentId: string, turnId: string): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "waitsForPerson", { agentId, turnId });
  }

  hasAttentionForTurn(threadId: string, turnId: string): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "hasAttentionForTurn", { threadId, turnId });
  }

  localAttention(agentId: string) {
    return {
      prompts: [...this.#prompts.values()]
        .filter((pending) => pending.agentId === agentId)
        .map((pending) => ({
          requestId: this.#localHandle(pending),
          questions: structuredClone(pending.questions),
          requiresOpenBot: pending.questions.some(localQuestionNeedsOpenBot),
        })),
      approvals: [...this.#approvals.values()]
        .filter((pending) => pending.approval.agentId === agentId)
        .map((pending) => ({
          ...structuredClone(pending.approval),
          requestId: this.#localHandle(pending),
        })),
      browserTakeovers: [...this.#takeovers.values()]
        .filter((pending) => pending.request.agentId === agentId)
        .map((pending) => ({
          requestId: this.#localHandle(pending),
          requiresOpenBot: true,
        })),
    };
  }

  readonly respondToLocalAttention = Effect.fn("AttentionRegistry.respondToLocalAttention")(function* (
    this: AttentionRegistry,
    agentId: string,
    input: LocalAttentionResponse,
  ) {
    if (input.kind === "prompt") {
      const pending = [...this.#prompts.values()].find(
        (entry) => entry.agentId === agentId && this.#localHandles.get(entry) === input.requestId,
      );
      if (!pending || pending.questions.some(localQuestionNeedsOpenBot)) {
        return yield* attentionStep(() => {
          throw new InactiveAttentionRequest(sourceText("error.backend.promptInactive"));
        });
      }
      return yield* this.respondToPrompt({ requestId: pending.id, answers: input.answers }, { privileged: false });
    }
    const pending = [...this.#approvals.values()].find(
      (entry) => entry.approval.agentId === agentId && this.#localHandles.get(entry) === input.requestId,
    );
    if (!pending) {
      return yield* attentionStep(() => {
        throw new InactiveAttentionRequest(sourceText("error.backend.approvalInactive"));
      });
    }
    return yield* this.respondToApproval({ requestId: pending.id, decision: input.decision }, { owner: false });
  }).bind(this);

  #localHandle(pending: PendingPrompt | PendingApproval | PendingBrowserTakeover): string {
    const existing = this.#localHandles.get(pending);
    if (existing) {
      return existing;
    }
    const handle = randomUUID();
    this.#localHandles.set(pending, handle);
    return handle;
  }

  hasDetachedQuestionHoldingRestart(now = Date.now()): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "hasDetachedQuestionHoldingRestart", { nowMs: now });
  }

  pendingPrompts(): RuntimeAttention["pendingPrompts"] {
    return [...this.#prompts.values()].map((pending) => ({
      requestId: pending.id,
      agentId: pending.agentId,
      threadId: pending.publicThreadId,
      turnId: pending.turnId,
      questions: pending.questions.map(compactRuntimeQuestion),
      ...(outlivesTurn(pending) ? { detached: true as const } : {}),
    }));
  }

  pendingAttention(): {
    prompts: RuntimeAttention["pendingPrompts"];
    approvals: AgentApproval[];
    takeovers: BrowserTakeoverRequest[];
  } {
    return {
      prompts: this.pendingPrompts(),
      approvals: [...this.#approvals.values()].map((pending) => structuredClone(pending.approval)),
      takeovers: [...this.#takeovers.values()].map((pending) => structuredClone(pending.request)),
    };
  }

  runtimeAttention(): RuntimeAttention {
    const attentionComplete =
      this.#prompts.size + this.#approvals.size + this.#takeovers.size <= AGENT_RUNTIME_ATTENTION_LIMIT;
    let remainingAttention = AGENT_RUNTIME_ATTENTION_LIMIT;
    const pendingPrompts = this.pendingPrompts().slice(0, remainingAttention);
    remainingAttention -= pendingPrompts.length;
    const pendingApprovals = [...this.#approvals.values()]
      .slice(0, remainingAttention)
      .map((pending) => compactRuntimeApproval(pending.approval));
    remainingAttention -= pendingApprovals.length;
    const pendingBrowserTakeovers = [...this.#takeovers.values()]
      .slice(0, remainingAttention)
      .map((pending) => structuredClone(pending.request));
    return { attentionComplete, pendingPrompts, pendingApprovals, pendingBrowserTakeovers };
  }

  readonly respondToPrompt = Effect.fn("AttentionRegistry.respondToPrompt")(function* (
    this: AttentionRegistry,
    input: RespondToPromptInput,
    responder?: PromptResponder,
  ) {
    const saved = yield* this.#saveApiKeyAnswer(input, responder);
    const savedItem = yield* this.#saveVaultAnswer(input, responder);
    yield* attentionStep(() => {
      const pending = this.#prompts.get(input.requestId);
      if (saved && pending !== saved.pending) {
        return;
      }
      if (savedItem && pending !== savedItem.pending) {
        return;
      }
      if (!pending) {
        throw new InactiveAttentionRequest(sourceText("error.backend.promptInactive"));
      }
      const edit = pending.uiBlock
        ? n0.uiConfirmPreviewEdit(pending.uiBlock.spec, input.answers)
        : { answers: input.answers };
      if (!edit) {
        throw new Error(sourceText("error.backend.uiBlockAnswerInvalid"));
      }
      const { answers } = edit;
      const questionIds = new Set(pending.questions.map((question) => question.id));
      if (Object.keys(answers).some((id) => !questionIds.has(id))) {
        throw new Error(sourceText("error.backend.promptAnswerMismatch"));
      }
      const uiBlockResponse = pending.uiBlock ? uiBlockAnswer(pending.uiBlock.spec, answers, responder) : null;
      const preview = uiBlockResponse ? edit.preview : undefined;
      this.#routines.markRunningForTurn(n2.getString(pending.params, "turnId"));
      const result = pending.uiBlock?.apiKey
        ? n6.apiKeyPromptResult(pending.uiBlock.blockId, saved?.key ?? null)
        : pending.uiBlock?.vault
          ? n6.vaultPromptResult(pending.uiBlock.blockId, savedItem?.item ?? null)
          : pending.uiBlock?.location
            ? n6.locationPromptResult(pending.uiBlock.blockId, uiBlockResponse)
            : pending.uiBlock
              ? n6.uiBlockPromptResult(
                  uiBlockResponse
                    ? { status: "answered", blockId: pending.uiBlock.blockId, response: uiBlockResponse, preview }
                    : { status: "skipped", blockId: pending.uiBlock.blockId },
                )
              : pending.responseKind === "dynamic-tool"
                ? n6.dynamicPromptResult(pending.questions, answers)
                : pending.responseKind === "mcp-elicitation"
                  ? n6.mcpElicitationResult(pending.params, answers)
                  : {
                      answers: Object.fromEntries(
                        Object.entries(answers).map(([id, values]) => [id, { answers: values }]),
                      ),
                    };
      if (!pending.detached) {
        pending.client.respond(pending.id, result);
      }
      this.#prompts.delete(input.requestId);
      clearTimeout(pending.autoAnswer?.timer);
      clearTimeout(pending.detach?.timer);
      clearTimeout(pending.expireTimer);
      this.#emitInputResolved("prompt", input.requestId, pending.agentId);
      try {
        if (pending.uiBlock) {
          const frozenResponse = pending.uiBlock.vault && !savedItem ? null : uiBlockResponse;
          const state = answeredUiBlockState(
            pending.uiBlock.spec,
            frozenResponse,
            responder,
            pending.autoAnswer?.state,
          );
          if (savedItem) {
            state.outcome = sourceText("status.agent.vaultAdded", {
              name: savedItem.item.name || (pending.uiBlock.spec.title ?? ""),
            }).slice(0, n0.UI_BLOCK_LIMITS.outcome);
          } else if (pending.uiBlock.location && uiBlockResponse) {
            state.outcome = sourceText("status.agent.location.shared").slice(0, n0.UI_BLOCK_LIMITS.outcome);
          } else if (saved && saved.created !== null) {
            state.outcome = sourceText(saved.created ? "status.agent.vaultAdded" : "status.agent.vaultUpdated", {
              name: saved.key.name,
            }).slice(0, n0.UI_BLOCK_LIMITS.outcome);
          }
          this.#resolvePersistedPrompt(
            pending,
            frozenResponse ? n6.promptResolution(pending.questions, answers) : { status: "cancelled" },
            state,
            savedItem?.saved,
            preview,
          );
        } else {
          const resolution = n6.promptResolution(pending.questions, answers);
          this.#resolvePersistedPrompt(pending, resolution);
          this.#showWelcomeAnswer(pending, resolution, responder);
        }
      } catch (error) {
        this.#emitError("prompt_persistence_failed", error, pending.agentId);
      }
      const lateAnswer = !pending.detached
        ? ""
        : pending.uiBlock?.vault
          ? n6.vaultLateAnswerText(pending.uiBlock.spec.title ?? "", savedItem ? savedItem.item.name : null)
          : n6.lateAnswerText(n6.editedPreviewQuestions(pending.questions, pending.uiBlock?.spec, preview), answers);
      if (pending.detached && lateAnswer) {
        this.#sendLateAnswer(pending.agentId, pending.detached, lateAnswer, responder?.sender);
      }
      this.#emitRuntimeSnapshot();
    });
  }).bind(this);

  readonly #saveApiKeyAnswer = Effect.fn("AttentionRegistry.saveApiKeyAnswer")(function* (
    this: AttentionRegistry,
    input: RespondToPromptInput,
    responder: PromptResponder | undefined,
  ) {
    const answer = yield* attentionStep(() => {
      const pending = this.#prompts.get(input.requestId);
      const apiKey = pending?.uiBlock?.apiKey;
      if (!pending?.uiBlock || !apiKey) {
        return null;
      }
      if (pending.saving) {
        throw new Error(sourceText("error.backend.apiKeySaving"));
      }
      const values = uiBlockAnswer(pending.uiBlock.spec, input.answers, responder)?.values;
      const answered = values?.[n6.API_KEY_FIELD_ID];
      const value = typeof answered === "string" ? answered.trim() : "";
      const typed = value !== "" || input.answers[n6.API_KEY_FIELD_ID]?.some((entry) => entry.trim() !== "");
      if (!typed) {
        return null;
      }
      if (value === "") {
        throw new Error(sourceText("error.backend.apiKeyAnswerUnreadable"));
      }
      if (!this.#apiKeys) {
        throw new Error(sourceText("error.backend.apiKeySaveFailed"));
      }
      const toVault = apiKey.vault === true && values?.[n6.API_KEY_SCOPE_FIELD_ID] !== n6.API_KEY_SCOPE_AGENT;
      if (toVault && !this.#vaultItems) {
        throw new Error(sourceText("error.vault.unavailable"));
      }
      pending.saving = true;
      return {
        pending,
        apiKeys: this.#apiKeys,
        vaultItems: toVault ? this.#vaultItems : null,
        name: apiKey.name,
        value,
      };
    });
    if (!answer) {
      return null;
    }
    const { pending, apiKeys, vaultItems, name, value } = answer;
    const save: Effect.Effect<{ key: SavedApiKey; created: boolean | null }, AttentionOperationFailed> = vaultItems
      ? Effect.gen({ self: this }, function* () {
          const saved = yield* vaultItems
            .saveApiKey({ name, key: value }, this.#vaultAgent(pending.agentId), false)
            .pipe(toAttentionOperationFailed);
          yield* apiKeys.remove(pending.agentId, name).pipe(toAttentionOperationFailed);
          const keys = yield* apiKeys.list(pending.agentId).pipe(toAttentionOperationFailed);
          const key = keys.find((entry) => entry.name === name && entry.source === "vault");
          if (!key) {
            return yield* new AttentionOperationFailed({
              cause: new Error(sourceText("error.backend.apiKeySaveFailed")),
            });
          }
          return { key, created: saved.created };
        })
      : apiKeys.save(this.#vaultAgent(pending.agentId), name, value).pipe(
          toAttentionOperationFailed,
          Effect.map((key) => ({ key, created: null })),
        );
    const saved = yield* save.pipe(
      Effect.ensuring(
        Effect.sync(() => {
          pending.saving = false;
        }),
      ),
    );
    return { pending, ...saved };
  });

  readonly #saveVaultAnswer = Effect.fn("AttentionRegistry.saveVaultAnswer")(function* (
    this: AttentionRegistry,
    input: RespondToPromptInput,
    responder: PromptResponder | undefined,
  ) {
    const answer = yield* attentionStep(() => {
      const pending = this.#prompts.get(input.requestId);
      const vault = pending?.uiBlock?.vault;
      if (!pending?.uiBlock || !vault) {
        return null;
      }
      if (pending.saving) {
        throw new Error(sourceText("error.backend.vaultItemSaving"));
      }
      const response = uiBlockAnswer(pending.uiBlock.spec, input.answers, responder);
      const item = response?.values ? enteredVaultItem(vault.kind, response.values) : null;
      if (!item) {
        return null;
      }
      if (!this.#vaultItems) {
        throw new Error(sourceText("error.vault.unavailable"));
      }
      pending.saving = true;
      return { pending, vaultItems: this.#vaultItems, item };
    });
    if (!answer) {
      return null;
    }
    const item = yield* answer.vaultItems.addEntered(answer.item, this.#vaultAgent(answer.pending.agentId)).pipe(
      toAttentionOperationFailed,
      Effect.ensuring(
        Effect.sync(() => {
          answer.pending.saving = false;
        }),
      ),
    );
    const digits = answer.item.kind === "card" ? (answer.item.number ?? "").replace(/\D/gu, "") : "";
    const brand = digits ? cardBrand(digits) : null;
    const saved: n0.UiVaultSavedItem = {
      id: item.id,
      name: item.name,
      ...(brand ? { brand } : {}),
      ...(digits ? { last4: digits.slice(-4) } : {}),
    };
    return { pending: answer.pending, item, saved };
  });

  readonly respondToMediaApproval = Effect.fn("AttentionRegistry.respondToMediaApproval")(function* (
    this: AttentionRegistry,
    input: RespondToMediaApprovalInput,
    responder?: ApprovalResponder,
  ) {
    yield* attentionStep(() => {
      if (!this.pendingMediaApproval(input.agentId, input.requestId)) {
        throw new InactiveAttentionRequest(sourceText("error.backend.approvalInactive"));
      }
    });
    yield* this.respondToApproval({ requestId: input.requestId, decision: "accept" }, responder, input.choice);
  }).bind(this);

  readonly respondToApproval = Effect.fn("AttentionRegistry.respondToApproval")(function* (
    this: AttentionRegistry,
    input: RespondToApprovalInput,
    responder?: ApprovalResponder,
    choice?: MediaApprovalChoice,
  ) {
    const decision = yield* attentionStep(() => {
      this.#sync();
      return callFlowRecord(this.#flow, "approvalRespond", {
        requestId: input.requestId,
        decision: input.decision,
        choiceModel: choice?.model ?? null,
        responderPresent: responder !== undefined,
        responderOwner: responder?.owner === true,
        responderPhone: Boolean(responder?.phone),
      });
    });
    if (decision.kind === "creditsHold" && isString(decision.agentId)) {
      const still = yield* this.respondToCreditsHold(
        {
          agentId: decision.agentId,
          requestId: input.requestId,
          action: input.decision === "accept" ? "continue" : "skip",
        },
        responder,
      );
      if (still) {
        yield* attentionStep(() => {
          throw new ForbiddenAttentionAnswer(sourceText("error.backend.creditsHoldShort"));
        });
      }
      return;
    }
    const pending = yield* attentionStep(() => {
      if (decision.kind === "error" && isString(decision.key)) {
        throw attentionError(decision.key);
      }
      const value = this.#approvals.get(input.requestId);
      if (!value) {
        throw new InactiveAttentionRequest(sourceText("error.backend.approvalInactive"));
      }
      return value;
    });
    this.#routines.markRunningForTurn(n2.getString(pending.params, "turnId"));
    const mutation = pending.hostedSiteMutation;
    if (pending.decide) {
      pending.decide(input.decision, responder, choice);
    } else if (mutation) {
      this.#approvals.delete(input.requestId);
      yield* this.#hostedSites
        .resolveApproval(
          mutation,
          { client: pending.client, id: pending.id, agentId: pending.approval.agentId },
          input.decision,
        )
        .pipe(toAttentionOperationFailed);
    } else {
      if (input.decision === "accept") {
        this.#approvals.delete(input.requestId);
        yield* this.#beforeAccept(pending.client, pending.approval, pending.params);
      }
      pending.client.respond(
        pending.id,
        decision.reply ??
          approvalReply(pending.method, pending.params, input.decision, "The user declined this action."),
      );
    }
    this.#approvals.delete(input.requestId);
    this.#emitInputResolved("approval", input.requestId, pending.approval.agentId);
    this.#emitRuntimeSnapshot();
  }, Effect.uninterruptible).bind(this);

  browserTakeoverBlocks(agentId: string, threadId: string, tabId: string | undefined): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "browserTakeoverBlocks", { agentId, threadId, tabId: tabId ?? null });
  }

  readonly respondToBrowserTakeover = Effect.fn("AttentionRegistry.respondToBrowserTakeover")(
    (input: RespondToBrowserTakeoverInput, fromMember = false) =>
      attentionStep(() => {
        this.#sync();
        const plan = callFlowRecord(this.#flow, "takeoverRespondPlan", {
          requestId: input.requestId,
          decision: input.decision,
          fromMember,
        });
        if (plan.kind === "error" && isString(plan.key)) {
          throw attentionError(plan.key);
        }
        const pending = this.#takeovers.get(input.requestId);
        if (!pending) {
          throw new Error(sourceText("error.backend.takeoverInactive"));
        }
        pending.secret?.cancel();
        this.#routines.markRunningForTurn(pending.request.turnId);
        if (plan.complete === true) {
          pending.personCompleted = true;
          if (plan.markMember === true) {
            pending.memberCompleted = true;
          }
        } else {
          pending.personCancelled = true;
        }
        this.#resolveBrowserTakeover(input.requestId, pending, input.decision);
      }),
  ).bind(this);

  readonly #beginTakeover = Effect.fnUntraced(function* (
    this: AttentionRegistry,
    requestId: n2.RequestId,
    pending: PendingBrowserTakeover,
  ) {
    const tabId = pending.request.tabId;
    const reloaded = yield* this.#browser.beginTakeover(tabId).pipe(toAttentionOperationFailed);
    if (this.#takeovers.get(requestId) !== pending) {
      if (![...this.#takeovers.values()].some((candidate) => candidate.request.tabId === tabId)) {
        this.#browser.endTakeover(tabId);
      }
      return false;
    }
    if (reloaded) {
      pending.pageReloaded = true;
    }
    return true;
  });

  readonly respondToBrowserSecret = Effect.fnUntraced(function* (
    this: AttentionRegistry,
    input: LocalBrowserSecretResponse,
    vaultCode?: string,
  ) {
    const { pending, secret } = yield* attentionStep(() => {
      this.#sync();
      const start = callFlowRecord(this.#flow, "takeoverSecretStart", {
        requestId: input.requestId,
        agentId: input.agentId,
      });
      if (start.kind === "error" && isString(start.key)) {
        throw attentionError(start.key);
      }
      const value = this.#takeovers.get(input.requestId);
      if (!value?.secret) {
        throw new InactiveAttentionRequest(sourceText("error.backend.authRequestInactive"));
      }
      return { pending: value, secret: value.secret };
    });
    if (input.decision === "cancel") {
      secret.cancel();
      pending.personCancelled = true;
      this.#resolveBrowserTakeover(input.requestId, pending, "cancel");
      return;
    }
    if (input.decision === "takeover") {
      secret.cancel();
    } else {
      pending.submitting = true;
      const outcome = yield* secret.submit(input.secret, pending.vaultLoginId !== undefined, vaultCode).pipe(
        Effect.catch((error) =>
          Effect.sync(() => {
            const reason = secureInputFailure(error) ?? "";
            logger.warn("Unable to complete the secure browser input", { reason: reason || "unknown" });
            pending.secureInputFailed = reason;
            return "takeover" as const;
          }),
        ),
        Effect.ensuring(
          Effect.sync(() => {
            pending.submitting = false;
          }),
        ),
      );
      if (this.#takeovers.get(input.requestId) !== pending) {
        return;
      }
      if (outcome === "submitted") {
        const vault = pending.vaultLoginId
          ? `OpenBot filled saved login ${pending.vaultLoginId}; the user did not type it.`
          : input.saveToVault && secret.request.method === "password"
            ? yield* this.#saveTypedPassword(pending, secret.request.origin, input.secret)
            : undefined;
        if (this.#takeovers.get(input.requestId) !== pending) {
          return;
        }
        this.#resolveBrowserTakeover(input.requestId, pending, "complete", vault);
        return;
      }
      if (pending.vaultLoginId !== undefined && this.#routines.runsTurn(pending.request.turnId)) {
        pending.resolve(
          takeoverError("routineFillFailed", {
            vaultLoginId: pending.vaultLoginId ?? null,
            secureInputFailed: pending.secureInputFailed ?? null,
          }),
        );
        this.#resolveBrowserTakeover(input.requestId, pending, "cancel");
        return;
      }
    }
    secret.cancel();
    delete pending.secret;
    delete pending.vaultLoginId;
    delete pending.request.vaultSkip;
    if (input.decision === "submit" && input.saveToVault && secret.request.method === "password") {
      pending.vaultNotSaved = true;
    }
    if (input.decision === "submit" && pending.request.secret) {
      pending.request.secret = { ...pending.request.secret, requiresReload: true };
    } else {
      delete pending.request.secret;
    }
    if (!(yield* this.#beginTakeover(input.requestId, pending))) {
      return;
    }
    this.#emit({ type: "browser-takeover-requested", request: pending.request });
    this.#emitRuntimeSnapshot();
  }, Effect.uninterruptible);

  #answerWithoutAsking(client: AgentClient, request: n2.AppServerRequest, approval: AgentApproval): boolean {
    if (!this.#answersForAgent(approval.agentId) && !this.#confinedWrite(request, approval)) {
      return false;
    }
    const answer = () => client.respond(request.id, approvalReply(request.method, request.params, "accept", ""));
    if (approval.kind !== "file-change") {
      answer();
    } else {
      Effect.runFork(this.#beforeAccept(client, approval, request.params).pipe(Effect.ensuring(Effect.sync(answer))));
    }
    return true;
  }

  #beforeAccept(client: AgentClient, approval: AgentApproval, params: unknown): Effect.Effect<void> {
    if (approval.kind !== "file-change") {
      return Effect.void;
    }
    const paths = [
      n2.getString(params, "grantRoot"),
      ...n2.getArray(params, "confinedWritePaths"),
      ...n2.getArray(params, "filePaths"),
    ].filter(isString);
    if (paths.length === 0) {
      return Effect.void;
    }
    const threadId = n2.getString(params, "threadId") ?? n2.getString(params, "conversationId");
    return this.#beforeFileChangeAccepted(client, threadId, approval.agentId, paths).pipe(
      Effect.catchCause(() => Effect.void),
    );
  }

  #confinedWrite(request: n2.AppServerRequest, approval: AgentApproval): boolean {
    if (approval.kind !== "file-change") {
      return false;
    }
    const paths = n2.getArray(request.params, "confinedWritePaths").filter(isString);
    return this.#confinedWritesAllowed(approval.agentId, paths);
  }

  #answersForAgent(agentId: string): boolean {
    return callFlowBool(this.#flow, "autoApprove", {
      workspaceSandboxed: this.#workspaceSandboxed(agentId),
      policyAllows: n4.shouldAutoApprove(this.#approvalAutomation, { agentId }),
    });
  }

  answerGrantedRequests(): void {
    const report = (agentId: string) => (error: unknown) =>
      Effect.sync(() => this.#emitError("auto_approval_failed", error, agentId));
    for (const pending of [...this.#approvals.values()]) {
      const agentId = pending.approval.agentId;
      if (pending.alwaysAsk || !this.#answersForAgent(agentId)) {
        continue;
      }
      Effect.runFork(
        this.respondToApproval({ requestId: pending.id, decision: "accept" }).pipe(
          Effect.catch(report(agentId)),
          Effect.catchDefect(report(agentId)),
        ),
      );
    }
    for (const pending of [...this.#prompts.values()]) {
      if (pending.responseKind !== "mcp-elicitation") {
        continue;
      }
      if (!this.#answersMcpToolConsent(pending.params, pending.agentId)) {
        continue;
      }
      Effect.runFork(
        this.respondToPrompt({ requestId: pending.id, answers: n6.MCP_TOOL_CONSENT_ALLOW_ONCE }).pipe(
          Effect.catch(report(pending.agentId)),
          Effect.catchDefect(report(pending.agentId)),
        ),
      );
    }
  }

  #holdApproval(pending: Omit<PendingApproval, "executionThreadId">): PendingApproval {
    const executionThreadId = pending.approval.threadId;
    const approval = {
      ...pending.approval,
      threadId: this.#approvalChatThread(pending.approval.agentId, executionThreadId),
    };
    const held = { ...pending, approval, executionThreadId };
    this.#approvals.set(pending.id, held);
    this.#routines.markNeedsAttention(approval.turnId);
    this.#emit({ type: "approval", approval });
    return held;
  }

  approvalExecutionThreadId(requestId: n2.RequestId): string | undefined {
    return this.#approvals.get(requestId)?.executionThreadId;
  }

  surfaceApproval(client: AgentClient, request: n2.AppServerRequest, kind: AgentApprovalKind): void {
    const threadId = n2.getString(request.params, "threadId");
    const turnId = n2.getString(request.params, "turnId") ?? (kind === "file-change" ? String(request.id) : null);
    const agentId = threadId ? this.#conversation.agentForThread(threadId) : undefined;
    if (!threadId || !turnId || !agentId) {
      this.#respondToMalformedApproval(client, request);
      return;
    }
    const approval: AgentApproval = {
      requestId: request.id,
      agentId,
      threadId: this.#conversation.publicThreadId(agentId, threadId),
      turnId,
      kind,
      command: n6.commandText(request.params),
      cwd: n2.getString(request.params, "cwd"),
      reason: n2.getString(request.params, "reason"),
      grantRoot: n2.getString(request.params, "grantRoot"),
      permissions: kind === "permissions" ? n6.approvalPermissions(request.params) : null,
    };
    if (this.#answerWithoutAsking(client, request, approval)) {
      return;
    }
    this.#holdApproval({ client, id: request.id, method: request.method, params: request.params, approval });
  }

  readonly awaitToolApproval = Effect.fn("AttentionRegistry.awaitToolApproval")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    approval: AgentApproval,
    options: { readonly alwaysAsk?: boolean; readonly ownerOnly?: boolean; readonly callAgain?: boolean } = {},
  ) {
    return (yield* this.#awaitToolAnswer(client, request, approval, options)).decision;
  }).bind(this);

  lateNoteSender(agentId: string, publicThreadId: string): ((text: string) => void) | null {
    const target = this.#lateAnswerTarget(agentId, publicThreadId);
    return target ? (text) => this.#sendLateAnswer(agentId, target, text, undefined) : null;
  }

  readonly awaitMediaApproval = Effect.fn("AttentionRegistry.awaitMediaApproval")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    approval: AgentApproval,
    media: MediaApprovalOffer,
  ) {
    const answer = yield* this.#awaitToolAnswer(client, request, approval, { alwaysAsk: true, media });
    const choice = "choice" in answer ? answer.choice : undefined;
    const via = "via" in answer && answer.via ? answer.via : "local";
    return { decision: answer.decision, via, ...(choice ? { choice } : {}) } satisfies MediaApprovalAnswer;
  }).bind(this);

  readonly awaitCreditsHold = Effect.fn("AttentionRegistry.awaitCreditsHold")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    approval: AgentApproval,
    hold: { call: CreditsHoldCall; balance: number | null; wallet: CreditsHoldWallet },
  ) {
    if (request.signal?.aborted) {
      return { action: "skip" } satisfies CreditsHoldAnswer;
    }
    const answer = Deferred.makeUnsafe<CreditsHoldAnswer>();
    const settle = (value: CreditsHoldAnswer) => Deferred.doneUnsafe(answer, Effect.succeed(value));
    this.#holdApproval({
      client,
      id: request.id,
      method: TOOL_APPROVAL_METHOD,
      params: request.params,
      approval,
      decide: (decision, responder) =>
        settle(
          decision === "cancel"
            ? { action: "skip", stopped: true }
            : { action: decision === "accept" ? "continue" : "skip", via: answerVia(responder) },
        ),
      creditsHold: { ...hold, answer: settle },
      alwaysAsk: true,
    });
    return yield* Deferred.await(answer);
  }).bind(this);

  readonly awaitPhoneFeedbackApproval = Effect.fn("AttentionRegistry.awaitPhoneFeedbackApproval")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    approval: AgentApproval,
  ) {
    return yield* this.#awaitToolAnswer(client, request, approval, {
      ownerOnly: true,
      needsPhone: true,
      callAgain: true,
    });
  }).bind(this);

  readonly #awaitToolAnswer = Effect.fn("AttentionRegistry.awaitToolAnswer")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    approval: AgentApproval,
    options: {
      readonly alwaysAsk?: boolean;
      readonly ownerOnly?: boolean;
      readonly needsPhone?: boolean;
      readonly media?: MediaApprovalOffer;
      readonly callAgain?: boolean;
    },
  ) {
    if (request.signal?.aborted) {
      return { decision: "cancel" } as const;
    }
    const alwaysAsk = options.alwaysAsk || options.ownerOnly;
    if (!alwaysAsk && this.#answersForAgent(approval.agentId)) {
      return { decision: "accept" } as const;
    }
    const call = options.ownerOnly && options.callAgain ? ownerCardCall(approval, request) : null;
    if (call) {
      const held = callFlow(this.#flow, "takeHeldOwnerAnswer", { key: call.key });
      if (isDynamicRecord(held)) {
        return asToolAnswer(held, "cancel");
      }
    }
    const answer = Deferred.makeUnsafe<ToolAnswer>();
    const decide: PendingApproval["decide"] = (decision, responder, choice) =>
      Deferred.doneUnsafe(answer, Effect.succeed(toolAnswer(decision, responder, choice)));
    const ownerCall = call ? { ...call, providerRequestId: request.id } : undefined;
    const waiting = call
      ? [...this.#approvals.values()].find(
          (pending) => pending.ownerCall?.waiting && pending.ownerCall.key === call.key,
        )
      : undefined;
    if (call && !waiting) {
      this.#closeReplacedOwnerCards(call.scope);
    }
    const pending = waiting
      ? Object.assign(waiting, { client, decide, ownerCall })
      : this.#holdApproval({
          client,
          id: request.id,
          method: TOOL_APPROVAL_METHOD,
          params: request.params,
          approval,
          decide,
          ...(options.media ? { media: options.media } : {}),
          ...(alwaysAsk ? { alwaysAsk: true } : {}),
          ...(options.ownerOnly ? { ownerOnly: true } : {}),
          ...(options.needsPhone ? { needsPhone: true } : {}),
          ...(ownerCall ? { ownerCall } : {}),
        });
    const handOver =
      ownerCall && request.answerBeforeMs !== undefined
        ? setTimeout(() => this.#handOverOwnerCard(pending, request.id), request.answerBeforeMs)
        : undefined;
    return yield* Deferred.await(answer).pipe(Effect.ensuring(Effect.sync(() => clearTimeout(handOver))));
  }).bind(this);

  #handOverOwnerCard(pending: PendingApproval, requestId: n2.RequestId): void {
    const call = pending.ownerCall;
    if (!call || call.waiting || call.providerRequestId !== requestId || this.#approvals.get(pending.id) !== pending) {
      return;
    }
    const answerCall = pending.decide;
    call.waiting = true;
    pending.decide = (decision, responder, choice) => {
      callFlow(this.#flow, "setHeldOwnerAnswer", {
        key: call.key,
        answer: toolAnswer(decision, responder, choice),
      });
    };
    callFlow(this.#flow, "addHandedOverCall", { requestId });
    answerCall?.("cancel");
  }

  #closeReplacedOwnerCards(scope: string): void {
    let closed = false;
    for (const pending of [...this.#approvals.values()]) {
      if (!pending.ownerCall?.waiting || pending.ownerCall.scope !== scope) {
        continue;
      }
      this.#approvals.delete(pending.id);
      this.#cancelApproval(pending);
      callFlow(this.#flow, "deleteHeldOwnerAnswer", { key: pending.ownerCall.key });
      closed = true;
    }
    if (closed) {
      this.#emitRuntimeSnapshot();
    }
  }

  takeOwnerCardHandOver(requestId: n2.RequestId): boolean {
    return callFlowBool(this.#flow, "takeHandedOverCall", { requestId });
  }

  readonly surfaceHostedSiteApproval = Effect.fn("AttentionRegistry.surfaceHostedSiteApproval")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    params: n2.DynamicToolCallParams,
    tool: HostedSiteMutationTool,
  ) {
    const prepared = yield* this.#hostedSites
      .prepareApproval(client, request, params, tool)
      .pipe(toAttentionOperationFailed);
    if (!prepared || request.signal?.aborted) {
      return;
    }
    if (this.#answersForAgent(prepared.approval.agentId)) {
      yield* this.#hostedSites
        .resolveApproval(prepared.mutation, { client, id: request.id, agentId: prepared.approval.agentId }, "accept")
        .pipe(toAttentionOperationFailed);
      return;
    }
    this.#holdApproval({
      client,
      id: request.id,
      method: n5.HOSTED_SITE_APPROVAL_METHOD,
      params,
      approval: prepared.approval,
      hostedSiteMutation: prepared.mutation,
    });
  }, Effect.uninterruptible).bind(this);

  surfaceLegacyApproval(client: AgentClient, request: n2.AppServerRequest): void {
    const threadId = n2.getString(request.params, "conversationId");
    const agentId = threadId ? this.#conversation.agentForThread(threadId) : undefined;
    if (!threadId || !agentId) {
      this.#respondToMalformedApproval(client, request);
      return;
    }
    const kind: AgentApprovalKind = request.method === "execCommandApproval" ? "command" : "file-change";
    const approval: AgentApproval = {
      requestId: request.id,
      agentId,
      threadId: this.#conversation.publicThreadId(agentId, threadId),
      turnId: n2.getString(request.params, "turnId") ?? String(request.id),
      kind,
      command: n6.commandText(request.params),
      cwd: n2.getString(request.params, "cwd"),
      reason: n2.getString(request.params, "reason"),
      grantRoot: n2.getString(request.params, "grantRoot"),
      permissions: null,
    };
    if (this.#answerWithoutAsking(client, request, approval)) {
      return;
    }
    this.#holdApproval({ client, id: request.id, method: request.method, params: request.params, approval });
  }

  readonly surfaceBrowserTakeover = Effect.fn("AttentionRegistry.surfaceBrowserTakeover")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
  ) {
    if (!isDynamicToolCall(request.params)) {
      return n6.browserTakeoverError();
    }
    const params = request.params;
    const { threadId, turnId } = params;
    const agentId = this.#conversation.agentForThread(threadId);
    const publicThreadId = agentId ? this.#conversation.publicThreadId(agentId, threadId) : null;
    if (!agentId || !turnId || !publicThreadId) {
      return n6.browserTakeoverError();
    }
    const args = repairBrowserToolInput(params.tool, params.arguments).value;
    const tabId = n2.getString(args, "tabId");
    if (!tabId) {
      return takeoverError("takeoverTabIdMissing");
    }
    const tab = this.#browser.listTabs().find((candidate) => candidate.id === tabId);
    if (!tab || (tab.ownerAgentId !== agentId && tab.ownerThreadId !== publicThreadId)) {
      return n6.browserTakeoverError(sourceText("error.backend.browserTabNotFound"));
    }
    if (!this.#browser.toolCanUseTab({ ...params, threadId: publicThreadId, ownerAgentId: agentId }, tabId)) {
      return takeoverError("takeoverOtherChat");
    }
    const reason = n2.getString(args, "reason");
    this.#sync();
    const plan = logic<
      | { kind: "result"; result: n2.DynamicToolResult }
      | { kind: "code"; code: string }
      | { kind: "releasedSameTurn" }
      | { kind: "resume"; resume: "released" | "detached"; waitingKey: n2.RequestId; subagent?: boolean }
      | { kind: "create"; randomRequestId: boolean; reason: "sign-in-blocked" | "" }
    >("takeoverStart", {
      flow: this.#flow,
      tabId,
      rawThreadId: threadId,
      publicThreadId,
      turnId,
      tool: params.tool,
      subagent: request.subagent === true,
      messagingRequest: params.tool === "request_takeover" && this.#messagingRequestTurn(agentId, turnId),
      tabHttpSignIn: Boolean(tab.httpSignIn),
      reason: reason ?? null,
    });
    if (plan.kind === "result") {
      return plan.result;
    }
    if (plan.kind === "releasedSameTurn") {
      return n6.browserTakeoverReleasedResult(params.tool, tabId);
    }
    if (plan.kind === "code") {
      return takeoverError(plan.code);
    }
    if (plan.kind === "resume") {
      const pending = this.#takeovers.get(plan.waitingKey);
      if (pending) {
        const call = takeoverCall();
        pending.client = client;
        pending.providerRequestId = request.id;
        pending.resolve = call.resolve;
        if (plan.resume === "released") {
          delete pending.released;
          pending.params = params;
          pending.request.turnId = turnId;
          pending.releaseAt = Date.now() + this.#userAnswerLimitMs;
          if (plan.subagent === true) {
            pending.subagent = true;
          } else {
            delete pending.subagent;
          }
          this.#routines.markNeedsAttention(turnId);
          this.#emitRuntimeSnapshot();
        } else {
          delete pending.detached;
        }
        return yield* this.#awaitBrowserTakeover(plan.waitingKey, pending, request, call.completion, Effect.void);
      }
    }
    const requestId = plan.kind === "create" && plan.randomRequestId ? randomUUID() : request.id;
    const takeover: BrowserTakeoverRequest = {
      requestId,
      agentId,
      threadId: publicThreadId,
      turnId,
      tabId,
      ...(plan.kind === "create" && plan.reason ? { reason: plan.reason } : {}),
    };
    const call = takeoverCall();
    const pending: PendingBrowserTakeover = {
      client,
      providerRequestId: request.id,
      params,
      request: takeover,
      resolve: call.resolve,
      releaseAt: Date.now() + this.#userAnswerLimitMs,
      ...(request.subagent ? { subagent: true as const } : {}),
    };
    this.#takeovers.set(requestId, pending);
    const show = Effect.gen({ self: this }, function* () {
      const prepare = Effect.gen({ self: this }, function* () {
        if (params.tool === "submit_secret") {
          const prepareSecret = this.#browser.prepareSecret?.bind(this.#browser);
          if (!prepareSecret) {
            return yield* new AttentionOperationFailed({
              cause: new Error(sourceText("error.backend.secureAuthUnavailable")),
            });
          }
          const secret = yield* prepareSecret({ ...params, threadId: publicThreadId, ownerAgentId: agentId }).pipe(
            toAttentionOperationFailed,
          );
          if (this.#takeovers.get(requestId) !== pending) {
            secret.cancel();
            return;
          }
          pending.secret = secret;
          if (n1.websiteUrl(secret.request.origin)?.protocol !== "http:") {
            pending.request.secret = secret.request;
          }
        } else {
          yield* this.#beginTakeover(requestId, pending);
        }
      });
      const prepared = yield* Effect.result(prepare);
      if (Result.isSuccess(prepared)) {
        if (
          this.#takeovers.get(requestId) === pending &&
          !(yield* this.#fillFromVault(requestId, pending)) &&
          this.#takeovers.get(requestId) === pending
        ) {
          const failure = logic<{ code: string; vaultSkipped: boolean }>("takeoverPostPrepare", {
            messagingRequest: this.#messagingRequestTurn(agentId, turnId),
            hasLoginId: Boolean(n2.getString(args, "loginId")),
            routineRunsTurn: this.#routines.runsTurn(turnId),
            withCode: pending.secret?.withCode === true,
            secretHttp: Boolean(pending.secret && n1.websiteUrl(pending.secret.request.origin)?.protocol === "http:"),
            vaultSkipAgentScript: pending.request.vaultSkip === "agent-script",
          });
          if (failure.code) {
            pending.resolve(
              takeoverError(failure.code, failure.vaultSkipped ? { vaultSkipped: pending.vaultSkipped ?? null } : {}),
            );
            this.#resolveBrowserTakeover(requestId, pending, "cancel");
          } else {
            this.#routines.markNeedsAttention(turnId);
            this.#emit({ type: "browser-takeover-requested", request: takeover });
          }
        }
      } else {
        const error = prepared.failure.cause;
        logger.warn("Unable to prepare browser takeover", { tool: params.tool, error: toLogValue(error) });
        if (this.#takeovers.get(requestId) === pending) {
          this.#takeovers.delete(requestId);
          pending.resolve(
            params.tool === "submit_secret" && error instanceof Error
              ? n6.browserTakeoverError(error.message)
              : n6.browserTakeoverError(),
          );
          this.#emitRuntimeSnapshot();
        }
      }
    });
    return yield* this.#awaitBrowserTakeover(requestId, pending, request, call.completion, show);
  }).bind(this);

  #awaitBrowserTakeover<E, R>(
    requestId: n2.RequestId,
    pending: PendingBrowserTakeover,
    request: n2.AppServerRequest,
    completion: Deferred.Deferred<n2.DynamicToolResult>,
    show: Effect.Effect<void, E, R>,
  ): Effect.Effect<n2.DynamicToolResult, E, R> {
    const schedule = callFlowRecord(this.#flow, "takeoverWaitSchedule", {
      releaseAt: pending.releaseAt,
      nowMs: Date.now(),
      answerBeforeMs: request.answerBeforeMs ?? null,
    });
    const detachMs = typeof schedule.detachMs === "number" ? schedule.detachMs : undefined;
    const releaseMs = typeof schedule.releaseMs === "number" ? schedule.releaseMs : 0;
    const detach =
      detachMs === undefined ? undefined : setTimeout(() => this.#detachBrowserTakeover(requestId, pending), detachMs);
    const release = setTimeout(() => this.#releaseBrowserTakeover(requestId, pending), releaseMs);
    return show.pipe(
      Effect.andThen(Deferred.await(completion)),
      Effect.ensuring(
        Effect.sync(() => {
          clearTimeout(detach);
          clearTimeout(release);
          if (this.#takeovers.get(requestId) === pending && !pending.detached && !pending.released) {
            this.#resolveBrowserTakeover(requestId, pending, "cancel");
          }
        }),
      ),
    );
  }

  #releaseBrowserTakeover(requestId: n2.RequestId, pending: PendingBrowserTakeover): void {
    if (this.#takeovers.get(requestId) !== pending || pending.detached || pending.released) {
      return;
    }
    const answerCall = pending.resolve;
    const target = this.#lateAnswerTarget(pending.request.agentId, pending.request.threadId);
    if (!target) {
      pending.resolve = () => answerCall(n6.browserTakeoverExpiredResult());
      this.#resolveBrowserTakeover(requestId, pending, "cancel");
      return;
    }
    pending.released = target;
    pending.resolve = () => undefined;
    this.#routines.markRunningForTurn(pending.request.turnId);
    this.#emitRuntimeSnapshot();
    answerCall(n6.browserTakeoverReleasedResult(pending.params.tool, pending.request.tabId));
  }

  #detachBrowserTakeover(requestId: n2.RequestId, pending: PendingBrowserTakeover): void {
    if (this.#takeovers.get(requestId) !== pending || pending.detached || pending.released) {
      return;
    }
    const answerCall = pending.resolve;
    const { threadId, turnId, tool } = pending.params;
    const { tabId } = pending.request;
    let held = false;
    pending.detached = true;
    pending.resolve = (result) => {
      if (held) {
        return;
      }
      held = true;
      callFlow(this.#flow, "setHeldTakeover", { tabId, threadId, turnId, result });
    };
    answerCall(n6.browserTakeoverWaitingResult(tool, tabId));
  }

  readonly listVaultItems = Effect.fn("AttentionRegistry.listVaultItems")(function* (
    this: AttentionRegistry,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("list_vault_items", params.arguments));
    if (call.tool !== "list_vault_items") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid Vault list request.") });
    }
    const agentId = params.ownerAgentId;
    if (this.#vaultItems && !this.#vaultItems.ready()) {
      return n6.browserTakeoverError(`${n3.vaultClosedText(this.#vaultItems.status())} Or use request_takeover.`);
    }
    const listed = yield* Effect.result(
      attentionStep(() => (agentId ? (this.#vaultItems?.listForAgent(agentId) ?? null) : null)),
    );
    if (Result.isFailure(listed)) {
      logger.warn("Unable to list the Vault items", { error: toLogValue(listed.failure.cause) });
      return takeoverError("vaultReadFailed");
    }
    return resultNative({
      kind: "toolText",
      text: attentionText("vaultItemsAnswer", { result: listed.success ?? null }),
      success: true,
    });
  }).bind(this);

  cardVault(
    client: AgentClient,
    request: n2.AppServerRequest,
    params: n2.DynamicToolCallParams,
  ): BrowserCardVault | undefined {
    const vault = this.#vaultItems;
    const agentId = params.ownerAgentId;
    if (!vault || !agentId) {
      return undefined;
    }
    return {
      secret: (cardId) => vault.cardSecret(cardId, agentId),
      approved: (cardId, page, frames) => vault.cardFillApproved(cardId, page, frames),
      approve: (cardId, page, frames) =>
        Effect.gen({ self: this }, function* () {
          const card = vault.listForAgent(agentId).cards.find(({ id }) => id === cardId);
          if (!card) {
            return false;
          }
          const others = frames.filter((frame) => frame !== page);
          const reason = [
            sourceText("status.agent.vaultCardFill", { card: card.label || `•••• ${card.last4}`, site: page }),
            ...(others.length > 0
              ? [sourceText("status.agent.vaultCardFillFrames", { origins: others.join(", ") })]
              : []),
          ].join(" ");
          const decision = yield* this.awaitToolApproval(
            client,
            request,
            approval(request.id, agentId, params.threadId, params.turnId, reason),
            { ownerOnly: true },
          );
          if (decision !== "accept") {
            return false;
          }
          yield* vault.approveCardFill(cardId, page, frames).pipe(Effect.mapError(browserFailure));
          return true;
        }),
    };
  }

  readonly requestLinkPayment = Effect.fn("AttentionRegistry.requestLinkPayment")(function* (
    this: AttentionRegistry,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("request_link_payment", params.arguments));
    if (call.tool !== "request_link_payment") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid Link payment request.") });
    }
    const wallet = this.#linkWallet;
    if (!wallet?.connected()) {
      return takeoverError("linkUnavailable");
    }
    const answer = yield* Effect.result(wallet.requestPayment(call.args));
    if (Result.isFailure(answer)) {
      return textError("linkPaymentMessage", { code: "failed", message: answer.failure.message });
    }
    const result = answer.success;
    const next = attentionText("linkPaymentNext", { approved: result.status === "approved" });
    return resultNative({
      kind: "toolText",
      text: JSON.stringify({ ...result, next }),
      success: result.status === "approved",
    });
  }).bind(this);

  readonly requestNearPayment = Effect.fn("AttentionRegistry.requestNearPayment")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("request_near_payment", params.arguments));
    if (call.tool !== "request_near_payment") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid NEAR payment request.") });
    }
    const wallet = this.#nearWallet;
    const agentId = params.ownerAgentId;
    if (!wallet?.ready() || !agentId) {
      return takeoverError("nearUnavailable");
    }
    if (this.#messagingThread(params.threadId) || this.#messagingRequestTurn(agentId, params.turnId)) {
      return textError("nearPaymentMessage", { code: "messaging" });
    }
    const requestId = String(request.id);
    const plan = yield* Effect.result(wallet.prepare({ agentId, threadId: params.threadId, requestId, ...call.args }));
    if (Result.isFailure(plan)) {
      return textError("nearPaymentMessage", { code: "refused", message: plan.failure.message });
    }
    const record = (state: ConversationNearPayment["state"], transactionHash: string | null, detail: string | null) =>
      this.#recordNearPayment(agentId, params.threadId, params.turnId, requestId, {
        domain: call.args.domain,
        amount: plan.success.amount.slice(0, NEAR_WALLET_LIMITS.amount),
        symbol: plan.success.symbol.slice(0, NEAR_WALLET_LIMITS.asset),
        reason: call.args.reason.slice(0, NEAR_WALLET_LIMITS.reason),
        state,
        automatic: plan.success.kind === "auto",
        transactionHash,
        detail: detail === null ? null : detail.slice(0, NEAR_WALLET_LIMITS.paymentDetail),
      });
    if (plan.success.kind === "ask") {
      const decision = yield* this.awaitToolApproval(
        client,
        request,
        approval(
          request.id,
          agentId,
          params.threadId,
          params.turnId,
          sourceText("status.agent.nearPayment", {
            amount: plan.success.amount,
            symbol: plan.success.symbol,
            recipient: call.args.recipient,
            domain: call.args.domain,
            reason: call.args.reason,
          }),
        ),
        { ownerOnly: true },
      ).pipe(Effect.onInterrupt(() => Effect.sync(() => wallet.drop(requestId))));
      if (decision !== "accept") {
        wallet.drop(requestId);
        record("rejected", null, null);
        return textError("nearPaymentMessage", { code: "declined" });
      }
    }
    record("sending", null, null);
    const paid = yield* Effect.result(wallet.pay(requestId)).pipe(
      Effect.onInterrupt(() =>
        Effect.sync(() => record("uncertain", null, sourceText("error.connector.nearUncertain"))),
      ),
    );
    if (Result.isFailure(paid)) {
      record("failed", null, paid.failure.message);
      return textError("nearPaymentMessage", { code: "failed", message: paid.failure.message });
    }
    const result = paid.success;
    record(NEAR_PAYMENT_RESULT_STATE[result.status], result.transactionHash, result.detail);
    const next = attentionText("nearPaymentNext", {
      status: result.status,
      hasTransactionHash: Boolean(result.transactionHash),
    });
    return resultNative({
      kind: "toolText",
      text: JSON.stringify({ ...result, next }),
      success: result.status === "paid",
    });
  }).bind(this);

  readonly linkCardVault = Effect.fn("AttentionRegistry.linkCardVault")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    params: n2.DynamicToolCallParams,
  ): Effect.fn.Return<BrowserCardVault | n2.DynamicToolResult | null> {
    if (params.tool !== "fill_card") {
      return null;
    }
    const call = yield* Effect.result(attentionStep(() => parseBrowserToolCall("fill_card", params.arguments)));
    if (Result.isFailure(call) || call.success.tool !== "fill_card") {
      return null;
    }
    const cardId = call.success.args.cardId;
    if (!cardId.startsWith(LINK_CARD_ID_PREFIX)) {
      return null;
    }
    const wallet = this.#linkWallet;
    const agentId = params.ownerAgentId;
    if (!wallet?.connected() || !agentId) {
      return takeoverError("linkUnavailable");
    }
    const read = yield* Effect.result(wallet.card(cardId));
    if (Result.isFailure(read)) {
      return textError("linkPaymentMessage", { code: "cardFailed", message: read.failure.message });
    }
    const card = read.success;
    if (!card) {
      return textError("linkPaymentMessage", { code: "cardMissing" });
    }
    const merchant = httpsHost(card.merchantUrl);
    const onMerchant = (address: string) => merchant !== null && sameSite(address, merchant);
    const approvedFrames = new Map<string, Set<string>>();
    return {
      secret: (id) => (id === cardId ? card.secret : null),
      approved: (id, page, frames) =>
        id === cardId &&
        [page, ...frames].every((frame) => onMerchant(frame) || approvedFrames.get(page)?.has(frame) === true),
      approve: (id, page, frames) =>
        Effect.gen({ self: this }, function* () {
          if (id !== cardId) {
            return false;
          }
          const others = frames.filter((frame) => frame !== page && !onMerchant(frame));
          const decision = yield* this.awaitToolApproval(
            client,
            request,
            approval(
              request.id,
              agentId,
              params.threadId,
              params.turnId,
              [
                sourceText("status.agent.linkCardFill", {
                  card: `•••• ${card.secret.number.slice(-4)}`,
                  site: page,
                  merchant: card.merchantUrl || "?",
                }),
                ...(others.length > 0
                  ? [sourceText("status.agent.vaultCardFillFrames", { origins: others.join(", ") })]
                  : []),
              ].join(" "),
            ),
            { ownerOnly: true },
          );
          if (decision !== "accept") {
            return false;
          }
          approvedFrames.set(page, new Set([...(approvedFrames.get(page) ?? []), page, ...frames]));
          return true;
        }),
    } satisfies BrowserCardVault;
  }).bind(this);

  readonly saveVaultItem = Effect.fn("AttentionRegistry.saveVaultItem")(function* (
    this: AttentionRegistry,
    params: n2.DynamicToolCallParams,
    requestedByPerson: () => boolean,
  ) {
    const raw = decodePasswordArgument(params.arguments);
    if (Option.isSome(raw)) {
      registerSecretValue(raw.value.password);
    }
    const rawKey = decodeTwoStepKeyArgument(params.arguments);
    if (Option.isSome(rawKey) && rawKey.value.twoStepKey) {
      registerSecretValue(rawKey.value.twoStepKey);
      const secret = twoStepKeySecret(rawKey.value.twoStepKey);
      if (secret) {
        registerSecretValue(secret);
      }
    }
    const call = yield* attentionStep(() => parseBrowserToolCall("save_vault_item", params.arguments));
    if (call.tool !== "save_vault_item") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid Vault save request.") });
    }
    if (call.args.password !== undefined) {
      if (this.#messagingThread(params.threadId)) {
        return takeoverError("vaultPasswordExternalRefused");
      }
      if (!requestedByPerson()) {
        return takeoverError("vaultPasswordPersonOnly");
      }
    }
    if (call.args.twoStepKey !== undefined && !requestedByPerson()) {
      return takeoverError("vaultPasswordPersonOnly");
    }
    const vault = this.#vaultItems;
    const agentId = params.ownerAgentId;
    if (!vault || !agentId) {
      return takeoverError("vaultUnavailable");
    }
    if (!vault.ready()) {
      return n6.browserTakeoverError(n3.vaultClosedText(vault.status()));
    }
    const change = vaultChange(call.args);
    if (typeof change === "string") {
      return n6.browserTakeoverError(change);
    }
    const agent = this.#vaultAgent(agentId);
    const saved = yield* Effect.result(
      change.kind === "newLogin" ? vault.saveLogin(change.login, agent) : vault.save(change, agent),
    );
    if (Result.isFailure(saved)) {
      return vaultFailure("save", saved.failure);
    }
    let keySaved = false;
    if (change.kind === "newLogin" && change.twoStepKey !== undefined) {
      const keyed = yield* Effect.result(
        vault.save({ kind: "login", id: saved.success.id, twoStepKey: change.twoStepKey }, agent),
      );
      if (Result.isFailure(keyed)) {
        return vaultFailure("save", keyed.failure);
      }
      keySaved = true;
    }
    const { created, id, kind, name } = saved.success;
    const item = { id, kind, name };
    if ("changed" in saved.success && !saved.success.changed && !keySaved) {
      return vaultResult({ status: "unchanged", ...item });
    }
    this.#noteVaultChange(
      agentId,
      params.threadId,
      params.turnId,
      sourceText(created ? "status.agent.vaultAdded" : "status.agent.vaultUpdated", { name: item.name }),
    );
    return vaultResult({ status: created ? "added" : "updated", ...item });
  }).bind(this);

  readonly requestVaultItem = Effect.fn("AttentionRegistry.requestVaultItem")(function* (
    this: AttentionRegistry,
    client: AgentClient,
    request: n2.AppServerRequest,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("request_vault_item", params.arguments));
    if (call.tool !== "request_vault_item") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid Vault request.") });
    }
    if (!this.#vaultItems?.ready()) {
      return n6.browserTakeoverError(n3.vaultClosedText(this.#vaultItems?.status()));
    }
    if (this.#messagingThread(params.threadId)) {
      return takeoverError("requestVaultExternal");
    }
    const spec = n6.vaultRequestFormSpec(call.args);
    if (typeof spec === "string") {
      return n6.browserTakeoverError(spec);
    }
    this.surfaceUiBlock(client, request, { blockId: randomUUID(), spec, vault: { kind: call.args.kind } });
    return null;
  }).bind(this);

  readonly deleteVaultItem = Effect.fn("AttentionRegistry.deleteVaultItem")(function* (
    this: AttentionRegistry,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("delete_vault_item", params.arguments));
    if (call.tool !== "delete_vault_item") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid Vault delete request.") });
    }
    const vault = this.#vaultItems;
    const agentId = params.ownerAgentId;
    if (!vault || !agentId) {
      return takeoverError("vaultUnavailable");
    }
    if (!vault.ready()) {
      return n6.browserTakeoverError(n3.vaultClosedText(vault.status()));
    }
    const deleted = yield* Effect.result(vault.delete(call.args.id, agentId));
    if (Result.isFailure(deleted)) {
      return vaultFailure("delete", deleted.failure);
    }
    if (deleted.success === null) {
      return takeoverError("deleteItemMissing");
    }
    this.#noteVaultChange(
      agentId,
      params.threadId,
      params.turnId,
      sourceText("status.agent.vaultDeleted", { name: deleted.success.name }),
    );
    return vaultResult({ status: "deleted", ...deleted.success });
  }).bind(this);

  readonly #saveTypedPassword = Effect.fn("AttentionRegistry.saveTypedPassword")(function* (
    this: AttentionRegistry,
    pending: PendingBrowserTakeover,
    origin: string,
    password: string,
  ) {
    const vault = this.#vaultItems;
    if (!vault) {
      return "The password was not saved: no Vault is available.";
    }
    const { agentId, threadId, turnId } = pending.request;
    const call = yield* Effect.result(
      attentionStep(() => parseBrowserToolCall("submit_secret", pending.params.arguments)),
    );
    const args = Result.isSuccess(call) && call.success.tool === "submit_secret" ? call.success.args : undefined;
    const loginId = args?.loginId;
    const chosen =
      loginId && this.#passwordVault
        ? yield* this.#passwordVault.loginsFor(origin, agentId).pipe(
            Effect.catch((error) => Effect.succeed(error.logins)),
            Effect.map((logins) => logins?.find((login) => login.id === loginId)),
          )
        : undefined;
    const username = chosen?.username ?? args?.username;
    const saved = yield* Effect.result(
      vault.saveLogin({ origin, username: username ?? "", password }, this.#vaultAgent(agentId)),
    );
    if (Result.isFailure(saved)) {
      logger.warn("Unable to save the typed password in the Vault", { error: toLogValue(saved.failure.cause) });
      return "The password was not saved in the Vault.";
    }
    const { id, name, created, changed } = saved.success;
    if (changed) {
      this.#noteVaultChange(
        agentId,
        threadId,
        turnId,
        sourceText(created ? "status.agent.vaultAdded" : "status.agent.vaultUpdated", { name }),
      );
    }
    return `The user saved this password in the Vault as login ${id} (${name}).`;
  }).bind(this);

  readonly listVaultLogins = Effect.fn("AttentionRegistry.listVaultLogins")(function* (
    this: AttentionRegistry,
    params: n2.DynamicToolCallParams,
  ) {
    const call = yield* attentionStep(() => parseBrowserToolCall("list_logins", params.arguments));
    if (call.tool !== "list_logins") {
      return yield* new AttentionOperationFailed({ cause: new Error("Invalid login list request.") });
    }
    const { tabId } = call.args;
    const tab = this.#browser.listTabs().find((candidate) => candidate.id === tabId);
    if (!tab || tab.ownerAgentId !== params.ownerAgentId || !this.#browser.toolCanUseTab(params, tabId)) {
      return n6.browserTakeoverError(sourceText("error.backend.browserTabNotFound"));
    }
    const listed = yield* Effect.result(
      this.#passwordVault
        ? this.#passwordVault.loginsFor(tab.url, tab.ownerAgentId ?? undefined)
        : Effect.succeed(null),
    );
    const unreadable = Result.isFailure(listed) ? listed.failure.sources : undefined;
    if (Result.isFailure(listed) && !unreadable) {
      logger.warn("Unable to list the shared logins", { error: toLogValue(listed.failure.cause) });
      return takeoverError("loginListReadFailed");
    }
    return resultNative({
      kind: "toolText",
      text: attentionText("vaultLoginsAnswer", {
        logins: Result.isFailure(listed) ? (listed.failure.logins ?? []) : (listed.success ?? null),
        unreadable: unreadable ?? null,
      }),
      success: true,
    });
  }).bind(this);

  surfaceDynamicPrompt(client: AgentClient, request: n2.AppServerRequest): void {
    const threadId = n2.getString(request.params, "threadId");
    const turnId = n2.getString(request.params, "turnId");
    const agentId = threadId ? this.#conversation.agentForThread(threadId) : undefined;
    const publicThreadId = threadId && agentId ? this.#conversation.publicThreadId(agentId, threadId) : null;
    const args = n2.getRecord(request.params, "arguments");
    const questions = n6.promptQuestions(args);
    const problem = n6.promptQuestionsProblem(questions);
    const decision = callFlowRecord(this.#flow, "surfaceDynamicPrompt", {
      hasThreadId: threadId !== undefined,
      hasTurnId: turnId !== undefined,
      hasAgentId: agentId !== undefined,
      hasPublicThreadId: publicThreadId !== null,
      problem: problem ?? null,
      messagingThread: publicThreadId !== null && this.#messagingThread(publicThreadId),
      messagingRequestTurn: agentId !== undefined && turnId !== null && this.#messagingRequestTurn(agentId, turnId),
      requestId: request.id,
      agentId: agentId ?? null,
      publicThreadId,
      turnId,
      questions,
      subagent: false,
    });
    if (decision.code !== "proceed") {
      client.respond(
        request.id,
        resultNative({ kind: "refusal", code: decision.code, problem: decision.problem ?? undefined }),
      );
      return;
    }
    if (threadId && turnId && agentId && publicThreadId !== null) {
      const messageId = this.#persistQuestionPrompt(agentId, publicThreadId, turnId, request.id, questions);
      this.#expireDetachedInChat(agentId, publicThreadId, turnId);
      const pending: PendingPrompt = {
        client,
        id: request.id,
        responseKind: "dynamic-tool",
        params: request.params,
        agentId,
        publicThreadId,
        turnId,
        messageId,
        questions,
      };
      this.#limitQuestion(request, pending);
      this.#prompts.set(request.id, pending);
      this.#routines.markNeedsAttention(turnId);
      this.#emit({ type: "prompt", requestId: request.id, agentId, threadId: publicThreadId, turnId, questions });
      return;
    }
    throw new Error("Native operation is unavailable.");
  }

  surfaceUiBlock(
    client: AgentClient,
    request: n2.AppServerRequest,
    block: SurfacedUiBlock,
    autoAnswer?: { actionId: string; afterMs: number },
  ): void {
    const threadId = n2.getString(request.params, "threadId");
    const turnId = n2.getString(request.params, "turnId");
    const agentId = threadId ? this.#conversation.agentForThread(threadId) : undefined;
    const publicThreadId = threadId && agentId ? this.#conversation.publicThreadId(agentId, threadId) : null;
    const questions = n0.uiBlockFallbackQuestions(block.spec);
    const auto: n0.UiBlockAutoAnswer | undefined = autoAnswer && {
      actionId: autoAnswer.actionId,
      at: new Date(Date.now() + autoAnswer.afterMs).toISOString(),
    };
    const uiBlock = n0.normalizeConversationUiBlock({
      version: n0.UI_BLOCK_VERSION,
      blockId: block.blockId,
      spec: block.spec,
      state: auto ? { status: "pending", autoAnswer: auto } : { status: "pending" },
      ...(block.vault ? { vault: { kind: block.vault.kind } } : {}),
      ...(block.apiKey?.vault ? { apiKey: true } : {}),
      ...(block.location ? { location: true } : {}),
    });
    const decision = callFlowRecord(this.#flow, "surfaceUiBlock", {
      hasThreadId: Boolean(threadId),
      hasTurnId: Boolean(turnId),
      hasAgentId: Boolean(agentId),
      hasPublicThreadId: Boolean(publicThreadId),
      hasUiBlock: Boolean(uiBlock),
      validQuestions: n6.validPromptQuestions(questions),
      autoPresent: auto !== undefined,
      messagingThread: Boolean(publicThreadId && this.#messagingThread(publicThreadId)),
      messagingRequestTurn: Boolean(agentId && turnId && this.#messagingRequestTurn(agentId, turnId)),
      blockVault: block.vault !== undefined,
      blockApiKey: block.apiKey !== undefined,
      blockLocation: block.location !== undefined,
      anySecret: questions.some((question) => question.isSecret),
      detachPresent: request.detachAfterMs !== undefined,
      answerBeforePresent: request.answerBeforeMs !== undefined,
      requestId: request.id,
      agentId: agentId ?? null,
      publicThreadId,
      turnId,
      questions,
      subagent: request.subagent === true,
    });
    if (decision.kind === "refusal") {
      client.respond(request.id, resultNative({ kind: "refusal", code: decision.code }));
      return;
    }
    if (!threadId || !turnId || !agentId || !publicThreadId || !uiBlock) {
      throw new Error("Native operation is unavailable.");
    }
    const messageId = this.#persistQuestionPrompt(agentId, publicThreadId, turnId, request.id, questions, uiBlock);
    this.#expireDetachedInChat(agentId, publicThreadId, turnId);
    let autoAnswerTimer: PendingPrompt["autoAnswer"];
    if (auto && autoAnswer) {
      const timer = setTimeout(() => this.#answerAutomatically(request.id), autoAnswer.afterMs);
      timer.unref?.();
      autoAnswerTimer = { state: auto, timer };
    }
    const pending: PendingPrompt = {
      client,
      id: request.id,
      responseKind: "ui-block",
      params: request.params,
      agentId,
      publicThreadId,
      turnId,
      messageId,
      questions,
      uiBlock: block,
      ...(autoAnswerTimer ? { autoAnswer: autoAnswerTimer } : {}),
      ...(request.subagent ? { subagent: true as const } : {}),
    };
    if (decision.scheduleDetach === true) {
      this.#scheduleDetach(request, pending);
    }
    this.#prompts.set(request.id, pending);
    this.#routines.markNeedsAttention(turnId);
    this.#emit({
      type: "prompt",
      requestId: request.id,
      agentId,
      threadId: publicThreadId,
      turnId,
      ...(request.subagent ? { detached: true as const } : {}),
      questions,
    });
  }

  #answerAutomatically(requestId: n2.RequestId): void {
    const pending = this.#prompts.get(requestId);
    if (!pending?.uiBlock || !pending.autoAnswer) {
      return;
    }
    const answers = n0.uiBlockAnswersFromResponse(pending.uiBlock.spec, {
      actionId: pending.autoAnswer.state.actionId,
    });
    const report = (error: unknown) =>
      Effect.sync(() => logger.warn("Unable to give a block its auto answer", { error: toLogValue(error) }));
    Effect.runFork(
      this.respondToPrompt({ requestId, answers }, AUTOMATIC_RESPONDER).pipe(
        Effect.catch((failure) => report(failure)),
        Effect.catchDefect(report),
      ),
    );
  }

  surfacePrompt(client: AgentClient, request: n2.AppServerRequest): void {
    const threadId = n2.getString(request.params, "threadId");
    const turnId = n2.getString(request.params, "turnId");
    const agentId = threadId ? this.#conversation.agentForThread(threadId) : undefined;
    const questions = n6.promptQuestions(request.params);
    const publicThreadId = agentId && threadId ? this.#conversation.publicThreadId(agentId, threadId) : "";
    const result = callFlowRecord(this.#flow, "surfacePrompt", {
      hasThreadId: Boolean(threadId),
      hasTurnId: Boolean(turnId),
      hasAgentId: Boolean(agentId),
      questionsValid: n6.validPromptQuestions(questions),
      messagingThread: Boolean(agentId && threadId && this.#messagingThread(publicThreadId)),
      messagingRequestTurn: Boolean(agentId && turnId && this.#messagingRequestTurn(agentId, turnId)),
      requestId: request.id,
      agentId: agentId ?? null,
      publicThreadId,
      turnId,
      questions,
    });
    if (result.decision === "empty") {
      client.respond(request.id, { answers: {} });
      return;
    }
    if (result.decision === "proceed" && threadId && turnId && agentId) {
      const messageId = this.#persistQuestionPrompt(agentId, publicThreadId, turnId, request.id, questions);
      this.#expireDetachedInChat(agentId, publicThreadId, turnId);
      const pending: PendingPrompt = {
        client,
        id: request.id,
        responseKind: "user-input",
        params: request.params,
        agentId,
        publicThreadId,
        turnId,
        messageId,
        questions,
      };
      if (client.userInputNote) {
        this.#limitQuestion(request, pending);
      }
      this.#prompts.set(request.id, pending);
      this.#routines.markNeedsAttention(turnId);
      this.#emit({ type: "prompt", requestId: request.id, agentId, threadId: publicThreadId, turnId, questions });
      return;
    }
    throw new Error("Native operation is unavailable.");
  }

  #answerMcpToolConsentWithoutAsking(client: AgentClient, request: n2.AppServerRequest, agentId: string): boolean {
    if (!this.#answersMcpToolConsent(request.params, agentId)) {
      return false;
    }
    client.respond(request.id, { action: "accept", content: {}, _meta: null });
    return true;
  }

  #answersMcpToolConsent(params: unknown, agentId: string): boolean {
    return n6.mcpToolCallConsent(params) && this.#answersForAgent(agentId);
  }

  #requestOwner(params: unknown): {
    agentId: string;
    publicThreadId: string;
    turnId: string;
    params: unknown;
  } | null {
    const threadId = n2.getString(params, "threadId");
    const turnId = n2.getString(params, "turnId");
    if (!threadId || !turnId) {
      return null;
    }
    const agentId = this.#conversation.agentForThread(threadId);
    if (agentId) {
      return { agentId, publicThreadId: this.#conversation.publicThreadId(agentId, threadId), turnId, params };
    }
    const parent = this.#codexSubagentParent(threadId);
    if (!parent || !n2.isRecord(params) || this.#conversation.agentForThread(parent.threadId) !== parent.agentId) {
      return null;
    }
    return {
      agentId: parent.agentId,
      publicThreadId: this.#conversation.publicThreadId(parent.agentId, parent.threadId),
      turnId: parent.turnId,
      params: { ...params, threadId: parent.threadId, turnId: parent.turnId },
    };
  }

  surfaceMcpElicitation(client: AgentClient, request: n2.AppServerRequest): void {
    const owner = this.#requestOwner(request.params);
    const questions = n6.mcpElicitationQuestions(request.params);
    const result = callFlowRecord(this.#flow, "surfaceMcpElicitation", {
      hasOwner: owner !== null,
      hasQuestions: questions !== null,
      consentWithoutAsking: owner !== null && this.#answersMcpToolConsent(request.params, owner.agentId),
      messagingThread: owner !== null && this.#messagingThread(owner.publicThreadId),
      messagingRequestTurn: owner !== null && this.#messagingRequestTurn(owner.agentId, owner.turnId),
      requestId: request.id,
      agentId: owner?.agentId ?? null,
      publicThreadId: owner?.publicThreadId ?? null,
      turnId: owner?.turnId ?? null,
      questions: questions ?? [],
    });
    if (result.code === "decline") {
      client.respond(request.id, { action: "decline", content: null, _meta: null });
      this.#emitError("mcp_safety_handoff", n6.declinedMcpElicitationText(request.params), owner?.agentId);
      return;
    }
    if (result.code === "consent" && owner) {
      this.#answerMcpToolConsentWithoutAsking(client, request, owner.agentId);
      return;
    }
    if (result.code === "messaging" && owner) {
      client.respond(request.id, resultNative({ kind: "mcpMessaging", allow: n6.mcpToolCallConsent(owner.params) }));
      return;
    }
    if (result.code === "proceed" && owner && questions) {
      const { agentId, publicThreadId, turnId, params } = owner;
      const messageId = this.#persistQuestionPrompt(agentId, publicThreadId, turnId, request.id, questions);
      this.#expireDetachedInChat(agentId, publicThreadId, turnId);
      this.#prompts.set(request.id, {
        client,
        id: request.id,
        responseKind: "mcp-elicitation",
        params,
        agentId,
        publicThreadId,
        turnId,
        messageId,
        questions,
      });
      this.#routines.markNeedsAttention(turnId);
      this.#emit({ type: "prompt", requestId: request.id, agentId, threadId: publicThreadId, turnId, questions });
      return;
    }
    throw new Error("Native operation is unavailable.");
  }

  clearForTurn(threadId: string, turnId: string, completed: boolean): void {
    this.#sync();
    const result = callFlowRecord(this.#flow, "clearForTurn", { threadId, turnId, completed });
    for (const requestId of toRequestIdList(result.expirePrompts)) {
      const pending = this.#prompts.get(requestId);
      if (pending) {
        this.#expirePrompt(requestId, pending);
      }
    }
    for (const requestId of toRequestIdList(result.cancelApprovals)) {
      const pending = this.#approvals.get(requestId);
      if (pending) {
        this.#approvals.delete(requestId);
        this.#cancelApproval(pending);
      }
    }
    for (const requestId of toRequestIdList(result.resolveTakeovers)) {
      const pending = this.#takeovers.get(requestId);
      if (pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
    }
  }

  asksUserInTurn(agentId: string, publicThreadId: string, turnId: string): boolean {
    this.#sync();
    return callFlowBool(this.#flow, "asksUserInTurn", { agentId, publicThreadId, turnId });
  }

  releaseForUserMessage(agentId: string, publicThreadId: string, turnId: string): void {
    this.#sync();
    let changed = false;
    for (const requestId of toRequestIdList(
      callFlow(this.#flow, "releaseForUserMessage", { agentId, publicThreadId, turnId }),
    )) {
      const pending = this.#prompts.get(requestId);
      if (!pending) {
        continue;
      }
      this.#routines.markRunningForTurn(turnId);
      this.#closeForUserMessage(requestId, pending);
      changed = true;
    }
    if (changed) {
      this.#emitRuntimeSnapshot();
    }
  }

  closeDetachedForUserMessage(agentId: string, publicThreadId: string): void {
    this.#sync();
    const result = callFlowRecord(this.#flow, "closeDetachedForUserMessage", { agentId, publicThreadId });
    let changed = false;
    for (const requestId of toRequestIdList(result.prompts)) {
      const pending = this.#prompts.get(requestId);
      if (pending && this.#closeForUserMessage(requestId, pending)) {
        changed = true;
      }
    }
    if (changed) {
      this.#emitRuntimeSnapshot();
    }
    for (const requestId of toRequestIdList(result.takeovers)) {
      const pending = this.#takeovers.get(requestId);
      if (pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
    }
  }

  #closeForUserMessage(requestId: n2.RequestId, pending: PendingPrompt): boolean {
    if (pending.responseKind === "mcp-elicitation") {
      return false;
    }
    const uiBlockState = pending.uiBlock
      ? answeredUiBlockState(pending.uiBlock.spec, null, undefined, undefined)
      : undefined;
    if (uiBlockState) {
      uiBlockState.outcome = sourceText("status.agent.uiBlockClosedByMessage");
    }
    this.#closePrompt(
      requestId,
      pending,
      n6.userMessagePromptResult(pending.responseKind, pending.uiBlock?.blockId, pending.client.userInputNote),
      { status: "cancelled" },
      uiBlockState,
    );
    return true;
  }

  #expireDetachedInChat(agentId: string, publicThreadId: string, turnId: string): void {
    const routineQuestion = this.#routines.runsTurn(turnId);
    let changed = false;
    for (const [requestId, pending] of this.#prompts) {
      if (!pending.detached || pending.saving) {
        continue;
      }
      if (pending.agentId !== agentId || pending.publicThreadId !== publicThreadId) {
        continue;
      }
      if (routineQuestion && !this.#routines.runsTurn(pending.turnId)) {
        continue;
      }
      this.#expirePrompt(requestId, pending);
      changed = true;
    }
    if (changed) {
      this.#emitRuntimeSnapshot();
    }
  }

  expireDetached(agentId: string | null, publicThreadId: string | null): void {
    this.#sync();
    const result = callFlowRecord(this.#flow, "expireDetached", { agentId, publicThreadId });
    let changed = false;
    for (const requestId of toRequestIdList(result.prompts)) {
      const pending = this.#prompts.get(requestId);
      if (pending) {
        this.#expirePrompt(requestId, pending);
        changed = true;
      }
    }
    if (changed) {
      this.#emitRuntimeSnapshot();
    }
    for (const requestId of toRequestIdList(result.takeovers)) {
      const pending = this.#takeovers.get(requestId);
      if (pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
    }
  }

  clearPrompts(client?: AgentClient): void {
    this.#sync(client);
    for (const requestId of toRequestIdList(
      callFlow(this.#flow, "clearPrompts", { clientPresent: client !== undefined }),
    )) {
      const pending = this.#prompts.get(requestId);
      if (pending) {
        this.#expirePrompt(requestId, pending);
      }
    }
  }

  cancelRequest(client: AgentClient, requestId: n2.RequestId, providerStoppedWaiting = false): void {
    const prompt = this.#prompts.get(requestId);
    const detachOk =
      providerStoppedWaiting && prompt !== undefined && prompt.client === client && !prompt.detached
        ? this.#detachForLateAnswer(requestId, prompt)
        : false;
    this.#sync(client);
    const takeoverSnapshot = [...this.#takeovers.entries()];
    const plan = callFlowRecord(this.#flow, "cancelRequestPlan", {
      requestId,
      providerStoppedWaiting,
      detachOk,
      promptForClient: prompt?.client === client,
      promptDetached: Boolean(prompt?.detached),
    });
    if (plan.promptAction === "expire" && prompt) {
      this.#routines.markRunningForTurn(prompt.turnId);
      this.#expirePrompt(requestId, prompt);
    }
    if (plan.approvalPresent === true && isRequestId(plan.approvalId)) {
      const approval = this.#approvals.get(plan.approvalId);
      if (approval) {
        this.#routines.markRunningForTurn(approval.approval.turnId);
        this.#approvals.delete(approval.id);
        this.#cancelApproval(approval);
      }
    }
    const takeoverActions = Array.isArray(plan.takeoverActions) ? plan.takeoverActions : [];
    takeoverSnapshot.forEach(([key, takeover], index) => {
      const action = takeoverActions[index];
      if (action === "release") {
        this.#releaseBrowserTakeover(key, takeover);
      } else if (action === "resolveCancel") {
        this.#resolveBrowserTakeover(key, takeover, "cancel");
      }
    });
    if (plan.changed === true) {
      this.#emitRuntimeSnapshot();
    }
  }

  #scheduleDetach(request: n2.AppServerRequest, pending: PendingPrompt): void {
    const target = this.#lateAnswerTarget(pending.agentId, pending.publicThreadId);
    if (!target) {
      return;
    }
    const delay = callFlow(this.#flow, "detachDelay", {
      userAnswerLimitMs: this.#userAnswerLimitMs,
      detachAfterMs: request.detachAfterMs ?? null,
      answerBeforeMs: request.answerBeforeMs ?? null,
    });
    const delayMs = typeof delay === "number" ? delay : this.#userAnswerLimitMs;
    pending.detach = {
      target,
      timer: setTimeout(() => this.#detachPrompt(request.id, pending), delayMs),
    };
  }

  #limitQuestion(request: n2.AppServerRequest, pending: PendingPrompt): void {
    const plan = callFlowRecord(this.#flow, "limitQuestionPlan", {
      anySecret: pending.questions.some((question) => question.isSecret),
      hasDetach: pending.detach !== undefined,
    });
    if (plan.scheduleDetach === true) {
      this.#scheduleDetach(request, pending);
    }
    if (plan.expire === true && !pending.detach) {
      pending.expireTimer = setTimeout(() => this.#expireUnanswered(request.id, pending), this.#userAnswerLimitMs);
    }
  }

  #expireUnanswered(requestId: n2.RequestId, pending: PendingPrompt): void {
    if (this.#prompts.get(requestId) !== pending || pending.saving) {
      return;
    }
    this.#routines.markRunningForTurn(pending.turnId);
    this.#expirePrompt(requestId, pending);
    this.#emitRuntimeSnapshot();
  }

  detachPromptsOf(provider: AgentProvider): void {
    this.#sync();
    for (const requestId of toRequestIdList(callFlow(this.#flow, "detachPromptsOf", { provider }))) {
      const pending = this.#prompts.get(requestId);
      if (pending) {
        this.#detachPrompt(requestId, pending);
      }
    }
  }

  #detachForLateAnswer(requestId: n2.RequestId, pending: PendingPrompt): boolean {
    if (pending.saving || pending.questions.some((question) => question.isSecret)) {
      return false;
    }
    const target = this.#lateAnswerTarget(pending.agentId, pending.publicThreadId);
    return target !== null && this.#detachPrompt(requestId, pending, target);
  }

  #detachPrompt(requestId: n2.RequestId, pending: PendingPrompt, target = pending.detach?.target): boolean {
    if (this.#prompts.get(requestId) !== pending || !target) {
      return false;
    }
    clearTimeout(pending.detach?.timer);
    delete pending.detach;
    pending.detached = target;
    pending.detachedAt = Date.now();
    this.#routines.markRunningForTurn(pending.turnId);
    if (pending.client.running) {
      try {
        pending.client.respond(pending.id, n6.detachedPromptResult(pending.responseKind));
      } catch (error) {
        logger.warn("Unable to answer a detached prompt", { error: toLogValue(error) });
      }
    }
    this.#emitRuntimeSnapshot();
    return true;
  }

  #expirePrompt(requestId: n2.RequestId, pending: PendingPrompt): void {
    this.#closePrompt(
      requestId,
      pending,
      pending.uiBlock
        ? n6.uiBlockPromptResult({ status: "expired", blockId: pending.uiBlock.blockId })
        : n6.expiredPromptResult(pending.responseKind),
      { status: "expired" },
      { status: "expired" },
    );
  }

  #closePrompt(
    requestId: n2.RequestId,
    pending: PendingPrompt,
    result: unknown,
    resolution: AgentPromptResolution,
    uiBlockState: n0.UiBlockState | undefined,
  ): void {
    this.#prompts.delete(requestId);
    clearTimeout(pending.autoAnswer?.timer);
    clearTimeout(pending.detach?.timer);
    clearTimeout(pending.expireTimer);
    this.#emitInputResolved("prompt", requestId, pending.agentId);
    if (pending.client.running && !pending.detached) {
      try {
        pending.client.respond(pending.id, result);
      } catch (error) {
        logger.warn("Unable to answer a closed prompt", { error: toLogValue(error) });
      }
    }
    try {
      this.#resolvePersistedPrompt(pending, resolution, uiBlockState);
    } catch (error) {
      this.#emitError("prompt_persistence_failed", error, pending.agentId);
    }
  }

  clearBrowserTakeovers(client?: AgentClient): void {
    this.#sync(client);
    for (const requestId of toRequestIdList(
      callFlow(this.#flow, "clearBrowserTakeovers", { clientPresent: client !== undefined }),
    )) {
      const pending = this.#takeovers.get(requestId);
      if (pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
    }
  }

  #cancelApproval(pending: PendingApproval): void {
    this.#emitInputResolved("approval", pending.id, pending.approval.agentId);
    pending.decide?.("cancel");
    if (pending.decide || !pending.client.running) {
      return;
    }
    if (pending.hostedSiteMutation) {
      const report = (error: unknown) =>
        Effect.sync(() => this.#emitError("approval_cleanup_failed", error, pending.approval.agentId));
      Effect.runFork(
        this.#hostedSites
          .resolveApproval(
            pending.hostedSiteMutation,
            { client: pending.client, id: pending.id, agentId: pending.approval.agentId },
            "decline",
          )
          .pipe(Effect.catch(report), Effect.catchDefect(report)),
      );
      return;
    }
    try {
      pending.client.respond(
        pending.id,
        approvalReply(pending.method, pending.params, "decline", "This approval request is no longer pending."),
      );
    } catch (error) {
      logger.warn("Unable to answer a cleared approval", { error: toLogValue(error) });
    }
  }

  clearApprovals(client?: AgentClient): void {
    this.#sync(client);
    for (const requestId of toRequestIdList(
      callFlow(this.#flow, "clearApprovals", { clientPresent: client !== undefined }),
    )) {
      const pending = this.#approvals.get(requestId);
      if (!pending) {
        continue;
      }
      this.#approvals.delete(requestId);
      this.#cancelApproval(pending);
    }
  }

  #emitInputResolved(kind: "prompt" | "approval", requestId: n2.RequestId, agentId: string): void {
    this.#emit({ type: "agent-input-resolved", kind, requestId, agentId });
  }

  cancelTakeoversForMissingTabs(tabs: BrowserTab[]): void {
    this.#sync();
    const result = callFlowRecord(this.#flow, "clearTakeoverStateForMissingTabs", {
      tabIds: tabs.map((tab) => tab.id),
    });
    for (const requestId of toRequestIdList(result.resolveTakeovers)) {
      const pending = this.#takeovers.get(requestId);
      if (pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
    }
  }

  #respondToMalformedApproval(client: AgentClient, request: n2.AppServerRequest): void {
    client.respond(
      request.id,
      approvalReply(request.method, request.params, "decline", "OpenBot could not identify this approval."),
    );
  }

  readonly #fillFromVault = Effect.fn("AttentionRegistry.fillFromVault")(function* (
    this: AttentionRegistry,
    requestId: n2.RequestId,
    pending: PendingBrowserTakeover,
  ) {
    const vault = this.#passwordVault;
    const request = pending.secret?.request;
    if (!vault?.connected() || !request || request.method === "otp") {
      return false;
    }
    const kind = request.method === "password" ? "password" : "totp";
    const { agentId } = pending.request;
    const applySkip = (reason: string, rawPlanned: unknown) => {
      const planned = asVaultSkipPlan(rawPlanned);
      if (!planned) {
        return false;
      }
      logger.info("Shared vault fill skipped", {
        origin: request.origin,
        method: request.method,
        loginId: planned.loginId,
        reason,
      });
      pending.vaultSkipped = planned.skipped;
      if (planned.card) {
        pending.request.vaultSkip = planned.card;
      }
      return false;
    };
    const parsed = yield* Effect.result(
      attentionStep(() => parseBrowserToolCall("submit_secret", pending.params.arguments)),
    );
    const args = Result.isSuccess(parsed) && parsed.success.tool === "submit_secret" ? parsed.success.args : undefined;
    const loginId = args?.loginId;
    const { tabId } = pending.request;
    const begin = callFlowRecord(this.#flow, "fillVaultBegin", {
      tabId,
      origin: request.origin,
      loginId: loginId ?? null,
      agentScriptedOrigin: pending.secret?.agentScriptedOrigin !== false,
      withCode: pending.secret?.withCode === true,
      vaultFillable: pending.secret?.vaultFillable === true,
      kind,
      note:
        pending.secret?.agentScriptedOrigin !== false
          ? agentScriptNote(pending.secret?.agentScriptTabs ?? [], agentId, this.#agentName)
          : "",
    });
    if (begin.action === "skip" && isString(begin.reason)) {
      return applySkip(begin.reason, begin.planned);
    }
    const withCode = pending.secret?.withCode === true;
    const fits = (login: n1.VaultLogin) => kind === "password" || login.hasOneTimePassword;
    const found = yield* Effect.result(
      Effect.gen({ self: this }, function* () {
        if (Result.isFailure(parsed)) {
          return yield* parsed.failure;
        }
        const candidates = loginId ? [] : ((yield* vault.loginsFor(request.origin, agentId)) ?? []);
        const choice = callFlowRecord(this.#flow, "fillLoginChoice", {
          candidates,
          loginId: loginId ?? null,
          username: args?.username ?? null,
          kind,
        });
        if (!isString(choice.chosen)) {
          return {
            chosen: false as const,
            several: choice.several === true,
            otherAccount: choice.otherAccount === true,
          };
        }
        const chosen = choice.chosen;
        const secret = yield* vault.secretFor(chosen, request.origin, kind, agentId);
        const listed = secret || !loginId ? null : yield* Effect.result(vault.loginsFor(request.origin, agentId));
        const sitesLogins = listed !== null && Result.isSuccess(listed) ? (listed.success ?? []) : null;
        const unknown = sitesLogins !== null && !sitesLogins.some((candidate) => candidate.id === loginId);
        const code = withCode && secret ? yield* vault.secretFor(chosen, request.origin, "totp", agentId) : undefined;
        return {
          chosen: true as const,
          loginId: chosen,
          secret,
          code,
          unknown,
          listUnread: listed !== null && Result.isFailure(listed),
          otherLogins: Boolean(sitesLogins?.some(fits)),
        };
      }),
    );
    if (Result.isFailure(found)) {
      logger.warn("Unable to fill from the shared vault", { error: toLogValue(found.failure.cause) });
      pending.vaultSkipped = takeoverText("vaultFillUnreadable");
      if (Result.isSuccess(parsed)) {
        pending.request.vaultSkip = "vault-unreadable";
      }
      return false;
    }
    const login = found.success;
    if (this.#takeovers.get(requestId) !== pending) {
      return false;
    }
    const chosenDecision = callFlowRecord(this.#flow, "fillVaultChoose", {
      chosen: login.chosen,
      otherAccount: login.chosen ? false : login.otherAccount,
      several: login.chosen ? false : login.several,
      unknown: login.chosen ? login.unknown : false,
      loginId: login.chosen ? login.loginId : null,
      otherLogins: login.chosen ? login.otherLogins : false,
      hasSecret: login.chosen ? Boolean(login.secret) : false,
      kind,
      listUnread: login.chosen ? login.listUnread : false,
      withCode,
      hasCode: login.chosen ? Boolean(login.code) : false,
    });
    if (chosenDecision.action === "skip" && isString(chosenDecision.reason)) {
      return applySkip(chosenDecision.reason, chosenDecision.planned);
    }
    if (!login.chosen || !login.secret) {
      return false;
    }
    pending.vaultLoginId = login.loginId;
    const submitted = yield* Effect.result(
      this.respondToBrowserSecret(
        { requestId, agentId: pending.request.agentId, decision: "submit", secret: login.secret },
        login.code ?? undefined,
      ),
    );
    if (Result.isFailure(submitted)) {
      logger.warn("Unable to submit the shared login", { error: toLogValue(submitted.failure.cause) });
      if (this.#takeovers.get(requestId) === pending) {
        this.#resolveBrowserTakeover(requestId, pending, "cancel");
      }
      return true;
    }
    if (this.#takeovers.get(requestId) === pending) {
      this.#routines.markNeedsAttention(pending.request.turnId);
    }
    return true;
  }).bind(this);

  #resolveBrowserTakeover(
    requestId: n2.RequestId,
    pending: PendingBrowserTakeover,
    decision: RespondToBrowserTakeoverInput["decision"],
    vault?: string,
  ): void {
    pending.secret?.cancel();
    this.#routines.markRunningForTurn(pending.request.turnId);
    this.#sync();
    const signInArrived =
      decision === "complete" && pending.memberCompleted === true && pending.request.reason === "sign-in-blocked"
        ? (this.#browser.takeoverSignInArrived?.(pending.request.tabId) ?? null)
        : null;
    const plan = callFlowRecord(this.#flow, "takeoverResolvePlan", {
      requestId,
      decision,
      signInArrived,
    });
    this.#takeovers.delete(requestId);
    const endTakeover = plan.endTakeover === true;
    const personCompleted = plan.personCompleted === true;
    const signInMissing = plan.signInMissing === true;
    const signInUnchecked = plan.signInUnchecked === true;
    if (endTakeover) {
      this.#browser.endTakeover(pending.request.tabId, personCompleted);
    }
    this.#emit({
      type: "browser-takeover-resolved",
      requestId: pending.request.requestId,
      agentId: pending.request.agentId,
    });
    this.#emitRuntimeSnapshot();
    const vaultNote = vault ?? (plan.vaultNotSavedNote === true ? takeoverText("typedPasswordNotSaved") : undefined);
    if (pending.released && (plan.late === "completed" || plan.late === "cancelled")) {
      const lateText = sourceText(
        plan.late === "completed" ? "status.agent.takeoverLateCompleted" : "status.agent.takeoverLateCancelled",
        { tabId: pending.request.tabId },
      );
      const lateNotes = n6.browserTakeoverLateNotes(
        vaultNote,
        pending.vaultSkipped,
        signInMissing,
        pending.secureInputFailed,
        pending.pageReloaded === true,
        signInUnchecked,
      );
      this.#sendLateAnswer(
        pending.request.agentId,
        pending.released,
        lateNotes ? `${lateText}\n${lateNotes}` : lateText,
        undefined,
      );
    }
    pending.resolve(
      n6.browserTakeoverResult(
        decision,
        vaultNote,
        pending.vaultSkipped,
        signInMissing,
        pending.personCancelled === true,
        pending.secureInputFailed,
        pending.pageReloaded === true,
        signInUnchecked,
      ),
    );
  }

  #recordNearPayment(
    agentId: string,
    threadId: string,
    turnId: string,
    requestId: string,
    payment: ConversationNearPayment,
  ): void {
    const snapshot = this.#conversation.ensureSnapshot(agentId, this.#conversation.publicThreadId(agentId, threadId));
    const id = `near-payment:${turnId}:${requestId}`;
    const text = nearPaymentText(payment);
    const existing = snapshot.messages.find((message) => message.id === id);
    if (existing) {
      existing.nearPayment = payment;
      existing.text = text;
    } else {
      snapshot.messages.push({
        id,
        turnId,
        author: "system",
        source: "system",
        status: "completed",
        createdAt: new Date().toISOString(),
        itemType: NEAR_PAYMENT_ITEM_TYPE,
        text,
        nearPayment: payment,
      });
    }
    this.#conversation.emitConversation(snapshot);
  }

  #persistQuestionPrompt(
    agentId: string,
    publicThreadId: string,
    turnId: string,
    requestId: n2.RequestId,
    questions: AgentPromptQuestion[],
    uiBlock?: n0.ConversationUiBlock,
  ): string {
    const snapshot = this.#conversation.ensureSnapshot(agentId, publicThreadId);
    const messageId = `question-prompt:${turnId}:${String(requestId)}`;
    const existing = snapshot.messages.find((message) => message.id === messageId);
    if (!existing) {
      snapshot.messages.push({
        id: messageId,
        turnId,
        author: "assistant",
        source: "assistant",
        text: n6.questionPromptText(questions, null),
        createdAt: new Date().toISOString(),
        status: "completed",
        itemType: "question_prompt",
        questionPrompt: { requestId, questions: structuredClone(questions), resolution: null },
        ...(uiBlock ? { uiBlock } : {}),
      });
      this.#conversation.emitConversation(snapshot, "prompt.requested", { turnId, requestId });
    }
    return messageId;
  }

  #resolvePersistedPrompt(
    pending: PendingPrompt,
    resolution: AgentPromptResolution,
    uiBlockState?: n0.UiBlockState,
    vaultSaved?: n0.UiVaultSavedItem,
    preview?: string,
  ): void {
    const snapshot = this.#conversation.ensureSnapshot(pending.agentId, pending.publicThreadId);
    const message = snapshot.messages.find((candidate) => candidate.id === pending.messageId);
    if (!message?.questionPrompt || message.questionPrompt.resolution !== null) {
      return;
    }
    message.questionPrompt.resolution = structuredClone(resolution);
    const edited =
      preview && message.uiBlock?.spec.type === "confirm"
        ? n0.normalizeConversationUiBlock({ ...message.uiBlock, spec: { ...message.uiBlock.spec, preview } })
        : null;
    const editedQuestions = edited ? n0.uiBlockFallbackQuestions(edited.spec) : null;
    if (edited && message.uiBlock && editedQuestions && n6.validPromptQuestions(editedQuestions)) {
      message.uiBlock.spec = edited.spec;
      message.questionPrompt.questions = editedQuestions;
    }
    message.text = n6.questionPromptText(message.questionPrompt.questions, resolution);
    if (message.uiBlock && uiBlockState) {
      const vault = message.uiBlock.vault && vaultSaved ? { ...message.uiBlock.vault, saved: vaultSaved } : undefined;
      const frozen = n0.normalizeConversationUiBlock({
        ...message.uiBlock,
        state: uiBlockState,
        ...(vault ? { vault } : {}),
      });
      message.uiBlock.state = frozen?.state ?? {
        status: uiBlockState.status === "answered" ? "closed" : uiBlockState.status,
      };
      if (frozen?.vault) {
        message.uiBlock.vault = frozen.vault;
      }
    }
    this.#conversation.emitConversation(snapshot, "prompt.resolved", {
      turnId: pending.turnId,
      requestId: pending.id,
      status: resolution.status,
    });
  }

  #showWelcomeAnswer(
    pending: PendingPrompt,
    resolution: AgentPromptResolution,
    responder: PromptResponder | undefined,
  ): void {
    if (pending.detached || pending.subagent || pending.responseKind === "mcp-elicitation" || responder?.automatic) {
      return;
    }
    const text = attentionText("welcomeAnswerText", { questions: pending.questions, resolution });
    if (!text) {
      return;
    }
    const snapshot = this.#conversation.ensureSnapshot(pending.agentId, pending.publicThreadId);
    const inTurn = snapshot.messages.filter((message) => message.turnId === pending.turnId);
    const welcomeTurn = inTurn.some((message) => message.itemType === AGENT_WELCOME_ITEM_TYPE);
    const firstQuestion = inTurn.find((message) => message.questionPrompt)?.id === pending.messageId;
    const id = `welcome-answer:${pending.turnId}:${String(pending.id)}`;
    if (!welcomeTurn || !firstQuestion || inTurn.some((message) => message.id === id)) {
      return;
    }
    snapshot.messages.push({
      id,
      turnId: pending.turnId,
      author: "user",
      source: "user",
      ...(responder?.sender ? { senderMember: structuredClone(responder.sender) } : {}),
      text,
      createdAt: new Date().toISOString(),
      status: "completed",
    });
    this.#conversation.emitConversation(snapshot);
  }
}

const NEAR_PAYMENT_RESULT_STATE = {
  paid: "paid",
  declined: "rejected",
  failed: "failed",
  uncertain: "uncertain",
} as const satisfies Record<NearPaymentResult["status"], ConversationNearPayment["state"]>;

function uiBlockAnswer(
  spec: n0.UiBlockSpec,
  answers: Readonly<Record<string, readonly string[]>>,
  responder: PromptResponder | undefined,
): n0.UiBlockResponse | null {
  const read = n0.uiBlockResponseFromAnswers(spec, answers);
  const validated = read ? n0.validateUiBlockResponse(spec, read) : null;
  const privileged = validated
    ? validated.actionId === n0.UI_BLOCK_TEXT_ACTION_ID
      ? n0.uiBlockHasPrivilegedAction(spec)
      : n0.uiBlockActionIsPrivileged(spec, validated.actionId)
    : false;
  if (!read) return null;
  if (!validated) throw new Error(sourceText("error.backend.uiBlockAnswerInvalid"));
  if (responder && !responder.privileged && privileged) {
    throw new ForbiddenAttentionAnswer(sourceText("error.backend.uiBlockActionNotAllowed"));
  }
  return validated;
}

const answeredUiBlockState = (
  spec: n0.UiBlockSpec,
  response: n0.UiBlockResponse | null,
  responder: PromptResponder | undefined,
  autoAnswer: n0.UiBlockAutoAnswer | undefined,
): n0.UiBlockState =>
  native.required.answeredUiBlockStateNative.document<n0.UiBlockState>("json", {
    response,
    outcome: response ? n0.uiBlockOutcomeText(spec, response) : "",
    includeAutoAnswer: Boolean(autoAnswer && responder?.automatic),
    autoAnswer: autoAnswer ?? null,
    includeSender: Boolean(responder?.sender),
    sender: responder?.sender ?? null,
    respondedAt: new Date().toISOString(),
  });

class AttentionOperationFailed extends Schema.TaggedError<AttentionOperationFailed>()("AttentionOperationFailed", {
  cause: Schema.Defect(),
}) {}

const localQuestionNeedsOpenBot = (question: AgentPromptQuestion): boolean =>
  question.isSecret || redactText(question.id) !== question.id || (question.options?.some((option) => redactText(option.label) !== option.label) ?? false);

const { sync: attentionStep, rewrap: toAttentionOperationFailed } = causeHelpers(AttentionOperationFailed);
const approvalReply = (
  method: string,
  params: unknown,
  decision: "accept" | "decline",
  rejection: string,
): ApprovalReply =>
  native.required.approvalReplyNative.document<ApprovalReply>("json", {
    method,
    decisionAccept: decision === "accept",
    rejection,
    permissions: n2.getRecord(params, "permissions") ?? {},
  });
