import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { basename } from "node:path";
import { attachmentMimeTypeForName } from "@openbot/contracts/attachment-files";
import * as n0 from "@openbot/contracts/chat-visual";
import { sortConversationMessages } from "@openbot/contracts/conversation-order";
import { CREDIT_MEDIA_INPUT_LIMIT_BYTES, CREDIT_MEDIA_INPUT_TYPES } from "@openbot/contracts/credit-media";
import * as n1 from "@openbot/contracts/feedback";
import * as n2 from "@openbot/contracts/hosted-servers";
import { ATTACHMENT_LIMITS, INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type {
  AgentApproval,
  AgentModelChoice,
  AgentPermissionLevel,
  AgentSummary,
  AvatarColor,
  ConversationMessage,
  CreateAgentInput,
  ImageGenerationInfo,
  MacPermissionId,
  McpServerConfig,
  PasswordManagerId,
  QueuedMessageReceipt,
  SidebarLayoutSnapshot,
  UpdateAgentInput,
  VideoGenerationInfo,
} from "@openbot/contracts/ipc";
import {
  agentComputerUseEnabled,
  agentMemoryEnabled,
  agentNewChatAllowed,
  agentPermissionLevel,
  agentPermissionLevels,
  agentQuickAcknowledgementEnabled,
  COMPUTER_USE_MCP_SERVER_ID,
  channelAllowsBrowser,
  channelBrowserAgent,
  isMessageReaction,
  isPasswordManagerId,
  isSettingLinkId,
  marketplaceSuggestionItemType,
  mcpSignInItemType,
  SETTING_LINK_SCOPES,
  SIGNED_OUT_CHANNEL_MEMBER_ID,
  settingLinkItemType,
  skillConversationEventItemType,
  VAULT_CHANGE_ITEM_TYPE,
  workspaceAccessEnforced,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { isUiBlockId, normalizeUiBlockSpec } from "@openbot/contracts/ui-blocks";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, maskIdentifiers, redactText, registerSecretValue, toLogValue } from "@openbot/logging";
import { Effect, Result } from "effect";
import { z } from "zod";
import { type AgentApiKeys, apiKeyFailureLog, type SavedApiKey } from "../agent-api-keys";
import type { AgentClient, AgentProvider } from "../agent-client";
import type { AgentTables } from "../agent-data/agent-tables";
import type { AgentStore } from "../agent-store";
import type { AgentTasks } from "../agent-tasks/agent-tasks";
import type { AgentWaits } from "../agent-waits/agent-waits";
import { attachmentCall, attachmentFailure } from "../attachment-effects";
import { repairBrowserToolInput } from "../browser-tool-input";
import { OPENBOT_BROWSER_NAMESPACE } from "../browser-tools";
import type { ChannelService } from "../channel-service";
import type { CrmHandle } from "../crm/crm";
import type { MailboxStore, TeammateRequestSender } from "../mailbox-store";
import { agentMcpServers, codexDeferredMcpServers, openCodeMcpServers } from "../mcp-provider-shapes";
import { type MessagingThreads, PLATFORM_NAMES } from "../messaging/messaging-threads";
import { isMessagingOutboundCall } from "../messaging/messaging-tools";
import { nativeAdapter, nativeDocument, nativeInlineAdapter, requireNative } from "../native-request";
import * as n3 from "../openbot-tools";
import { PASSWORD_MANAGER_BRANDS } from "../password-vault";
import * as n4 from "../protocol";
import { handleRoutineFlowTool, type RoutineFlowTools } from "../routine-flows/routine-flow-tools";
import { type BridgeValue, bridgeValue } from "../rust-backend";
import { rustRules } from "../rust-logic";
import type { StoredStateFailure } from "../stored-state-effects";
import { type VaultItems, vaultClosedText } from "../vault-items";
import type { WorkflowMemberAccess } from "../workflows/workflow-access";
import { WORKFLOW_ANSWER_TOOL } from "../workflows/workflow-answers";
import * as n5 from "../workflows/workflow-tools";
import { agentTerms, toolHandling } from "./agent-catalog";
import * as n6 from "./agent-folders-tool";
import { AgentInterruptTool } from "./agent-interrupt-tool";
import type { AgentMemories } from "./agent-memories";
import { AgentSettingsRefused } from "./agent-settings-refused";
import { type ApprovalAutomationPolicy, NO_APPROVAL_AUTOMATION } from "./approval-automation";
import type { AttachmentGateway } from "./attachment-gateway";
import type { AttentionRegistry, CodexSubagentParent } from "./attention-registry";
import { type AvatarImageDecoder, loadAvatarFile } from "./avatar-file";
import * as n7 from "./browser-profile-tool";
import { saveBrowserScreenshot } from "./browser-screenshot-file";
import type { BrowserUploads } from "./browser-uploads";
import * as n8 from "./channel-agent-tools";
import type { ChatVisualPreviewHost } from "./chat-visual-preview";
import { type ClientBrowser, isClientBrowserCall, runClientBrowserTool, withClientTabs } from "./client-browser-tools";
import { handleSetCommitCoAuthorTool, type SetCommitCoAuthor } from "./commit-co-author-tool";
import type { ConversationRuntime } from "./conversation-runtime";
import * as n9 from "./credit-media-tools";
import { CRM_TOOL_NAMES, handleCrmTool } from "./crm-tool";
import { type AgentDashboard, dashboardToolSchema, runDashboardTool } from "./dashboard-tools";
import { handleDataTool } from "./data-tools";
import { handleDeleteAgentTool } from "./delete-agent-tool";
import * as n10 from "./delivery-content";
import type { DrainScheduler } from "./drain-scheduler";
import type { FeedbackWithdrawal } from "./feedback-withdrawal";
import { HistoryTools, historyCursorThread, isHistoryBrowse, MAIN_CHAT_TASK_ID } from "./history-tools";
import type { HostedSiteCoordinator } from "./hosted-site-coordinator";
import { isHostedSiteMutationTool } from "./hosted-site-events";
import { type ImageFitter, READ_IMAGE_MAX_FILE_BYTES, readImageToolSchema } from "./image-reader";
import * as n11 from "./library-folder-tools";
import type { MailboxSync } from "./mailbox-sync";
import * as n12 from "./mcp-tools";
import type { MessagePins } from "./message-pins";
import * as n13 from "./model-tools";
import type {
  AgentFeedback,
  AgentMessageSteer,
  AgentServerClaims,
  McpServerOwnerHooks,
  OpenBotToolRouterHooks,
  OpenBotToolRouterOptions,
  RoutineRunTurn,
  SentDelivery,
} from "./openbot-tool-router-types";
import * as n14 from "./profile-tools";
import * as n15 from "./prompts";
import { ROUTINE_NO_UPDATE_MARKER, ROUTINE_NO_UPDATE_TOOL, ROUTINE_REPORT_FAILURE_TOOL } from "./routine-quiet-runs";
import type { RoutineScheduler } from "./routine-scheduler";
import { type OpenBotToolResponse, openBotToolFailure, openBotToolResult } from "./routine-tools";
import * as n16 from "./screen-capture";
import * as n17 from "./setting-links";
import { type AgentSidebar, handleSidebarTool, SIDEBAR_TOOL_NAMES } from "./sidebar-tools";
import { LOCAL_SKILL_TOOL_DEFINITIONS, type LocalSkillTools, runLocalSkillTool } from "./skill-tools";
import { isDynamicToolCall } from "./thread-items";
import { toolCallIdempotencyKey } from "./tool-call-idempotency";
import * as n18 from "./tool-catalog";
import { ToolOperationFailed, toolStep, toToolOperationFailed } from "./tool-operation";
import type { AgentBrowserHost } from "./turn-lifecycle";
import { unknownAgentMessage } from "./unknown-agent";
import { handleUpdateAgentsTool } from "./update-agents-tool";
import { READ_VIDEO_DEFAULT_FRAMES, readVideoToolSchema, type VideoReaderHost } from "./video-reader";
import { visualPageText } from "./visual-page-text";

export type { AgentFeedback, AgentMessageSteer, AgentServerClaims, FeedbackSendResult, FeedbackWithdrawResult, McpServerOwnerHooks, OpenBotToolRouterHooks } from "./openbot-tool-router-types";

const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;
const fail = openBotToolFailure;
const ok = openBotToolResult;

const logger = createOpenBotLogger("openbot-tool-router");
const rules = rustRules("coordinationRules");

function tf(op: string, fields: DynamicRecord = {}): BridgeValue {
  return bridgeValue({ op: `toolRouterFlow.${op}`, ...fields });
}

function tfr(op: string, fields: DynamicRecord = {}): DynamicRecord {
  const value = tf(op, fields);
  if (!isDynamicRecord(value)) {
    throw new Error("Native operation is unavailable.");
  }
  return value;
}

function tfs(op: string, fields: DynamicRecord = {}): string {
  const value = tf(op, fields);
  if (!isString(value)) {
    throw new Error("Native operation is unavailable.");
  }
  return value;
}

function tfb(op: string, fields: DynamicRecord = {}): boolean {
  return tf(op, fields) === true;
}

function tr<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `toolRouterLogic.${op}`, ...fields }))),
  );
}

function toolApproval(
  requestId: n4.RequestId,
  agentId: string,
  threadId: string,
  turnId: string,
  reason: string,
  fields: DynamicRecord = {},
): AgentApproval {
  return tr<AgentApproval>("approvalObject", { requestId, agentId, threadId, turnId, reason, ...fields });
}

function dm(value: unknown): BridgeValue {
  return tr<BridgeValue>("decodeMessage", { value });
}

function dms(value: unknown): string {
  const resolved = dm(value);
  if (!isString(resolved)) {
    throw new Error("Native operation is unavailable.");
  }
  return resolved;
}

function dmr(value: unknown): DynamicRecord {
  const resolved = dm(value);
  if (!isDynamicRecord(resolved)) {
    throw new Error("Native operation is unavailable.");
  }
  return resolved;
}

const tm = (fields: DynamicRecord): string => tfs("a", fields);
const fm = (fields: DynamicRecord): string => tfs("b", fields);

const secretKeyArgument = z.object({ key: z.string() });
const API_KEY_TOOLS: ReadonlySet<string> = new Set(agentTerms("apiKeyTools"));
const VAULT_ITEM_TOOLS: ReadonlySet<string> = new Set(agentTerms("vaultItemTools"));

const native = nativeAdapter("agent/openbot-tool-router");

function lowerCaseColor(color: string): AvatarColor {
  return native.read("text", { op: "lowerCaseColor", color });
}

const requestAborted = (signal: AbortSignal | undefined) =>
  Effect.callback<never>((resume) => {
    const abort = () => resume(Effect.interrupt);
    if (signal?.aborted) abort();
    else signal?.addEventListener("abort", abort, { once: true });
    return Effect.sync(() => signal?.removeEventListener("abort", abort));
  });

const AGENT_MEMORY_TOOLS: ReadonlySet<string> = new Set(agentTerms("agentMemoryTools"));
const LISTED_DESCRIPTION_LENGTH = 300;
const FEEDBACK_ERRORS = 5;
const FEEDBACK_ERROR_AGE_MS = 60 * 60 * 1000;
const FEEDBACK_ERROR_LENGTH = 280;
const FEEDBACK_ERROR_THREADS = 200;
const ROUTINE_RUN_TURNS = 200;

const feedbackLimitedNext = acpAgentCheckOps.feedbackLimitedNextNative;

const redactedPhone = (phone: n1.FeedbackPhone): n1.FeedbackPhone => ({
  platform: phone.platform,
  appVersion: redactText(phone.appVersion).slice(0, n1.FEEDBACK_LIMITS.fact),
  system: redactText(phone.system).slice(0, n1.FEEDBACK_LIMITS.fact),
  network: maskIdentifiers(redactText(phone.network)).slice(0, n1.FEEDBACK_LIMITS.fact),
  log: maskIdentifiers(redactText(phone.log)).slice(0, n1.FEEDBACK_LIMITS.phoneLog),
});

function feedbackForm(url: string, phoneReport: boolean, next: string, nextKey?: string): OpenBotToolResponse {
  const result = tfr("d", { url, phoneReport, next, nextKey: nextKey ?? "" });
  if (isString(result.fail)) {
    return fail(result.fail);
  }
  return ok(result.ok);
}

const isIssueNumber = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 1;

function captureFailure(failure: n16.ScreenCaptureFailed) {
  return fail(native.required.captureFailureNative(failure.reason));
}

const MAC_PERMISSION_NAMES: Record<MacPermissionId, string> = {
  "screen-recording": "Screen Recording",
  accessibility: "Accessibility",
};

function decodeStringArray(value: unknown): string[] {
  return tr<string[]>("decodeStringArray", { value });
}

function decodeRoutinePause(value: BridgeValue): { agentId: string; routineId: string; scheduledFor: string } | null {
  return tr("decodeRoutinePause", { value });
}

const releaseToolRouterStates = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "toolRouterState.drop", instance });
  } catch {
    return;
  }
});

type ToolRouterStatePayload = {
  instance?: number;
  threadId?: string;
  tool?: string;
  text?: string;
  at?: number;
  since?: number;
  maxPerThread?: number;
  maxThreads?: number;
  key?: string;
  maxKeys?: number;
  turnId?: string;
  state?: RoutineRunTurn;
  maxTurns?: number;
};

function callToolRouterState<T>(op: string, payload: ToolRouterStatePayload): T {
  const encoded = JSON.parse(JSON.stringify({ op, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(encoded)));
}

function createToolRouterState(owner: OpenBotToolRouter): number {
  const created = bridgeValue({ op: "toolRouterState.create" });
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseToolRouterStates.register(owner, created.instance);
  return created.instance;
}

export class OpenBotToolRouter {
  readonly #state = createToolRouterState(this);
  readonly #history: HistoryTools;
  readonly #store: AgentStore;
  readonly #mailbox: MailboxStore;
  readonly #mailboxSync: MailboxSync;
  readonly #conversation: ConversationRuntime;
  readonly #attention: AttentionRegistry;
  readonly #codexSubagentParent: (childThreadId: string) => CodexSubagentParent | undefined;
  readonly #browser: AgentBrowserHost;
  readonly #browserUploads: BrowserUploads;
  readonly #clientBrowser: ClientBrowser | null;
  readonly #fromChrome: (deliveryId: string) => boolean;
  readonly #attachments: AttachmentGateway;
  readonly #channels: ChannelService;
  readonly #messaging: MessagingThreads;
  readonly #hostedSites: HostedSiteCoordinator;
  readonly #routines: RoutineScheduler;
  readonly #memories: AgentMemories;
  readonly #waits: AgentWaits;
  readonly #tasks: AgentTasks;
  readonly #messagePins: MessagePins;
  readonly #drain: DrainScheduler;
  readonly #tables: AgentTables | null;
  readonly #sidebarLayout: AgentSidebar | null;
  readonly #libraryFolders: n11.AgentLibraryFolders | null;
  readonly #dashboard: AgentDashboard | null;
  readonly #localSkillTools: (() => LocalSkillTools) | undefined;
  readonly #routineFlowTools: (() => RoutineFlowTools) | undefined;
  readonly #workflowTools: (() => n5.WorkflowTools) | undefined;
  readonly #chosenTimezone: (() => string | null) | undefined;
  readonly #approvalAutomation: ApprovalAutomationPolicy;
  readonly #visualPreview: ChatVisualPreviewHost | null;
  readonly #setCommitCoAuthor: SetCommitCoAuthor | null;
  readonly #screenCapture: n16.ScreenCaptureHost | null;
  readonly #videoReader: VideoReaderHost | null;
  readonly #fitImage: ImageFitter | null;
  readonly #creditMediaTools: n9.CreditMediaTools | null;
  readonly #avatarDecoder: AvatarImageDecoder | null;
  readonly #mcpServers: n12.AgentMcpServers | null;
  readonly #marketplaceAppServer: (appId: string) => n12.MarketplaceAppServer | null;
  readonly #githubConnected: () => boolean;
  readonly #threadMissesGitHub: (threadId: string) => boolean;
  readonly #remoteChatContent: () => boolean;
  readonly #passwordManagerConnected: (manager: PasswordManagerId) => boolean;
  readonly #feedbackFacts: n1.FeedbackFacts | null;
  readonly #feedback: AgentFeedback | null;
  readonly #feedbackWithdrawal: FeedbackWithdrawal | null;
  readonly #serverClaims: AgentServerClaims | null;
  readonly #browserProfiles: () => n7.AgentBrowserProfiles | null;
  readonly #agentFolders: () => n6.AgentFolderGrants | null;
  readonly #crm: () => CrmHandle | null;
  readonly #crmAgentVisibleToMembers: (agentId: string) => boolean;
  readonly #personCanAdminister: (personId: string) => boolean;
  readonly #mcpServerOwners: McpServerOwnerHooks | null;
  readonly #apiKeys: AgentApiKeys | null;
  readonly #vaultItems: VaultItems | null;
  readonly #hooks: OpenBotToolRouterHooks;
  readonly #interruptTool: AgentInterruptTool;

  constructor(options: OpenBotToolRouterOptions) {
    this.#history = new HistoryTools({
      store: options.store,
      redact: options.hooks.redactMcpForAgent,
      capturedSteps: options.capturedSteps ?? (() => Effect.succeed(null)),
      pageText: (attachmentId) =>
        options.mailbox.resolveAttachment(attachmentId).pipe(
          Effect.flatMap((file) =>
            file ? Effect.tryPromise(() => readFile(file.path, "utf8")) : Effect.succeed(null),
          ),
          Effect.map((html) => (html === null ? null : visualPageText(html))),
          Effect.catch(() => Effect.succeed(null)),
        ),
      recentThreads: (agentId, after, limit, last) => options.tasks.recent(agentId, after, limit, last),
    });
    this.#store = options.store;
    this.#mailbox = options.mailbox;
    this.#mailboxSync = options.mailboxSync;
    this.#conversation = options.conversation;
    this.#attention = options.attention;
    this.#codexSubagentParent = options.codexSubagentParent ?? (() => undefined);
    this.#browser = options.browser;
    this.#browserUploads = options.browserUploads;
    this.#clientBrowser = options.clientBrowser ?? null;
    this.#fromChrome = options.fromChrome ?? (() => false);
    this.#attachments = options.attachments;
    this.#channels = options.channels;
    this.#messaging = options.messaging;
    this.#hostedSites = options.hostedSites;
    this.#routines = options.routines;
    this.#memories = options.memories;
    this.#waits = options.waits;
    this.#tasks = options.tasks;
    this.#messagePins = options.messagePins;
    this.#drain = options.drain;
    this.#tables = options.tables;
    this.#sidebarLayout = options.sidebarLayout;
    this.#libraryFolders = options.libraryFolders;
    this.#dashboard = options.dashboard ?? null;
    this.#localSkillTools = options.localSkillTools;
    this.#routineFlowTools = options.routineFlowTools;
    this.#workflowTools = options.workflowTools;
    this.#chosenTimezone = options.chosenTimezone;
    this.#approvalAutomation = options.approvalAutomation ?? NO_APPROVAL_AUTOMATION;
    this.#visualPreview = options.visualPreview ?? null;
    this.#setCommitCoAuthor = options.setCommitCoAuthor ?? null;
    this.#screenCapture = options.screenCapture ?? null;
    this.#videoReader = options.videoReader ?? null;
    this.#fitImage = options.fitImage ?? null;
    this.#creditMediaTools = options.creditMediaTools ?? null;
    this.#avatarDecoder = options.avatarDecoder ?? null;
    this.#mcpServers = options.mcpServers ?? null;
    this.#marketplaceAppServer = options.marketplaceAppServer ?? (() => null);
    this.#githubConnected = options.githubConnected ?? (() => false);
    this.#threadMissesGitHub = options.threadMissesGitHub ?? (() => false);
    this.#remoteChatContent = options.remoteChatContent ?? (() => true);
    this.#passwordManagerConnected = options.passwordManagerConnected ?? (() => false);
    this.#feedbackFacts = options.feedbackFacts ?? null;
    this.#feedback = options.feedback ?? null;
    this.#feedbackWithdrawal = options.feedbackWithdrawal ?? null;
    this.#serverClaims = options.serverClaims ?? null;
    this.#browserProfiles = options.browserProfiles ?? (() => null);
    this.#agentFolders = options.agentFolders ?? (() => null);
    this.#crm = options.crm ?? (() => null);
    this.#crmAgentVisibleToMembers = options.crmAgentVisibleToMembers ?? (() => true);
    this.#personCanAdminister = options.personCanAdminister ?? (() => true);
    this.#mcpServerOwners = options.mcpServerOwners ?? null;
    this.#apiKeys = options.apiKeys ?? null;
    this.#vaultItems = options.vaultItems ?? null;
    this.#hooks = options.hooks;
    this.#interruptTool = new AgentInterruptTool({
      store: options.store,
      mailbox: options.mailbox,
      mailboxSync: options.mailboxSync,
      conversation: options.conversation,
      channels: options.channels,
      drain: options.drain,
      hooks: {
        listAgents: () => options.hooks.listAgents(),
        interrupt: (agentId, turnId, mayStop) => options.hooks.interrupt(agentId, turnId, mayStop),
      },
    });
  }

  #asSubagentParent(params: n4.DynamicToolCallParams): n4.DynamicToolCallParams {
    if (this.#conversation.agentForThread(params.threadId)) return params;
    const parent = this.#codexSubagentParent(params.threadId);
    if (!parent || this.#conversation.agentForThread(parent.threadId) !== parent.agentId) return params;
    return { ...params, threadId: parent.threadId, turnId: parent.turnId };
  }

  readonly handle = Effect.fn("OpenBotToolRouter.handle")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
  ) {
    if (request.signal?.aborted) return;
    request.signal?.addEventListener(
      "abort",
      () => this.#attention.cancelRequest(client, request.id, request.signal?.reason === n4.PROVIDER_STOPPED_WAITING),
      { once: true },
    );
    const reportFailure = (error: unknown) =>
      Effect.sync(() => {
        if (client.running) {
          try {
            client.respondError(request.id, { code: -32603, message: String(error) });
          } catch {}
        }
        this.#hooks.emitError("server_request_failed", error);
      });
    return yield* Effect.gen({ self: this }, function* () {
      switch (request.method) {
        case "item/commandExecution/requestApproval":
          this.#attention.surfaceApproval(client, request, "command");
          return;
        case "item/fileChange/requestApproval":
          this.#attention.surfaceApproval(client, request, "file-change");
          return;
        case "item/permissions/requestApproval":
          this.#attention.surfaceApproval(client, request, "permissions");
          return;
        case "applyPatchApproval":
        case "execCommandApproval":
          this.#attention.surfaceLegacyApproval(client, request);
          return;
        case "item/tool/call": {
          if (!isDynamicToolCall(request.params)) throw new Error("Invalid dynamic tool request.");
          let params = this.#asSubagentParent(request.params);
          const fromSubagent = params.threadId !== request.params.threadId;
          if (params.namespace === "openbot") {
            const { threadId } = params;
            const invalid = (text = sourceText("error.agent.toolRequestInvalid")) => {
              const note = this.#deferredMcpNote(client, threadId);
              return note ? `${text} ${note}` : text;
            };
            if (params.tool === "tool_search" || params.tool === "tool_describe") {
              const agentId = this.#conversation.agentForThread(params.threadId);
              if (!agentId) throw new Error("The calling OpenBot agent is unknown.");
              let result: ReturnType<typeof n18.discoverTools>;
              try {
                this.#requireAgent(agentId);
                result = n18.discoverTools(params, client.provider);
              } catch (error) {
                client.respond(
                  request.id,
                  fail(
                    !(error instanceof n18.UnknownToolNamesError)
                      ? invalid()
                      : n18.mayNameMcpTool(error.names)
                        ? invalid(error.message)
                        : error.message,
                  ),
                );
                return;
              }
              if (n18.givesBrowserSchemas(result))
                callToolRouterState<boolean>("toolRouterState.browserSchemasAdd", {
                  instance: this.#state,
                  threadId: params.threadId,
                });
              const signIns = yield* this.#searchSignIns(agentId, params);
              if (request.signal?.aborted || !client.running) return;
              const deferredMcp =
                params.tool === "tool_search" ||
                ("notFound" in result && Array.isArray(result.notFound) && n18.mayNameMcpTool(result.notFound))
                  ? this.#deferredMcpNote(client, threadId)
                  : null;
              const found = deferredMcp ? { ...result, mcpTools: deferredMcp } : result;
              client.respond(request.id, ok(signIns.length > 0 ? { ...found, mcpServers: signIns } : found));
              return;
            }
            if (params.tool === "tool_call") {
              const resolved = n18.resolveDeferredTool(params, client.provider);
              if (!resolved) {
                const mcpResult = this.#runsHiddenMcpTools(client, params.threadId)
                  ? yield* this.#userMcpTool(client, request, params)
                  : null;
                if (request.signal?.aborted || !client.running) return;
                client.respond(
                  request.id,
                  mcpResult ??
                    fail(
                      n18.deferredCallArgumentsError(params, client.provider, () =>
                        this.#deferredMcpNote(client, threadId),
                      ) ?? invalid(),
                    ),
                );
                return;
              }
              const nullValue = n18.deferredNullValueError(resolved, client.provider);
              if (nullValue) {
                client.respond(request.id, fail(nullValue));
                return;
              }
              params = resolved;
            }
          }
          if (params.namespace === "openbot" && (params.tool === "history_search" || params.tool === "history_read")) {
            const scope = this.#conversation.historyScope(params.threadId, client);
            if (!scope || this.#channels.store.channelForThread(scope.threadId)) {
              client.respond(request.id, fail(sourceText("error.agent.historyUnavailable")));
              return;
            }
            const mainThreadId = this.#store.list().find((agent) => agent.id === scope.agentId)?.threadId ?? null;
            const ownsThread = (threadId: string) => {
              const task = this.#tasks.taskForThread(threadId);
              return threadId === mainThreadId || (task !== null && this.#tasks.has(scope.agentId, task));
            };
            const ownConversation = ownsThread(scope.threadId);
            const argsRecord = n4.isRecord(params.arguments) ? params.arguments : null;
            const taskId = argsRecord ? argsRecord.taskId : undefined;
            const cursorThreadId =
              taskId === undefined && ownConversation && argsRecord
                ? historyCursorThread(params.tool === "history_read" ? argsRecord.before : argsRecord.cursor)
                : null;
            const taskString = typeof taskId === "string" ? taskId : null;
            const taskOwned =
              taskString !== null && taskString !== MAIN_CHAT_TASK_ID && this.#tasks.has(scope.agentId, taskString);
            const plan = tr<
              | { fail: "historyUnavailable" | "threadNotFound" }
              | {
                  fail: null;
                  mode: "browse" | "searchAll" | "readsOne" | "call";
                  targetThreadId: string | null;
                  limit: number | null;
                }
            >("historyPlan", {
              tool: params.tool,
              scopeThreadId: scope.threadId,
              mainThreadId,
              taskIdPresent: taskId !== undefined,
              taskIsMain: taskId === MAIN_CHAT_TASK_ID,
              taskOwned,
              taskThreadId:
                taskOwned && taskString !== null ? this.#tasks.require(scope.agentId, taskString).threadId : null,
              ownConversation,
              cursorThreadId,
              cursorOwn: cursorThreadId !== null && ownsThread(cursorThreadId),
              browse: isHistoryBrowse(params.tool, params.arguments),
              args: argsRecord,
            });
            if (plan.fail !== null) {
              if (plan.fail === "historyUnavailable") {
                client.respond(request.id, fail(sourceText("error.agent.historyUnavailable")));
              } else {
                client.respond(request.id, fail(sourceText("error.backend.threadNotFound")));
              }
              return;
            }
            const targetThreadId = plan.targetThreadId ?? scope.threadId;
            const history =
              plan.mode === "browse"
                ? this.#history.threads(scope.agentId, scope.threadId, params.arguments)
                : plan.mode === "searchAll"
                  ? this.#history.searchAll(scope.agentId, scope.threadId, params.arguments)
                  : plan.mode === "readsOne"
                    ? this.#history.call(scope.agentId, targetThreadId, "history_read", {
                        ...(plan.limit === null ? {} : { limit: plan.limit }),
                      })
                    : this.#history.call(scope.agentId, targetThreadId, params.tool, params.arguments);
            const historyFailure = (error: unknown) =>
              Effect.sync(() => {
                if (error instanceof z.ZodError) {
                  const detail = error.issues
                    .map((issue) => `${issue.path.join(".") || "arguments"}: ${issue.message}`)
                    .join(" ");
                  return fail(sourceText("error.agent.historyArgumentsInvalid", { detail }));
                }
                logger.warn("An OpenBot history tool failed.", { tool: params.tool, error: toLogValue(error) });
                return fail(sourceText("error.agent.historyUnavailable"));
              });
            const result = yield* history.pipe(
              Effect.catch((failure) => historyFailure(failure.cause)),
              Effect.catchDefect(historyFailure),
            );
            const currentScope = this.#conversation.historyScope(params.threadId, client);
            if (!request.signal?.aborted && client.running) {
              client.respond(
                request.id,
                currentScope?.threadId === scope.threadId ? result : fail(sourceText("error.agent.historyUnavailable")),
              );
            }
            return;
          }
          const toolRequest: n4.AppServerRequest & { params: n4.DynamicToolCallParams } = {
            ...request,
            params,
            ...(fromSubagent ? { subagent: true as const } : {}),
          };
          if (toolRequest.params.namespace === OPENBOT_BROWSER_NAMESPACE) {
            const agentId = this.#conversation.agentForThread(toolRequest.params.threadId);
            if (!agentId) throw new Error("The browsing OpenBot agent is unknown.");
            const channelRefusal = this.#channelBrowserRefusal(
              this.#conversation.publicThreadId(agentId, toolRequest.params.threadId),
              agentId,
            );
            if (channelRefusal) {
              client.respond(toolRequest.id, channelRefusal);
              return;
            }
            const callArgs = repairBrowserToolInput(toolRequest.params.tool, toolRequest.params.arguments).value;
            if (isClientBrowserCall(toolRequest.params.tool, callArgs)) {
              const signal = toolRequest.signal;
              if (signal?.aborted) return;
              const agent = this.#conversation.requireKnownAgent(agentId);
              const result = yield* runClientBrowserTool(
                this.#clientBrowser,
                this.#chromeRequesters(agentId, toolRequest.params.turnId),
                { id: agentId, name: agent.name },
                toolRequest.params.tool,
                callArgs,
              ).pipe(
                Effect.flatMap((chromeResult) =>
                  toolRequest.params.tool === "screenshot"
                    ? saveBrowserScreenshot(() => agent.workspacePath, callArgs, chromeResult)
                    : Effect.succeed(chromeResult),
                ),
                Effect.raceFirst(requestAborted(signal)),
              );
              if (signal?.aborted || !client.running) return;
              client.respond(toolRequest.id, this.#withBrowserPrimer(toolRequest.params.threadId, result));
              return;
            }
            if (this.#vaultItems && VAULT_ITEM_TOOLS.has(toolRequest.params.tool)) yield* this.#vaultItems.reload();
            if (toolRequest.params.tool === "request_takeover" || toolRequest.params.tool === "submit_secret") {
              const result = yield* this.#attention.surfaceBrowserTakeover(client, toolRequest);
              if (client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (toolRequest.params.tool === "request_vault_item") {
              const result = yield* this.#attention.requestVaultItem(client, toolRequest, {
                ...toolRequest.params,
                threadId: this.#conversation.publicThreadId(agentId, toolRequest.params.threadId),
                ownerAgentId: agentId,
              });
              if (result && client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (toolRequest.params.tool === "request_near_payment") {
              const result = yield* this.#attention.requestNearPayment(client, toolRequest, {
                ...toolRequest.params,
                threadId: this.#conversation.publicThreadId(agentId, toolRequest.params.threadId),
                ownerAgentId: agentId,
              });
              if (client.running && !toolRequest.signal?.aborted) client.respond(toolRequest.id, result);
              return;
            }
            const browserParams = {
              ...toolRequest.params,
              threadId: this.#conversation.publicThreadId(agentId, toolRequest.params.threadId),
              ownerAgentId: agentId,
            };
            const callTabId = n4.isRecord(callArgs) && isString(callArgs.tabId) ? callArgs.tabId : undefined;
            if (this.#attention.browserTakeoverBlocks(agentId, browserParams.threadId, callTabId)) {
              client.respond(toolRequest.id, {
                success: false,
                contentItems: [{ type: "inputText", text: n15.BROWSER_TAKEOVER_BLOCKS_TOOLS }],
              });
              return;
            }
            const userControl = (tabId: string) =>
              this.#browser.awaitUserControlRelease(tabId).pipe(Effect.as(n15.browserUserControlResult()));
            const operation = Effect.gen({ self: this }, function* () {
              const heldTabId = this.#browser.userControlTabFor(browserParams);
              if (heldTabId) return yield* userControl(heldTabId);
              switch (browserParams.tool) {
                case "upload_files":
                  return yield* this.#browserUploads.uploadFiles(agentId, browserParams);
                case "list_logins":
                  return yield* this.#attention.listVaultLogins(browserParams);
                case "list_vault_items":
                  return yield* this.#attention.listVaultItems(browserParams);
                case "save_vault_item":
                  return yield* this.#attention.saveVaultItem(browserParams, () =>
                    this.#requestedByPerson(agentId, browserParams.turnId, browserParams.threadId),
                  );
                case "delete_vault_item":
                  return yield* this.#attention.deleteVaultItem(browserParams);
                case "request_link_payment":
                  return yield* this.#attention.requestLinkPayment(browserParams);
                default: {
                  const linkVault = yield* this.#attention.linkCardVault(client, toolRequest, browserParams);
                  if (linkVault && !("secret" in linkVault)) return linkVault;
                  const result = yield* this.#browser.handleDynamicTool(browserParams, {
                    onUserControl: userControl,
                    cardVault: linkVault ?? this.#attention.cardVault(client, toolRequest, browserParams),
                  });
                  if (browserParams.tool === "list_tabs") {
                    return withClientTabs(
                      result,
                      this.#clientBrowser,
                      this.#chromeRequesters(agentId, browserParams.turnId),
                    );
                  }
                  if (browserParams.tool !== "screenshot") return result;
                  const workspacePath = () => this.#conversation.requireKnownAgent(agentId).workspacePath;
                  return yield* saveBrowserScreenshot(workspacePath, browserParams.arguments, result);
                }
              }
            });
            const signal = toolRequest.signal;
            if (signal?.aborted) return;
            const result = yield* operation.pipe(
              Effect.raceFirst(requestAborted(signal)),
              Effect.onInterrupt(() =>
                Effect.sync(() => this.#browser.endControl(browserParams.threadId, browserParams.turnId)),
              ),
            );
            if (signal?.aborted || !client.running) return;
            client.respond(toolRequest.id, this.#withBrowserPrimer(toolRequest.params.threadId, result));
            return;
          }
          if (toolRequest.params.namespace === "openbot") {
            if (toolRequest.params.tool === "ask_user") {
              this.#attention.surfaceDynamicPrompt(client, toolRequest);
              return;
            }
            if (toolRequest.params.tool === "ask_ui") {
              this.#askUi(client, toolRequest, toolRequest.params);
              return;
            }
            if (toolRequest.params.tool === "acknowledge_request") {
              this.#acknowledgeRequest(client, toolRequest, toolRequest.params);
              return;
            }
            if (isHostedSiteMutationTool(toolRequest.params.tool)) {
              yield* this.#attention.surfaceHostedSiteApproval(
                client,
                toolRequest,
                toolRequest.params,
                toolRequest.params.tool,
              );
              return;
            }
            if (toolRequest.params.tool === "capture_screen" || toolRequest.params.tool === "list_capture_sources") {
              const result = yield* this.#screenCaptureTool(client, toolRequest, toolRequest.params);
              if (!toolRequest.signal?.aborted && client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (toolRequest.params.tool === "request_location") {
              const result = this.#locationTool(client, toolRequest, toolRequest.params);
              if (result && !toolRequest.signal?.aborted && client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (API_KEY_TOOLS.has(toolRequest.params.tool)) {
              const result = yield* this.#apiKeyTool(client, toolRequest, toolRequest.params);
              if (result && !toolRequest.signal?.aborted && client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (n9.CREDIT_MEDIA_TOOL_NAMES.has(toolRequest.params.tool)) {
              if (toolRequest.signal?.aborted) return;
              const result = yield* this.#creditMediaTool(client, toolRequest, toolRequest.params).pipe(
                Effect.raceFirst(requestAborted(toolRequest.signal)),
              );
              if (!result.success)
                this.#rememberToolFailure(toolRequest.params.threadId, toolRequest.params.tool, result);
              if (!toolRequest.signal?.aborted && client.running) client.respond(toolRequest.id, result);
              return;
            }
            if (n12.isMcpServerTool(toolRequest.params.tool)) {
              const result = yield* this.#mcpServerTool(client, toolRequest, toolRequest.params);
              if (!toolRequest.signal?.aborted && client.running) client.respond(toolRequest.id, result);
              return;
            }
            const tool = toolRequest.params.tool;
            const correctableFailure = (error: unknown) =>
              Effect.sync(() => {
                const message = this.#hooks.redactMcp(
                  n8.CHANNEL_AGENT_TOOL_NAMES.has(tool)
                    ? n8.channelAgentToolErrorMessage(tool, error)
                    : n14.profileAgentToolErrorMessage(tool, error),
                );
                if (!(error instanceof z.ZodError)) logger.warn("An OpenBot tool failed.", { tool, error: message });
                return fail(message);
              });
            const handling = toolHandling(tool);
            const correctableTool =
              n14.PROFILE_TOOL_NAMES.has(tool) ||
              n8.CHANNEL_AGENT_TOOL_NAMES.has(tool) ||
              SIDEBAR_TOOL_NAMES.has(tool) ||
              handling.correctable;
            const correctable = (cause: unknown) =>
              correctableTool ||
              ((n5.WORKFLOW_TOOL_NAMES.has(tool) || CRM_TOOL_NAMES.has(tool)) && cause instanceof z.ZodError);
            const response = this.#handleOpenBotTool(client, toolRequest, toolRequest.params).pipe(
              Effect.catch((failure) =>
                correctable(failure.cause) ? correctableFailure(failure.cause) : Effect.fail(failure),
              ),
              Effect.catchDefect((defect) => (correctable(defect) ? correctableFailure(defect) : Effect.die(defect))),
              Effect.map((result) =>
                this.#attention.takeOwnerCardHandOver(toolRequest.id) ? n15.ownerCardWaitingResult(tool) : result,
              ),
              Effect.tap((result) =>
                Effect.sync(() => {
                  if (!result.success) this.#rememberToolFailure(toolRequest.params.threadId, tool, result);
                  client.respond(toolRequest.id, result);
                }),
              ),
            );
            if (handling.uninterruptible) yield* Effect.uninterruptible(response);
            else if (handling.abortable) {
              if (toolRequest.signal?.aborted) return;
              yield* response.pipe(Effect.raceFirst(requestAborted(toolRequest.signal)));
            } else yield* response;
            return;
          }
          throw new Error(`Unsupported dynamic tool namespace: ${toolRequest.params.namespace}`);
        }
        case "item/tool/requestUserInput":
          this.#attention.surfacePrompt(client, request);
          return;
        case "mcpServer/elicitation/request":
          this.#attention.surfaceMcpElicitation(client, request);
          return;
        case "currentTime/read":
          client.respond(request.id, { currentTimeAt: Math.floor(Date.now() / 1_000) });
          return;
        default:
          client.respondError(request.id, {
            code: -32601,
            message: `OpenBot does not implement server request ${request.method}.`,
          });
      }
    }).pipe(
      Effect.catch((failure) => reportFailure(failure.cause)),
      Effect.catchDefect(reportFailure),
    );
  }).bind(this);

  #deferredMcpNote(client: AgentClient, threadId: string): string | null {
    if (client.deferredMcpTools?.(threadId)) return n18.DEFERRED_MCP_NOTE;
    if (client.provider === "opencode") {
      return openCodeMcpServers(this.#mcpServers?.list() ?? []).length > 0 ? n18.OPENCODE_DEFERRED_MCP_NOTE : null;
    }
    if (this.#runsHiddenMcpTools(client, threadId)) {
      const agentId = this.#conversation.agentForThread(threadId);
      return agentId && (this.#mcpServers?.forAgent(agentId).length ?? 0) > 0
        ? n18.ANTIGRAVITY_DEFERRED_MCP_NOTE
        : null;
    }
    if (client.provider !== "codex") return null;
    return codexDeferredMcpServers(this.#mcpServers?.list() ?? []).length > 0 ? n18.CODEX_DEFERRED_MCP_NOTE : null;
  }

  #runsHiddenMcpTools(client: AgentClient, threadId: string): boolean {
    const agentId = this.#conversation.agentForThread(threadId);
    return n12.mcpToolCallFallback(client, agentId ? this.#store.get(agentId)?.model : undefined);
  }

  readonly #userMcpTool = Effect.fn("OpenBotToolRouter.userMcpTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const servers = this.#mcpServers;
    const agentId = this.#conversation.agentForThread(params.threadId);
    const call = n18.deferredCall(params);
    const found = servers && agentId && call ? n12.findAgentMcpTool(servers.forAgent(agentId), call.name) : null;
    if (!servers || !agentId || !call || !found) return null;
    const computerUse = found.config.id === COMPUTER_USE_MCP_SERVER_ID;
    if (computerUse && client.relaysMcpServer?.(params.threadId, found.config) !== true) return null;
    const decision = yield* this.#attention
      .awaitToolApproval(
        client,
        request,
        toolApproval(
          request.id,
          agentId,
          this.#conversation.publicThreadId(agentId, params.threadId),
          params.turnId,
          sourceText("status.agent.mcpToolCall", { tool: found.tool, name: found.config.name }),
        ),
      )
      .pipe(Effect.catch(() => Effect.succeed("cancel" as const)));
    if (decision !== "accept") return fail(sourceText("error.agent.mcpToolDeclined"));
    const relayed =
      client.callRelayedMcpTool?.(params.threadId, found.config, found.tool, call.arguments) ?? Effect.succeed(null);
    const outcome = yield* Effect.result(
      relayed.pipe(
        Effect.flatMap((answer) =>
          answer
            ? Effect.succeed(answer)
            : computerUse
              ? Effect.succeed({ error: sourceText("error.backend.mcpServerStoppedDuringCall") })
              : servers.callTool(found.config, found.tool, call.arguments),
        ),
      ),
    ).pipe(Effect.raceFirst(requestAborted(request.signal)));
    if (Result.isFailure(outcome)) {
      return fail(servers.redact(n14.profileToolErrorMessage(outcome.failure.cause)));
    }
    return "error" in outcome.success
      ? fail(servers.redact(outcome.success.error))
      : n12.mcpToolCallResponse(outcome.success.result);
  });

  #askUi(client: AgentClient, request: n4.AppServerRequest, params: n4.DynamicToolCallParams): void {
    const refuse = (message: string) => client.respond(request.id, fail(message));
    const parsed = n3.askUiToolSchema.safeParse(params.arguments);
    const spec = parsed.success ? normalizeUiBlockSpec(parsed.data.block) : null;
    const blockId = parsed.success ? (parsed.data.blockId ?? randomUUID()) : "";
    const outcome = tfr("f", {
      parseOk: parsed.success,
      specPresent: spec !== null,
      blockIdValid: parsed.success && isUiBlockId(blockId),
    });
    if (outcome.parseFail === true && !parsed.success) {
      refuse(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
      return;
    }
    if (outcome.fail !== undefined) {
      refuse(dms(outcome.fail));
      return;
    }
    if (!spec || !isUiBlockId(blockId)) {
      refuse(tm({ key: "askUiInvalidBlock" }));
      return;
    }
    this.#attention.surfaceUiBlock(client, request, { blockId, spec });
  }

  #locationTool(client: AgentClient, request: n4.AppServerRequest, params: n4.DynamicToolCallParams) {
    const agentId = this.#conversation.agentForThread(params.threadId);
    const parsed = n3.requestLocationToolSchema.safeParse(params.arguments);
    const threadId = agentId ? this.#conversation.publicThreadId(agentId, params.threadId) : params.threadId;
    const spec = parsed.success ? n15.locationFormSpec(parsed.data.reason) : null;
    const outcome = tfr("g", {
      agentFound: agentId !== undefined,
      parseOk: parsed.success,
      linkPresent: agentId !== undefined && parsed.success && Boolean(this.#messaging.store.linkForThread(threadId)),
      channelPresent:
        agentId !== undefined && parsed.success && Boolean(this.#channels.store.channelForThread(threadId)),
      specPresent: spec !== null,
    });
    if (outcome.die !== undefined) {
      throw new Error(dms(outcome.die));
    }
    if (outcome.parseFail === true && !parsed.success) {
      return fail(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
    }
    if (outcome.fail !== undefined) {
      return fail(dms(outcome.fail));
    }
    if (!spec) {
      return fail(tm({ key: "locationNoSpec" }));
    }
    this.#attention.surfaceUiBlock(client, request, { blockId: randomUUID(), spec, location: true });
    return null;
  }

  readonly #apiKeyTool = Effect.fn("OpenBotToolRouter.apiKeyTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const agentId = this.#conversation.agentForThread(params.threadId);
    if (!agentId) throw new Error("The calling OpenBot agent is unknown.");
    const apiKeys = this.#apiKeys;
    if (!apiKeys) return fail(tm({ key: "apiKeyNoSave" }));
    if (this.#vaultItems) yield* this.#vaultItems.reload();
    const failed = (failure: { cause: unknown }) =>
      Effect.succeed(
        fail(failure.cause instanceof Error ? failure.cause.message : sourceText("error.backend.apiKeySaveFailed")),
      );
    if (params.tool === "list_api_keys") {
      return yield* apiKeys.list(agentId).pipe(
        Effect.map((keys) => ok({ keys })),
        Effect.catch((failure) =>
          Effect.sync(() => {
            logger.warn("Unable to list the saved API keys of an agent", { error: apiKeyFailureLog(failure) });
            return fail(sourceText("error.backend.apiKeyListFailed"));
          }),
        ),
      );
    }
    if (params.tool === "remove_api_key") {
      const parsed = n3.removeApiKeyToolSchema.safeParse(params.arguments);
      if (!parsed.success) return fail(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
      const { name } = parsed.data;
      return yield* apiKeys.remove(agentId, name).pipe(
        Effect.map((removed) => {
          const outcome = tfr("h", {
            name,
            removed,
            vaultHas: Boolean(this.#vaultItems?.apiKeys(agentId).some((key) => key.name === name)),
          });
          return outcome.fail !== undefined ? fail(dms(outcome.fail)) : ok(dm(outcome.ok));
        }),
        Effect.catch(failed),
      );
    }
    if (params.tool === "save_api_key") return yield* this.#saveApiKey(apiKeys, agentId, params);
    const parsed = n3.requestApiKeyToolSchema.safeParse(params.arguments);
    if (!parsed.success) return fail(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
    if (this.#messaging.store.linkForThread(this.#conversation.publicThreadId(agentId, params.threadId))) {
      const keys = yield* apiKeys.list(agentId).pipe(Effect.catch(() => Effect.succeed<SavedApiKey[]>([])));
      const outcome = tfr("i", { name: parsed.data.name, keys });
      return outcome.fail !== undefined ? fail(dms(outcome.fail)) : ok(dm(outcome.ok));
    }
    const vault = this.#vaultItems?.ready() === true;
    const spec = n15.apiKeyFormSpec({ ...parsed.data, vault });
    if (!spec) return fail(tm({ key: "apiKeyFormTooLong" }));
    this.#attention.surfaceUiBlock(client, request, {
      blockId: randomUUID(),
      spec,
      apiKey: { name: parsed.data.name, vault },
    });
    return null;
  });

  readonly #saveApiKey = Effect.fn("OpenBotToolRouter.saveApiKey")(function* (
    this: OpenBotToolRouter,
    apiKeys: AgentApiKeys,
    agentId: string,
    params: n4.DynamicToolCallParams,
  ) {
    const raw = secretKeyArgument.safeParse(params.arguments);
    if (raw.success) registerSecretValue(raw.data.key);
    const parsed = n3.saveApiKeyToolSchema.safeParse(params.arguments);
    if (!parsed.success) return fail(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
    const { name, key, notes } = parsed.data;
    const threadId = this.#conversation.publicThreadId(agentId, params.threadId);
    if (this.#messaging.store.linkForThread(threadId)) return fail(tm({ key: "saveKeyExternal" }));
    const channelId = this.#channels.store.channelForThread(threadId);
    if (channelId) {
      if (
        !(yield* this.#channels
          .localRequestHolds(channelId, agentId, params.turnId, key)
          .pipe(Effect.catch(() => Effect.succeed(false))))
      ) {
        return fail(tm({ key: "saveKeyChannelLocalOnly" }));
      }
      const existing = yield* Effect.result(apiKeys.list(agentId));
      if (Result.isFailure(existing) || existing.success.some((entry) => entry.name === name)) {
        return fail(tm({ key: "saveKeyChannelNewName", name }));
      }
    } else if (!this.#requestedByPerson(agentId, params.turnId, threadId)) {
      return fail(tm({ key: "saveKeyPersonOnly" }));
    }
    const vault = this.#vaultItems;
    if (!vault?.ready()) return fail(vaultClosedText(vault?.status()));
    const agentName = this.#store.list().find((candidate) => candidate.id === agentId)?.name;
    const saved = yield* Effect.result(vault.saveApiKey({ name, key, notes }, { id: agentId, name: agentName }, false));
    if (Result.isFailure(saved)) {
      const { cause } = saved.failure;
      logger.warn("Unable to save an API key in the Vault for an agent", { error: toLogValue(cause) });
      return fail(
        cause instanceof Error && !("code" in cause) ? cause.message : sourceText("error.backend.apiKeySaveFailed"),
      );
    }
    this.postVaultNote(
      agentId,
      threadId,
      params.turnId,
      sourceText(saved.success.created ? "status.agent.vaultAdded" : "status.agent.vaultUpdated", {
        name: saved.success.name,
      }),
    );
    const removed = yield* Effect.result(apiKeys.remove(agentId, name));
    if (Result.isFailure(removed)) {
      logger.warn("Unable to delete an agent's own API key after a Vault save", {
        error: toLogValue(removed.failure.cause),
      });
      return fail(tm({ key: "saveKeyVaultDeleteFail", name }));
    }
    const keys = yield* apiKeys.list(agentId).pipe(Effect.catch(() => Effect.succeed<SavedApiKey[]>([])));
    const path = keys.find((entry) => entry.name === name)?.path ?? null;
    const status = saved.success.created ? "added" : "updated";
    const servers = (this.#mcpServers?.list() ?? []).map((config) =>
      config.transport === "stdio"
        ? { transport: config.transport, name: config.name, env: config.env.map((pair) => ({ key: pair.key })) }
        : { transport: config.transport },
    );
    const outcome = tfr("j", { name, status, path, servers });
    return ok(dm(outcome.ok));
  });

  #acknowledgeRequest(client: AgentClient, request: n4.AppServerRequest, params: n4.DynamicToolCallParams): void {
    const refuse = (message: string) => client.respond(request.id, fail(message));
    const agentId = this.#conversation.agentForThread(params.threadId);
    const agent = agentId ? this.#store.list().find((candidate) => candidate.id === agentId) : undefined;
    const defaults = this.#store.agentDefaults();
    const threadId = agent ? this.#conversation.publicThreadId(agent.id, params.threadId) : params.threadId;
    const parsed = n3.acknowledgeRequestToolSchema.safeParse(params.arguments);
    const spec = parsed.success
      ? normalizeUiBlockSpec(tf("k", { data: parsed.data, actions: n3.ACKNOWLEDGE_REQUEST_ACTIONS }))
      : null;
    const outcome = tfr("l", {
      hasAgent: agent !== undefined,
      quickAckEnabled: agent !== undefined && agentQuickAcknowledgementEnabled(agent, defaults),
      hasMessagingLink: agent !== undefined && Boolean(this.#messaging.store.linkForThread(threadId)),
      requestedOnlyByTeammates: agent !== undefined && this.#requestedOnlyByTeammates(agent.id, params.turnId),
      parseOk: parsed.success,
      specPresent: spec !== null,
    });
    if (outcome.parseFail === true && !parsed.success) {
      refuse(`${z.prettifyError(parsed.error)}\nCorrect the arguments and retry.`);
      return;
    }
    if (outcome.fail !== undefined) {
      refuse(dms(outcome.fail));
      return;
    }
    if (outcome.proceed === true && spec) {
      this.#attention.surfaceUiBlock(
        client,
        request,
        { blockId: randomUUID(), spec },
        defaults.planStartAfterMs === null
          ? undefined
          : { actionId: n3.ACKNOWLEDGE_REQUEST_ACTIONS.start, afterMs: defaults.planStartAfterMs },
      );
    }
  }

  readonly #sendFeedback = Effect.fn("OpenBotToolRouter.sendFeedback")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
  ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
    const args = params.arguments;
    if (!n4.isRecord(args) || !isString(args.title) || !isString(args.text)) {
      throw new Error("title and text must be strings.");
    }
    const text = (value: unknown) =>
      isString(value) && value.trim() ? redactText(value.trim()).slice(0, n1.FEEDBACK_LIMITS.text) : "";
    const title = redactText(args.title.replace(/\s+/g, " ").trim()).slice(0, n1.FEEDBACK_LIMITS.title);
    if (!title || !text(args.text)) return fail(fm({ key: "empty" }));
    const idea = args.kind === "idea";
    const agent = this.#requireAgent(senderAgentId);
    const { provider } = agent;
    const providerVersion = this.#hooks.providerVersion(provider) ?? "";
    const facts = this.#feedbackFacts ?? { platform: n1.bugReportPlatform(process.platform) };
    const prepared = tr<{
      idea: boolean;
      surface: "Desktop app" | "Web app" | "Phone app" | null;
      phoneReport: boolean;
      sameAs: number | null;
      foundBy: "user" | "agent";
      bug: Parameters<typeof n1.bugReportFormUrl>[1];
      feature: Parameters<typeof n1.featureRequestFormUrl>[0];
    }>("feedbackPrepare", {
      kind: idea ? "idea" : "bug",
      title,
      description: text(args.text),
      reproduction: text(args.details),
      area: args.area ?? null,
      severity: args.severity ?? null,
      type: args.type ?? null,
      surface: args.surface ?? null,
      sameAs: args.same_as ?? null,
      foundBy: args.found_by ?? null,
    });
    const phoneReport = prepared.phoneReport;
    const form = (next: string, phone?: n1.FeedbackPhone, nextKey?: string) =>
      feedbackForm(
        idea
          ? n1.featureRequestFormUrl(prepared.feature)
          : phoneReport
            ? n1.mobileBugReportFormUrl(prepared.bug, phone, facts)
            : n1.bugReportFormUrl(facts, {
                ...prepared.bug,
                provider,
                ...(providerVersion ? { providerVersion } : {}),
              }),
        phoneReport,
        next,
        nextKey,
      );
    const sender = this.#feedback;
    if (!sender || !facts.version || !facts.os) return form("", undefined, "gift");
    const sameAs = prepared.sameAs;
    const feedback = n1.parseFeedback(
      tr("feedbackInput", {
        idea,
        bug: prepared.bug,
        feature: prepared.feature,
        platform: facts.platform,
        builtFromSource: facts.builtFromSource === true,
        version: facts.version,
        os: facts.os,
        providerFacts: n1.bugReportProviderFacts(provider, providerVersion),
        model: String(agent.model).slice(0, n1.FEEDBACK_LIMITS.fact),
        effort: String(agent.reasoningEffort).slice(0, n1.FEEDBACK_LIMITS.fact),
        host: facts.host ?? null,
        surface: prepared.surface,
        foundBy: prepared.foundBy,
        recentErrors: this.#recentErrors(senderAgentId, params.threadId, params.turnId),
        sameAs,
      }),
    );
    if (!feedback) return fail(fm({ key: "empty" }));
    if (!this.#requestedByPerson(senderAgentId, params.turnId, params.threadId)) {
      return fail(fm({ key: "personOnly" }));
    }
    if (!sender.signedIn()) return form("", undefined, "signedOut");
    const searchKey = `${senderAgentId}\n${params.turnId}`;
    if (
      sameAs === null &&
      !callToolRouterState<boolean>("toolRouterState.feedbackSearchedHas", {
        instance: this.#state,
        key: searchKey,
      })
    ) {
      const similar = yield* sender.similar(feedback.title);
      if (similar.length > 0) {
        callToolRouterState<null>("toolRouterState.feedbackSearchedAdd", {
          instance: this.#state,
          key: searchKey,
          maxKeys: FEEDBACK_ERROR_THREADS,
        });
        return ok({ status: "similar", issues: similar, next: fm({ key: "similar" }) });
      }
    }
    const approval = tr<AgentApproval>("feedbackApprovalObject", {
      requestId: request.id,
      agentId: senderAgentId,
      threadId: this.#conversation.publicThreadId(senderAgentId, params.threadId),
      turnId: params.turnId,
      idea,
      phoneReport,
      command: n1.feedbackPreview(feedback, {
        recentErrors: sourceText("status.agent.feedbackRecentErrors"),
        sameAs: (issue) => sourceText("status.agent.feedbackSameAs", { issue: String(issue) }),
      }),
    });
    const answer = phoneReport
      ? yield* this.#attention.awaitPhoneFeedbackApproval(client, request, approval)
      : {
          decision: yield* this.#attention.awaitToolApproval(client, request, approval, {
            ownerOnly: true,
            callAgain: true,
          }),
        };
    if (answer.decision !== "accept") {
      return ok(tfr("q", { decision: answer.decision === "cancel" ? "cancel" : "decline", phoneReport }).ok);
    }
    const phone = "phone" in answer && answer.phone ? redactedPhone(answer.phone) : undefined;
    const report = feedback.kind === "bug" && phone ? n1.withFeedbackPhone(feedback, phone) : feedback;
    if (n1.feedbackLacksPhone(report)) return fail(fm({ key: "noPhone" }));
    const sent = yield* Effect.result(sender.send(report));
    if (Result.isFailure(sent)) {
      logger.warn("Feedback could not be sent.", { error: toLogValue(sent.failure.cause) });
      return form("", phone, "sendFailed");
    }
    if (sent.success.status === "signedOut") return form("", phone, "signedOut");
    if (sent.success.status === "limited") {
      logger.warn("The account service limits feedback for this account.", {
        daily: sent.success.daily,
        retryAfterSeconds: sent.success.retryAfterSeconds,
      });
      return form(feedbackLimitedNext(sent.success), phone);
    }
    const issue = sent.success;
    const card = yield* Effect.result(
      toolStep(() =>
        this.#postSystemCard(
          senderAgentId,
          this.#conversation.publicThreadId(senderAgentId, params.threadId),
          params.turnId,
          {
            itemType: n1.feedbackSentItemType(issue.number),
            text: sourceText("status.agent.feedbackSent", { title: feedback.title }),
            eventType: "feedback.sent",
            detail: {},
          },
        ),
      ),
    );
    if (Result.isFailure(card))
      logger.warn("The feedback card could not be added.", { error: toLogValue(card.failure.cause) });
    return ok(
      tfr("r", {
        comment: Boolean(issue.comment),
        cardFailed: Result.isFailure(card),
        url: issue.url,
        number: issue.number,
      }).ok,
    );
  });

  readonly #withdrawFeedback = Effect.fn("OpenBotToolRouter.withdrawFeedback")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
  ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
    const issue = n4.isRecord(params.arguments) ? params.arguments.issue : undefined;
    const withdrawal = this.#feedbackWithdrawal;
    const precheck = tfr("s", {
      issueValid: isIssueNumber(issue),
      hasWithdrawal: withdrawal !== null,
      signedIn: this.#feedback?.signedIn() === true,
      person: this.#requestedByPerson(senderAgentId, params.turnId, params.threadId),
    });
    if (precheck.fail !== undefined) {
      return fail(dms(precheck.fail));
    }
    if (!isIssueNumber(issue) || !withdrawal) {
      return fail(fm({ key: "withdrawIssue" }));
    }
    const threadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
    const decision = yield* this.#attention.awaitToolApproval(
      client,
      request,
      toolApproval(
        request.id,
        senderAgentId,
        threadId,
        params.turnId,
        sourceText("status.agent.feedbackWithdrawReason"),
        { command: sourceText("status.agent.feedbackWithdrawCommand", { issue: String(issue) }) },
      ),
      { ownerOnly: true, callAgain: true },
    );
    if (decision !== "accept") {
      return ok(tfr("u", { decision: decision === "cancel" ? "cancel" : "decline" }).ok);
    }
    const result = yield* withdrawal.withdraw(senderAgentId, threadId, issue);
    const outcome = tfr("v", { status: result.status });
    return outcome.fail !== undefined ? fail(dms(outcome.fail)) : ok(dm(outcome.ok));
  });

  #rememberToolFailure(
    threadId: string,
    tool: string,
    result: { readonly contentItems: readonly { readonly type: string; readonly text?: string }[] },
  ): void {
    const text = result.contentItems.flatMap((item) => (item.text === undefined ? [] : [item.text])).join(" ");
    if (!text.trim()) return;
    callToolRouterState<null>("toolRouterState.failureRecord", {
      instance: this.#state,
      threadId,
      tool,
      text,
      at: Date.now(),
      maxPerThread: FEEDBACK_ERRORS,
      maxThreads: FEEDBACK_ERROR_THREADS,
    });
  }

  #recentErrors(agentId: string, threadId: string, turnId: string): string {
    const since = Date.now() - FEEDBACK_ERROR_AGE_MS;
    const snapshot = this.#conversation.snapshotWithTurn(agentId, turnId) ?? this.#conversation.snapshot(agentId);
    const errors = tr<{ at: number; text: string }[]>("recentErrors", {
      since,
      messages: snapshot?.messages ?? [],
      failures: callToolRouterState<{ at: number; text: string }[]>("toolRouterState.failuresSince", {
        instance: this.#state,
        threadId,
        since,
      }),
    });
    return tfs("w", {
      errors: errors.map((error) => ({
        at: error.at,
        formattedText: this.#hooks.redactMcp(redactText(error.text)).slice(0, FEEDBACK_ERROR_LENGTH),
      })),
      keepLast: FEEDBACK_ERRORS,
      charLimit: n1.FEEDBACK_LIMITS.errors,
    });
  }

  #folderToolRequest(
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
  ): n6.AgentFolderToolRequest {
    return {
      folders: this.#agentFolders(),
      requestedByPerson: this.#requestedByAdministrator(senderAgentId, params.turnId, params.threadId),
      requestersCanAdminister: this.#requestersCanAdminister(senderAgentId, params.turnId),
      approve: (reason) => this.#ownerApproval(client, request, params, senderAgentId, reason),
    };
  }

  #ownerApproval(
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
    reason: string,
  ) {
    return this.#attention.awaitToolApproval(
      client,
      request,
      toolApproval(
        request.id,
        senderAgentId,
        this.#conversation.publicThreadId(senderAgentId, params.threadId),
        params.turnId,
        reason,
      ),
      { ownerOnly: true, callAgain: true },
    );
  }

  readonly #serverInstallCommand = Effect.fn("OpenBotToolRouter.serverInstallCommand")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
  ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
    const args = n3.serverInstallCommandToolSchema.parse(params.arguments ?? {}, { reportInput: true });
    const name = n2.parseHostedServerName(args.name);
    if (!name) return fail(String(tfr("x", { stage: "notListed" }).message));
    const claims = this.#serverClaims;
    if (!claims) return fail(String(tfr("x", { stage: "noClaims" }).message));
    if (!claims.signedIn()) {
      return fail(String(tfr("x", { stage: "signedOut", terminal: claims.signInFromTerminal }).message));
    }
    if (!this.#requestedByPerson(senderAgentId, params.turnId, params.threadId)) {
      return fail(String(tfr("x", { stage: "notPerson" }).message));
    }
    const threadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
    const decision = yield* this.#attention.awaitToolApproval(
      client,
      request,
      toolApproval(
        request.id,
        senderAgentId,
        threadId,
        params.turnId,
        sourceText("status.agent.serverInstallCommand", { name }),
        { command: n2.installServerCommand("<one-time code>", name) },
      ),
      { ownerOnly: true, callAgain: true },
    );
    if (decision !== "accept") {
      const outcome = tfr("x", { stage: "decision", decision: decision === "cancel" ? "cancel" : "decline" });
      return ok({ status: outcome.status, next: outcome.next });
    }
    const created = yield* Effect.result(claims.create());
    if (Result.isFailure(created)) {
      logger.warn("A server claim could not be made.", { error: toLogValue(created.failure.cause) });
      return fail(String(tfr("x", { stage: "createFailed" }).message));
    }
    const claim = created.success;
    registerSecretValue(claim.claim);
    const card = yield* Effect.result(
      toolStep(() =>
        this.#postSystemCard(senderAgentId, threadId, params.turnId, {
          itemType: n2.serverInstallItemType({ expiresAt: claim.expiresAt, name }),
          text: sourceText("status.agent.serverInstallCard", { name }),
          eventType: "server_install.command",
          detail: {},
        }),
      ),
    );
    if (Result.isFailure(card)) {
      logger.warn("The server install card could not be added.", { error: toLogValue(card.failure.cause) });
    }
    return ok({
      command: n2.installServerCommand(claim.claim, name),
      expiresAt: new Date(claim.expiresAt).toISOString(),
      next: tfr("x", { stage: "success" }).next,
    });
  });

  #agentBrowserProfile(agent: AgentSummary) {
    const profiles = this.#browserProfiles()?.list().profiles;
    if (!profiles) return {};
    return {
      browserProfile: n7.agentBrowserProfileView(agent, profiles),
      browserProfileNames: profiles.map((profile) => profile.name),
    };
  }

  #memoryEnabled(agentId: string): boolean {
    const agent = this.#hooks.listAgents().find((candidate) => candidate.id === agentId);
    return agent === undefined || agentMemoryEnabled(agent);
  }

  #permissionLevel(agent: AgentSummary): AgentPermissionLevel {
    return agentPermissionLevel({
      access: workspaceAccessEnforced(agent) ? "workspace" : "full",
      autoApprove: this.#approvalAutomation.autoApproves(agent.id),
    });
  }

  #settingForCaller(summary: n17.SettingLinkSummary, callerId: string): n17.SettingLinkSummary {
    if (summary.id !== "agent.access") return summary;
    const caller = this.#hooks.listAgents().find((candidate) => candidate.id === callerId);
    if (!caller) return summary;
    return n17.agentAccessSummary(summary, agentPermissionLevels(caller.provider, this.#permissionLevel(caller)));
  }

  #requireAgent(agentId: string): AgentSummary {
    const agents = this.#hooks.listAgents();
    const agent = agents.find((candidate) => candidate.id === agentId);
    if (!agent) throw new Error(unknownAgentMessage(agentId, agents));
    return agent;
  }

  readonly #readAgent = Effect.fn("OpenBotToolRouter.readAgent")(function* (this: OpenBotToolRouter, agentId: string) {
    const agent = yield* toolStep(() => this.#requireAgent(agentId));
    const computerUse = agentComputerUseEnabled(agent);
    const mcpServers = agentMcpServers(this.#hooks.enabledMcpServers(agentId), computerUse);
    const computerUseReady = mcpServers.some((server) => server.id === COMPUTER_USE_MCP_SERVER_ID);
    const computerUseMissing =
      computerUse && !computerUseReady
        ? (this.#hooks.computerUseMissingPermissions?.() ?? []).map((id) => MAC_PERMISSION_NAMES[id])
        : [];
    let skills: unknown[] | null = null;
    let skillsError: string | null = null;
    const loaded = yield* Effect.result(
      Effect.gen({ self: this }, function* () {
        const tools = yield* toolStep(() => {
          if (!this.#localSkillTools) throw new Error("Skill tools are unavailable.");
          return this.#localSkillTools();
        });
        return yield* tools.listInstalled(agent.id).pipe(toToolOperationFailed);
      }),
    );
    if (Result.isSuccess(loaded)) skills = loaded.success;
    else {
      const error = loaded.failure.cause;
      skillsError = error instanceof Error ? error.message : String(error);
    }
    const access = workspaceAccessEnforced(agent) ? "workspace" : "full";
    const permissions = this.#permissionLevel(agent);
    const payload = tr<DynamicRecord>("readAgentPayload", {
      agent,
      reasoning: n13.agentReasoningEffort(
        agent,
        this.#hooks.agentModels({ provider: agent.provider, providerAccountId: agent.providerAccountId }),
      ),
      accountSetup: n13.agentAccountSetup(agent),
      access,
      permissions,
      permissionLevels: agentPermissionLevels(agent.provider, permissions),
      computerUse,
      computerUseReady,
      computerUseMissingPermissions: computerUseMissing,
      browserFields: this.#agentBrowserProfile(agent),
      skills,
      skillsError,
      routines: this.#routines.list(agent.id),
      mcpServers,
    });
    return { success: true, contentItems: [{ type: "inputText", text: redactText(JSON.stringify(payload)) }] };
  });

  readonly #handleOpenBotTool = Effect.fn("OpenBotToolRouter.handleOpenBotTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const senderAgentId = this.#conversation.agentForThread(params.threadId);
    if (!senderAgentId) throw new Error("The sending OpenBot agent is unknown.");
    if (LOCAL_SKILL_TOOL_DEFINITIONS.some((tool) => tool.name === params.tool)) {
      const reportFailure = (error: unknown) =>
        Effect.sync(() => ({
          success: false,
          contentItems: [
            { type: "inputText", text: redactText(error instanceof Error ? error.message : String(error)) },
          ],
        }));
      return yield* Effect.gen({ self: this }, function* () {
        if (!this.#localSkillTools) throw new Error("Local skill tools are unavailable.");
        const result = ok(
          yield* runLocalSkillTool(
            this.#localSkillTools(),
            senderAgentId,
            params.tool,
            params.arguments,
            (agentId) => this.#requireAgent(agentId ?? senderAgentId).id,
            (event) => {
              const executionThreadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
              const snapshot = structuredClone(this.#conversation.ensureSnapshot(senderAgentId, executionThreadId));
              const message: ConversationMessage = {
                id: randomUUID(),
                turnId: params.turnId,
                author: "system",
                source: "system",
                status: "completed",
                createdAt: new Date().toISOString(),
                itemType: skillConversationEventItemType(event),
                text: redactText(event.skillName),
              };
              snapshot.messages.push(message);
              snapshot.revision = this.#store.database.persistConversationChanges({
                agentId: senderAgentId,
                threadId: executionThreadId,
                activeTurnId: snapshot.activeTurnId,
                changedMessages: [message],
                eventType: `skill.${event.action}`,
                detail: event,
              });
              const persisted = snapshot;
              this.#conversation.setSnapshot(senderAgentId, persisted);
              this.#conversation.publishConversation(persisted);
            },
          ),
        );
        return {
          ...result,
          contentItems: result.contentItems.map((item) => ({ ...item, text: redactText(item.text) })),
        };
      }).pipe(
        Effect.catch((failure) => reportFailure(failure.cause)),
        Effect.catchDefect(reportFailure),
      );
    }
    const executionThreadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
    if (
      isMessagingOutboundCall(params.tool, params.arguments) ||
      (params.tool === "messaging_history" &&
        !this.#messaging.store.linkForThread(executionThreadId) &&
        !this.#mailbox.turnServesExternalChat(senderAgentId, params.turnId))
    ) {
      return yield* this.#messaging.outboundTool(
        senderAgentId,
        { threadId: executionThreadId, turnId: params.turnId },
        params.tool,
        params.arguments,
        (paths: string[]) =>
          Effect.acquireUseRelease(
            this.#attachments.openSources(senderAgentId, paths, { allowAnyReadablePath: false }),
            (sources) =>
              Effect.forEach(sources, (source) =>
                Effect.gen(function* () {
                  const name = basename(source.path);
                  const { size } = yield* attachmentCall(() => source.handle.stat());
                  if (size > ATTACHMENT_LIMITS.fileBytes) {
                    return yield* attachmentFailure(
                      new Error(`${name} is larger than ${ATTACHMENT_LIMITS.fileBytes} bytes.`),
                    );
                  }
                  return { name, path: source.path, mimeType: attachmentMimeTypeForName(name) };
                }),
              ),
            (sources) => Effect.promise(() => Promise.allSettled(sources.map((source) => source.handle.close()))),
          ),
      );
    }
    if (params.tool.startsWith("messaging_")) {
      const link = this.#messaging.store.linkForThread(executionThreadId);
      if (!link || link.agentId !== senderAgentId) {
        return fail("Messaging tools work only in a turn that answers an external chat message.");
      }
      return yield* this.#messaging.tool(link, params.turnId, params.callId, params.tool, params.arguments);
    }
    const channelId = this.#channels.store.channelForThread(executionThreadId);
    if (channelId && (params.tool.startsWith("channel_") || params.tool === "send_message")) {
      if (params.tool === "send_message") throw new Error(tm({ key: "channelSendInChannel" }));
      return ok(
        yield* this.#channels.tool(
          channelId,
          senderAgentId,
          params.turnId,
          params.callId,
          params.tool,
          params.arguments,
        ),
      );
    }
    if (params.tool.startsWith("channel_")) {
      return {
        success: false,
        contentItems: [{ type: "inputText", text: tm({ key: "channelNoAssignment" }) }],
      };
    }
    if (params.tool === "list_channels") {
      const args = n8.listChannelsToolSchema.parse(params.arguments ?? {}, { reportInput: true });
      return ok(
        tfr("A", {
          channels: this.#channels.handoffTargets(args.archived === true),
          limit: LISTED_DESCRIPTION_LENGTH,
        }),
      );
    }
    if (n8.CHANNEL_AGENT_TOOL_NAMES.has(params.tool)) {
      if (channelId) {
        if (!(yield* this.#channels.requestedByLocalPerson(channelId, senderAgentId, params.turnId))) {
          return fail(n8.CHANNEL_AGENT_TOOL_NEEDS_LOCAL_PERSON);
        }
      } else if (!this.#requestedByPerson(senderAgentId, params.turnId, executionThreadId)) {
        return fail(tm({ key: "channelPersonOnly" }));
      }
      return yield* n8.handleChannelAgentTool(params, senderAgentId, {
        channels: this.#channels,
        listAgents: () => this.#hooks.listAgents(),
        decodeAvatar: this.#avatarDecoder,
        taskChannelId: channelId,
      });
    }
    if (params.tool === "send_to_channel") {
      if (channelId) return fail(tm({ key: "channelSendInChannel" }));
      if (
        this.#messaging.store.linkForThread(executionThreadId) ||
        this.#mailbox.answersMessagingRequest(senderAgentId, params.turnId)
      ) {
        return fail(tm({ key: "sendToChannelExternal" }));
      }
      const args = n3.sendToChannelToolSchema.parse(params.arguments, { reportInput: true });
      const senderTaskId = this.#tasks.taskForThread(executionThreadId);
      const channel = yield* this.#channels.handoff({
        operationId: toolCallIdempotencyKey(params),
        channelId: args.channelId,
        senderAgentId,
        ...(senderTaskId ? { senderTaskId } : {}),
        text: args.text,
        recipientAgentIds: args.recipientAgentIds ?? [],
        sourcePaths: args.paths ?? [],
      });
      return ok(dm(tfr("B", { id: channel.id, name: channel.name }).ok));
    }
    if (params.tool === "html_preview") return yield* this.#previewVisual(params);
    if (params.tool === "html_render") return yield* this.#renderVisual(params, senderAgentId, executionThreadId);
    if (params.tool === "set_backdrop") return yield* this.#setBackdrop(params, senderAgentId, executionThreadId);
    if (params.tool === "web_search") {
      const args = n3.webSearchToolSchema.parse(params.arguments ?? {}, { reportInput: true });
      const answer = yield* this.#hooks.searchWeb(senderAgentId, args.query);
      return { success: true, contentItems: [{ type: "inputText", text: answer }] };
    }
    if (params.tool === "read_video") return yield* this.#readVideo(params);
    if (params.tool === "read_image") return yield* this.#readImage(senderAgentId, params);
    if (params.tool === "list_sites") return ok(yield* this.#hostedSites.listSites());
    if (isHostedSiteMutationTool(params.tool)) throw new Error("Hosted site changes require user approval.");
    if (params.tool === "attach_files_to_response") {
      const validated = tfr("C", {
        args: isDynamicRecord(params.arguments) ? params.arguments : null,
        attachmentsLimit: INPUT_LIMITS.attachments,
        pathLimit: INPUT_LIMITS.path,
      });
      if (validated.die !== undefined) {
        throw new Error(dms(validated.die));
      }
      const paths = decodeStringArray(validated.paths);
      const folder = isString(validated.folder) ? validated.folder : undefined;
      const messageId = n10.responseAttachmentMessageId(params.threadId, params.turnId, params.callId);
      return yield* this.#attachments.attachFiles(senderAgentId, params, paths, messageId, folder);
    }
    if (params.tool === "list_library_folders") {
      const args = n11.listLibraryFoldersToolSchema.parse(params.arguments ?? {}, { reportInput: true });
      const libraryFolders = this.#libraryFolders;
      if (!libraryFolders) return fail("Library folders are not available on this OpenBot.");
      const storedFiles = this.#mailbox.listStoredFiles();
      const fileAgents = yield* n11.libraryFileAgents(libraryFolders, storedFiles);
      const fileWorkflows = yield* n11.libraryFileWorkflows(libraryFolders, storedFiles);
      return ok(
        n11.listLibraryFolders(
          libraryFolders.getSnapshot(),
          storedFiles,
          fileAgents,
          fileWorkflows,
          senderAgentId,
          args.folder,
        ),
      );
    }
    if (params.tool === "organize_library") {
      const args = n11.organizeLibraryToolSchema.parse(params.arguments ?? {}, { reportInput: true });
      const libraryFolders = this.#libraryFolders;
      if (!libraryFolders) return fail("Library folders are not available on this OpenBot.");
      return ok(yield* n11.organizeLibrary(libraryFolders, senderAgentId, args, this.#mailbox.listStoredFiles()));
    }
    if (params.tool === "dashboard") {
      const args = dashboardToolSchema.parse(params.arguments ?? {}, { reportInput: true });
      const dashboard = this.#dashboard;
      if (!dashboard) return fail("The Dashboard is not available on this OpenBot.");
      return yield* runDashboardTool(dashboard, senderAgentId, args, randomUUID);
    }
    if (params.tool === "list_agents") {
      const unresolved = this.#mailbox.unresolvedAgentIds();
      const openWaits = this.#waits.countByAgent();
      const requesterIds = this.#memberRequesters(senderAgentId, params.turnId);
      const rows = tr<DynamicRecord[]>("listAgentRows", {
        agents: this.#reachableAgents(senderAgentId, requesterIds).map((agent) => {
          const deliveries = this.#mailbox.listQueue(agent.id).deliveries;
          const working = this.#hooks.runsTurn(agent.id) || unresolved.has(agent.id);
          const activeTurnId =
            this.#conversation.workingSnapshot(agent.id)?.activeTurnId ??
            this.#conversation.workingChannelSnapshots(agent.id).find((snapshot) => snapshot.activeTurnId)
              ?.activeTurnId ??
            null;
          const { startedAt, lastEventAt } = this.#hooks.turnActivity(agent.id, activeTurnId);
          return {
            agent,
            queuedMessages: deliveries.filter((delivery) => delivery.status === "queued").length,
            working,
            startedAt,
            lastEventAt,
            deliveryMax: deliveries.reduce(
              (latest, delivery) => Math.max(latest, Date.parse(delivery.createdAt) || 0),
              0,
            ),
            waitingFor: working ? this.#attention.waitsFor(agent.id) : [],
            openWaits: openWaits.get(agent.id) ?? null,
            hasOpenWaits: openWaits.has(agent.id),
          };
        }),
      });
      return ok(tfr("D", { agents: rows }));
    }
    if (params.tool === "list_models") {
      const args = n14.listModelsToolSchema.parse(params.arguments ?? {});
      const payload = n13.listModelsPayload(
        this.#hooks.listModels(),
        this.#hooks.preferredProvider(),
        this.#hooks.providerAccounts,
        this.#hooks.providerStatuses(),
        {
          provider: args.provider,
          query: args.query,
          inUse: this.#hooks
            .listAgents()
            .flatMap((agent) => [
              { provider: agent.provider, model: agent.model },
              ...(agent.backupModels?.order ?? []),
              ...(agent.pendingRuntime ? [agent.pendingRuntime] : []),
              ...(agent.usageLimitReturn ? [agent.usageLimitReturn] : []),
            ]),
          customEndpoints: this.#hooks.customEndpoints(),
          hiddenModels: (provider) => this.#hooks.hiddenModels?.(provider),
        },
      );
      return { success: true, contentItems: [{ type: "inputText", text: redactText(JSON.stringify(payload)) }] };
    }
    if (params.tool === "interrupt_agent") {
      return yield* this.#interruptTool.handle(
        params,
        senderAgentId,
        this.#memberRequesters(senderAgentId, params.turnId),
      );
    }
    if (params.tool === "read_agent") {
      const args = n14.readAgentToolSchema.parse(params.arguments ?? {});
      return yield* this.#readAgent(args.agentId ?? senderAgentId);
    }
    if (params.tool === "create_agent") {
      return yield* this.#createAgent(params, senderAgentId, () =>
        this.#folderToolRequest(client, request, params, senderAgentId),
      );
    }
    if (params.tool === "update_profile") return yield* this.#updateProfile(params, senderAgentId);
    if (params.tool === "update_agents") return yield* handleUpdateAgentsTool(params, senderAgentId, this.#hooks);
    if (params.tool === "start_new_chat") {
      const agent = this.#store.list().find((candidate) => candidate.id === senderAgentId);
      const outcome = tfr("F", {
        hasAgent: agent !== undefined,
        allowed: agent !== undefined && agentNewChatAllowed(agent, this.#store.agentDefaults()),
        own:
          agent !== undefined && agent.threadId === this.#conversation.publicThreadId(senderAgentId, params.threadId),
      });
      if (outcome.fail !== undefined) return fail(dms(outcome.fail));
      this.#hooks.requestNewChat(senderAgentId);
      return ok({ status: "requested", note: tm({ key: "startNewChatNext" }) });
    }
    if (params.tool === ROUTINE_NO_UPDATE_TOOL) {
      const channelRun = channelId
        ? yield* this.#channels
            .routineRunPart(channelId, senderAgentId, params.turnId)
            .pipe(Effect.catch(() => Effect.succeed(null)))
        : null;
      if (channelRun?.part === "member") return fail(tm({ key: "routineNoUpdateMember" }));
      const shownToOwner = channelRun?.part === "owner" && !channelRun.quiet;
      const pausedTurn =
        callToolRouterState<RoutineRunTurn | null>("toolRouterState.routineRunGet", {
          instance: this.#state,
          turnId: params.turnId,
        }) ?? undefined;
      if (!shownToOwner && pausedTurn !== undefined && pausedTurn.paused.length > 0) {
        const results = pausedTurn.paused.map((pause) => this.#routines.resumeAfterRunPause(pause, params));
        const stillPaused = pausedTurn.paused.filter((pause) =>
          this.#routines.listFor(pause.agentId).some((routine) => routine.id === pause.routineId && !routine.active),
        );
        this.#noteRoutineRunTurn(params.turnId, { ended: pausedTurn.ended, paused: stillPaused });
        return fail(dms(tf("G", { stillPaused: stillPaused.length > 0, resumed: results.includes("resumed") })));
      }
      const outcome = shownToOwner
        ? "shown"
        : this.#hooks.requestNoUpdate(senderAgentId, executionThreadId, params.turnId, channelRun?.part === "owner");
      const decided = tfr("H", {
        outcome: outcome ?? "",
        marker: ROUTINE_NO_UPDATE_MARKER,
        markerAllowed: client.quietAnswerMarker?.(params.threadId) === true && channelRun === null,
        hasRoutineDelivery:
          outcome === "quiet" &&
          this.#mailbox
            .findDeliveriesByTurn(senderAgentId, params.turnId)
            .some(({ delivery }) => delivery.sender.kind === "routine"),
      });
      if (decided.fail !== undefined) return fail(dms(decided.fail));
      if (decided.endQuiet === true) this.#endRoutineRunTurn(params.turnId, "quiet", params);
      return ok(dm(decided.ok));
    }
    if (params.tool === ROUTINE_REPORT_FAILURE_TOOL) {
      const { reason } = n3.routineReportFailureToolSchema.parse(params.arguments ?? {});
      const channelRun = channelId
        ? yield* this.#channels
            .routineRunPart(channelId, senderAgentId, params.turnId)
            .pipe(Effect.catch(() => Effect.succeed(null)))
        : null;
      if (channelRun?.part === "member") return fail(tm({ key: "routineReportMember" }));
      if (!this.#hooks.reportRoutineFailure(senderAgentId, params.turnId, reason, channelRun?.part === "owner")) {
        return fail(tm({ key: "routineReportNotAllowed" }));
      }
      const results = this.#endRoutineRunTurn(params.turnId, "failed", params);
      return ok(dm(tfr("I", { failed: results.includes("failed"), resumed: results.includes("resumed") }).ok));
    }
    const sidebarResult = yield* handleSidebarTool(
      params.tool,
      params.arguments,
      this.#sidebarLayout,
      () => new Set(this.#hooks.listAgents().map((agent) => agent.id)),
      () => new Set(this.#channels.store.ids()),
    );
    if (sidebarResult) return sidebarResult;
    const runPause = this.#runRoutinePause(params, senderAgentId);
    const runTurn =
      callToolRouterState<RoutineRunTurn | null>("toolRouterState.routineRunGet", {
        instance: this.#state,
        turnId: params.turnId,
      }) ?? undefined;
    if (runPause !== null && runTurn?.ended) {
      return fail(runTurn.ended === "failed" ? tm({ key: "runEndedFailed" }) : tm({ key: "runEndedQuiet" }));
    }
    const routineResult = yield* this.#routines.handleTool(params, senderAgentId, () =>
      this.#requestedByPerson(senderAgentId, params.turnId, executionThreadId),
    );
    const pausedRoutine =
      runPause !== null && routineResult?.success
        ? this.#routines.listFor(runPause.agentId).find((routine) => routine.id === runPause.routineId)
        : undefined;
    if (runPause !== null && pausedRoutine) {
      const { scheduledFor, ...pause } = runPause;
      this.#noteRoutineRunTurn(params.turnId, {
        ended: null,
        paused: [...(runTurn?.paused ?? []), { ...pause, updatedAt: pausedRoutine.updatedAt }],
      });
      if (!pausedRoutine.active) this.#routines.notePausedByRun(pause.agentId, pause.routineId, scheduledFor);
    }
    if (routineResult) return routineResult;
    const flowResult = yield* handleRoutineFlowTool(
      params.tool,
      params.arguments,
      senderAgentId,
      this.#routineFlowTools?.() ?? null,
      new Set(this.#hooks.listAgents().map((agent) => agent.id)),
    );
    if (flowResult) return flowResult;
    if (CRM_TOOL_NAMES.has(params.tool)) {
      const precheck = tfr("J", {
        fromRemote: this.#fromRemoteMember(senderAgentId, params.turnId),
        visible: this.#crmAgentVisibleToMembers(senderAgentId),
        external: Boolean(
          this.#messaging.store.linkForThread(executionThreadId) ||
            this.#channels.store.channelForThread(executionThreadId),
        ),
      });
      if (precheck.fail !== undefined) return fail(dms(precheck.fail));
      const crmResult = yield* handleCrmTool(
        params.tool,
        params.arguments,
        this.#crm(),
        senderAgentId,
        this.#conversation.publicThreadId(senderAgentId, params.threadId),
        (text) => this.#hooks.redactMcp(text),
      );
      if (crmResult) return crmResult;
    }
    if (params.tool === WORKFLOW_ANSWER_TOOL) {
      return yield* n5.handleWorkflowAnswerTool(
        params.arguments,
        this.#workflowTools?.() ?? null,
        this.#mailbox.findDeliveriesByTurn(senderAgentId, params.turnId).map(({ delivery }) => delivery.id),
      );
    }
    if (
      n5.WORKFLOW_CHANGE_TOOL_NAMES.has(params.tool) &&
      !this.#requestedInPersonChat(senderAgentId, params.turnId, executionThreadId)
    ) {
      return fail(tm({ key: "workflowChangePerson" }));
    }
    if (n5.WORKFLOW_TOOL_NAMES.has(params.tool)) {
      const workflowResult = yield* n5.handleWorkflowTool(
        params.tool,
        params.arguments,
        this.#workflowTools?.() ?? null,
        senderAgentId,
        `${params.threadId}:${params.turnId}:${params.callId}`,
        new Set(this.#hooks.listAgents().map((agent) => agent.id)),
        this.#chosenTimezone?.() ?? this.#routines.turnSenderTimezone(senderAgentId, params.turnId),
        (title) =>
          this.#attention
            .awaitToolApproval(
              client,
              request,
              toolApproval(
                request.id,
                senderAgentId,
                this.#conversation.publicThreadId(senderAgentId, params.threadId),
                params.turnId,
                sourceText("status.agent.workflowDelete", { title }),
              ),
              { alwaysAsk: true },
            )
            .pipe(
              Effect.map((decision) => decision === "accept"),
              toToolOperationFailed,
            ),
        this.#workflowMemberAccess(senderAgentId, params.turnId),
      );
      if (workflowResult) return workflowResult;
    }
    if (
      params.tool === "remember" &&
      channelId &&
      this.#channels.store.exists(channelId) &&
      this.#channels.store.get(channelId).isolated
    ) {
      const args = n4.isRecord(params.arguments) ? params.arguments : {};
      if (args.memoryId !== undefined) return fail(tm({ key: "rememberIsolatedMemoryId" }));
      const result = yield* this.#channels.tool(
        channelId,
        senderAgentId,
        params.turnId,
        params.callId,
        "channel_remember",
        {
          text: args.text,
        },
      );
      return ok(
        n4.isRecord(result) && result.accepted === true
          ? { status: "saved", savedAs: "channel memory", note: tm({ key: "rememberIsolatedNote" }) }
          : result,
      );
    }
    if (AGENT_MEMORY_TOOLS.has(params.tool) && !this.#memoryEnabled(senderAgentId)) {
      return fail(tm({ key: "memoryOff" }));
    }
    const memoryResult = this.#memories.handleTool(
      params,
      senderAgentId,
      this.#hooks.redactMcpForAgent,
      this.#hooks.turnUnfinished(params.turnId),
    );
    if (memoryResult) return memoryResult;
    const callerThreadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
    const callerTaskId = this.#tasks.taskForThread(callerThreadId);
    const caller = {
      agentId: senderAgentId,
      inExecutionThread:
        this.#conversation.isExecutionThread(callerThreadId) &&
        !(callerTaskId !== null && this.#tasks.isRoutineThread(callerTaskId)),
      requesterIds: this.#memberRequesters(senderAgentId, params.turnId),
    };
    const waitResult = this.#waits.handleTool(params, {
      agentId: senderAgentId,
      inExecutionThread:
        caller.inExecutionThread && !(callerTaskId !== null && this.#tasks.isSideThread(senderAgentId, callerTaskId)),
    });
    if (waitResult) return waitResult;
    const taskResult = yield* this.#tasks.handleTool(params, caller);
    if (taskResult?.success) this.#hooks.startedTask(params.turnId);
    if (taskResult) return taskResult;
    const tableResult = yield* handleDataTool(params.tool, params.arguments, senderAgentId, this.#tables);
    if (tableResult) return tableResult;
    if (params.tool === "suggest_marketplace_app") {
      const args = params.arguments;
      if (!n4.isRecord(args) || !isString(args.app)) throw new Error("app must be a Marketplace app slug.");
      const appId = args.app;
      const enabled = this.#messaging.store
        .connections()
        .filter((record) => record.enabled && record.lastErrorCode === null && record.platform === args.app);
      const installed = this.#marketplaceAppServer(appId);
      const mcpServers = this.#mcpServers;
      const githubConnected = this.#githubConnected();
      const plan = tr<
        | { kind: "result"; result: DynamicRecord; card: boolean }
        | { kind: "installed"; inAgentTask: boolean; needsSignInResult: DynamicRecord }
      >("marketplacePlan", {
        app: appId,
        appIds: n3.MARKETPLACE_APP_IDS,
        githubConnected,
        threadMissesGitHub: githubConnected ? this.#threadMissesGitHub(executionThreadId) : false,
        passwordManager: isPasswordManagerId(appId)
          ? { connected: this.#passwordManagerConnected(appId), brand: PASSWORD_MANAGER_BRANDS[appId] }
          : null,
        inAgentTask: this.#runsAgentTask(senderAgentId, executionThreadId, params.turnId),
        agentIds: enabled.length > 0 ? this.#hooks.listAgents().map((agent) => agent.id) : [],
        connections: enabled.map((record) => ({
          name: PLATFORM_NAMES[record.platform],
          unreadable: this.#messaging.keysUnreadable(record.connectionId),
          orchestratorAgentId: record.orchestratorAgentId,
        })),
        hasInstalled: installed !== null,
        hasMcpServers: mcpServers !== null,
        servesTeammate: this.#servesTeammateRequest(senderAgentId, params.turnId, executionThreadId),
      });
      if (plan.kind === "result") {
        if (plan.card) {
          this.#postSystemCard(senderAgentId, executionThreadId, params.turnId, {
            itemType: marketplaceSuggestionItemType({ appId }),
            text: sourceText("status.agent.marketplaceSuggested", { app: appId }),
            eventType: "marketplace.suggested",
            detail: { appId },
          });
        }
        return ok(plan.result);
      }
      if (!installed || !mcpServers) throw new Error("Native operation is unavailable.");
      if (!plan.inAgentTask) {
        return yield* n12.marketplaceAppStatus(mcpServers, installed, (config) =>
          toolStep(() => this.#postMcpSignInCard(senderAgentId, executionThreadId, params.turnId, config)),
        );
      }
      let needsSignIn = false;
      const status = yield* n12.marketplaceAppStatus(mcpServers, installed, () =>
        Effect.sync(() => {
          needsSignIn = true;
        }),
      );
      if (!needsSignIn) return status;
      return ok(plan.needsSignInResult);
    }
    if (params.tool === "show_setting") {
      const args = params.arguments;
      if (!n4.isRecord(args) || !isString(args.setting)) throw new Error("setting must be a setting id or words.");
      const setting = args.setting.trim();
      if (!isSettingLinkId(setting)) {
        const matches = n17.searchSettingLinks(setting).map((match) => this.#settingForCaller(match, senderAgentId));
        const serverPlaces = n17.searchServerPlaces(setting);
        const chatPlaces = n17.searchChatPlaces(setting);
        return ok(tfr("N", { matches, serverPlaces, chatPlaces }).ok);
      }
      const shown = this.#settingForCaller(n17.settingLinkSummary(setting), senderAgentId);
      this.#postSystemCard(senderAgentId, executionThreadId, params.turnId, {
        itemType: settingLinkItemType(setting),
        text: sourceText("status.agent.settingShown", { setting: shown.title }),
        eventType: "setting.shown",
        detail: { settingId: setting },
      });
      const next = tfr("O", {
        credits: setting === "credits.explainer",
        agentScope: SETTING_LINK_SCOPES[setting] === "agent",
        channel: Boolean(this.#channels.store.channelForThread(executionThreadId)),
      }).next;
      return ok({ status: "shown", setting: shown, next });
    }
    if (params.tool === "send_feedback") return yield* this.#sendFeedback(client, request, params, senderAgentId);
    if (params.tool === "withdraw_feedback")
      return yield* this.#withdrawFeedback(client, request, params, senderAgentId);
    if (params.tool === "create_server_install_command") {
      return yield* this.#serverInstallCommand(client, request, params, senderAgentId);
    }
    if (params.tool === "set_browser_profile") {
      return yield* n7.handleSetBrowserProfileTool(params, {
        listAgents: () => this.#hooks.listAgents(),
        profiles: this.#browserProfiles(),
        requestedByPerson: this.#requestedByPerson(senderAgentId, params.turnId, params.threadId),
        requestersCanAdminister: this.#turnRequesters(senderAgentId, params.turnId).every((personId) =>
          this.#personCanAdminister(personId),
        ),
        approve: (reason) => this.#ownerApproval(client, request, params, senderAgentId, reason),
        redactMcp: (text) => this.#hooks.redactMcp(text),
      });
    }
    if (params.tool === "add_agent_folders") {
      return yield* n6.handleAddAgentFoldersTool(params, senderAgentId, {
        listAgents: () => this.#hooks.listAgents(),
        ...this.#folderToolRequest(client, request, params, senderAgentId),
      });
    }
    if (params.tool === "set_commit_co_author") {
      const setCommitCoAuthor = this.#setCommitCoAuthor;
      if (!setCommitCoAuthor) return fail(sourceText("error.agent.toolRequestInvalid"));
      return yield* handleSetCommitCoAuthorTool(params, {
        current: () => this.#store.agentDefaults().commitCoAuthor,
        set: setCommitCoAuthor,
        requestedByPerson: this.#requestedByPerson(senderAgentId, params.turnId, params.threadId),
        approve: (reason) => this.#ownerApproval(client, request, params, senderAgentId, reason),
      });
    }
    if (params.tool === "delete_agent") {
      return yield* handleDeleteAgentTool(params, senderAgentId, {
        listAgents: () => this.#hooks.listAgents(),
        ensureDeletable: (agentId) => this.#hooks.ensureAgentDeletable(agentId),
        deleteAgent: (agentId) => this.#hooks.deleteAgent(agentId),
        requestedByPerson: this.#requestedByPerson(senderAgentId, params.turnId, params.threadId),
        approve: (reason) => this.#ownerApproval(client, request, params, senderAgentId, reason),
        redactMcp: (text) => this.#hooks.redactMcp(text),
      });
    }
    if (params.tool === "react_to_user_message") return yield* this.#react(params, senderAgentId);
    if (params.tool === "pin_message") return yield* this.#pin(params, senderAgentId);
    return yield* this.#sendMessage(params, senderAgentId);
  });

  readonly #renderVisual = Effect.fn("OpenBotToolRouter.renderVisual")(function* (
    this: OpenBotToolRouter,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
    executionThreadId: string,
  ) {
    const parsed = n3.htmlRenderToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const args = parsed.data;
    const messageId = n10.visualReplyMessageId(params.threadId, params.turnId, params.callId);
    const shown = dmr(tf("P", { messageId, remote: this.#remoteChatContent() }));
    if (
      this.#conversation.ensureSnapshot(senderAgentId, executionThreadId).messages.some(({ id }) => id === messageId)
    ) {
      return ok(shown);
    }
    yield* this.#addGeneratedMessage({
      agentId: senderAgentId,
      threadId: executionThreadId,
      turnId: params.turnId,
      messageId,
      file: {
        bytes: new TextEncoder().encode(args.html),
        name: `${n10.visualReplyFileName(args.title)}.html`,
        mimeType: "text/html",
      },
      text: args.title,
      itemType: n0.chatVisualItemType(args.height),
      eventType: "response.visual-added",
      detail: (attachmentId) => ({ turnId: params.turnId, messageId, attachmentId }),
    });
    return ok(shown);
  });

  readonly #setBackdrop = Effect.fn("OpenBotToolRouter.setBackdrop")(function* (
    this: OpenBotToolRouter,
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
    executionThreadId: string,
  ) {
    const check = tfr("Q", {
      external: Boolean(
        this.#channels.store.channelForThread(executionThreadId) ||
          this.#messaging.store.linkForThread(executionThreadId),
      ),
      isTask: this.#conversation.isTaskThread(executionThreadId),
    });
    if (isString(check.fail)) return fail(check.fail);
    const parsed = n3.setBackdropToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const args = parsed.data;
    const messageId = n10.backdropMessageId(params.threadId, params.turnId, params.callId);
    if (
      this.#conversation.ensureSnapshot(senderAgentId, executionThreadId).messages.some(({ id }) => id === messageId)
    ) {
      return ok({ status: "set", messageId });
    }
    yield* this.#addGeneratedMessage({
      agentId: senderAgentId,
      threadId: executionThreadId,
      turnId: params.turnId,
      messageId,
      file: {
        bytes: new TextEncoder().encode(
          n0.withChatBackdropRequesters(
            n0.withChatBackdropBubbles(args.html, {
              ...(args.bubbles?.yours === undefined ? {} : { yours: lowerCaseColor(args.bubbles.yours) }),
              ...(args.bubbles?.agents === undefined ? {} : { agents: lowerCaseColor(args.bubbles.agents) }),
            }),
            this.#turnRequesters(senderAgentId, params.turnId),
          ),
        ),
        name: `${n10.visualReplyFileName(args.title)}.html`,
        mimeType: "text/html",
      },
      text: args.title,
      itemType: n0.CHAT_BACKDROP_ITEM_TYPE,
      eventType: "response.backdrop-set",
      detail: (attachmentId) => ({ turnId: params.turnId, messageId, attachmentId }),
    });
    return ok({ status: "set", messageId });
  });

  readonly #addGeneratedMessage = Effect.fn("OpenBotToolRouter.addGeneratedMessage")(function* (
    this: OpenBotToolRouter,
    message: {
      agentId: string;
      threadId: string;
      turnId: string;
      messageId: string;
      file: { bytes: Uint8Array; name: string; mimeType: string };
      text: string;
      itemType: string;
      eventType: string;
      detail: (attachmentId: string) => Record<string, string | number>;
      imageGeneration?: ImageGenerationInfo | undefined;
      videoGeneration?: VideoGenerationInfo | undefined;
    },
  ) {
    const attachment = yield* this.#mailbox
      .stageGeneratedBytes({ ...message.file, ownerAgentId: message.agentId, ownerThreadId: message.threadId })
      .pipe(toToolOperationFailed);
    const savedPath = this.#mailbox.attachmentPath(attachment.id);
    const snapshot = this.#conversation.ensureSnapshot(message.agentId, message.threadId);
    snapshot.messages.push({
      id: message.messageId,
      turnId: message.turnId,
      author: "assistant",
      source: "assistant",
      text: message.text,
      createdAt: new Date().toISOString(),
      status: "completed",
      itemType: message.itemType,
      attachments: [attachment],
      ...(message.imageGeneration ? { imageGeneration: message.imageGeneration } : {}),
      ...(message.videoGeneration ? { videoGeneration: message.videoGeneration } : {}),
    });
    sortConversationMessages(snapshot.messages);
    try {
      const persisted = this.#mailbox.persistGeneratedAttachmentsWithConversation(
        snapshot,
        message.eventType,
        message.detail(attachment.id),
        [attachment.id],
      );
      snapshot.revision = persisted.revision;
    } catch (error) {
      const messageIndex = snapshot.messages.findIndex((candidate) => candidate.id === message.messageId);
      if (messageIndex >= 0) snapshot.messages.splice(messageIndex, 1);
      yield* this.#mailbox.discardStagedGeneratedAttachments([attachment.id]).pipe(toToolOperationFailed);
      throw error;
    }
    this.#conversation.publishConversation(snapshot);
    return savedPath;
  });

  readonly #previewVisual = Effect.fn("OpenBotToolRouter.previewVisual")(function* (
    this: OpenBotToolRouter,
    params: n4.DynamicToolCallParams,
  ) {
    const parsed = n3.htmlPreviewToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const args = parsed.data;
    const preview = this.#visualPreview;
    if (!preview) return fail("This OpenBot cannot draw a page. Call html_render without a preview.");
    return yield* preview
      .capture({
        html: args.html,
        width: args.width ?? n3.CHAT_VISUAL_PREVIEW_DEFAULT_WIDTH,
        appearance: args.appearance ?? "dark",
        staticPage: !this.#remoteChatContent(),
      })
      .pipe(
        Effect.map(
          ({ imageUrl, contentHeight, console }): n4.DynamicToolResult => ({
            success: true,
            contentItems: [
              { type: "inputText", text: tfs("R", { contentHeight, console }) },
              { type: "inputImage", imageUrl },
            ],
          }),
        ),
        Effect.catchTag("ChatVisualPreviewFailed", (failure) => Effect.succeed(fail(failure.reason))),
      );
  });

  readonly #readImage = Effect.fn("OpenBotToolRouter.readImage")(function* (
    this: OpenBotToolRouter,
    senderAgentId: string,
    params: n4.DynamicToolCallParams,
  ) {
    const parsed = readImageToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const fitImage = this.#fitImage;
    if (!fitImage) return fail("This OpenBot cannot open images.");
    const bytes = yield* Effect.acquireUseRelease(
      this.#attachments.openSources(senderAgentId, [parsed.data.path], { allowAnyReadablePath: true }),
      ([source]) =>
        attachmentCall(async () => {
          if (!source) throw new Error("The image file was not found.");
          const { size } = await source.handle.stat();
          const sizeError = tf("S", { size });
          if (isString(sizeError)) throw new Error(sizeError);
          if (size > READ_IMAGE_MAX_FILE_BYTES) {
            throw new Error(`The image file is larger than ${READ_IMAGE_MAX_FILE_BYTES / 1024 / 1024} MB.`);
          }
          const bytes = Buffer.alloc(size);
          const { bytesRead } = await source.handle.read(bytes, 0, size, 0);
          return bytes.subarray(0, bytesRead);
        }),
      (sources) => Effect.promise(() => Promise.allSettled(sources.map((source) => source.handle.close()))),
    );
    const image = fitImage(bytes);
    if (image === "unsupported") {
      return fail("OpenBot can open only PNG and JPEG images. Make a PNG or JPEG copy first.");
    }
    if (image === "tooLarge") {
      return fail("The image has too many pixels. Make a smaller copy first, such as 4000 pixels wide.");
    }
    const { dataUrl, ...size } = image;
    return {
      success: true,
      contentItems: [
        { type: "inputText", text: JSON.stringify(size) },
        { type: "inputImage", imageUrl: dataUrl },
      ],
    } satisfies n4.DynamicToolResult;
  });

  readonly #readVideo = Effect.fn("OpenBotToolRouter.readVideo")(function* (
    this: OpenBotToolRouter,
    params: n4.DynamicToolCallParams,
  ) {
    const parsed = readVideoToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const reader = this.#videoReader;
    if (!reader) return fail("This OpenBot cannot read videos. Use openbot_browser to read the page.");
    return yield* reader.read({ url: parsed.data.url, frames: parsed.data.frames ?? READ_VIDEO_DEFAULT_FRAMES }).pipe(
      Effect.map(({ frames, transcriptNote, framesNote, ...details }): n4.DynamicToolResult => {
        const redact = (note: string | null) => (note === null ? null : this.#hooks.redactMcp(note));
        const text = tfs("T", {
          details,
          transcriptNote: redact(transcriptNote),
          framesNote: redact(framesNote),
          frameSeconds: frames.map(({ seconds }) => seconds),
        });
        return {
          success: true,
          contentItems: [
            { type: "inputText", text },
            ...frames.map(({ imageUrl }) => ({ type: "inputImage" as const, imageUrl })),
          ],
        };
      }),
      Effect.catchTag("VideoReadFailed", (failure) => Effect.succeed(fail(this.#hooks.redactMcp(failure.reason)))),
    );
  });

  readonly #screenCaptureTool = Effect.fn("OpenBotToolRouter.screenCaptureTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const agentId = this.#conversation.agentForThread(params.threadId);
    const agent = agentId ? this.#hooks.listAgents().find((candidate) => candidate.id === agentId) : undefined;
    const host = this.#screenCapture;
    const threadId = agent ? this.#conversation.publicThreadId(agent.id, params.threadId) : "";
    const precheck = tfr("U", {
      agentFound: agent !== undefined,
      computerUseEnabled: agent !== undefined && agentComputerUseEnabled(agent),
      hasHost: host !== null,
      shared: agent !== undefined && Boolean(this.#messaging.store.linkForThread(threadId)),
    });
    if (precheck.fail !== undefined) return fail(dms(precheck.fail));
    if (!agent || !host) return fail(sourceText("error.agent.toolRequestInvalid"));
    const channelId = this.#channels.store.channelForThread(threadId);
    if (params.tool === "list_capture_sources") {
      const sources = yield* Effect.result(host.listSources());
      return Result.isFailure(sources) ? captureFailure(sources.failure) : ok(sources.success);
    }
    const parsed = n16.captureScreenToolSchema.safeParse(params.arguments, { reportInput: true });
    if (!parsed.success) return fail(n14.profileToolErrorMessage(parsed.error));
    const capture = parsed.data;
    const messageId = n10.responseAttachmentMessageId(params.threadId, params.turnId, params.callId);
    if (this.#conversation.ensureSnapshot(agent.id, threadId).messages.some(({ id }) => id === messageId)) {
      return ok({ status: "shown", messageId });
    }
    const target = yield* this.#captureApprovalReason(host, capture);
    if (typeof target !== "string") return target;
    const promptsForPermission = yield* host.promptsForPermission();
    const channelName = channelId ? this.#channels.store.get(channelId).name : null;
    const reasonParts = dm(tf("V", { target, promptsForPermission, channelName }));
    const reason = Array.isArray(reasonParts) ? reasonParts.filter(isString).join(" ") : target;
    const decision = yield* this.#attention.awaitToolApproval(
      client,
      request,
      toolApproval(request.id, agent.id, threadId, params.turnId, reason),
      { alwaysAsk: channelId !== null || promptsForPermission },
    );
    if (decision !== "accept") return fail(sourceText("error.agent.screenCaptureDeclined"));
    const image = yield* Effect.result(host.capture(capture));
    if (Result.isFailure(image)) return captureFailure(image.failure);
    return yield* this.#showCapture(agent.id, threadId, params, messageId, image.success);
  });

  readonly #creditMediaTool = Effect.fn("OpenBotToolRouter.creditMediaTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const calledAt = Date.now();
    const agentId = this.#conversation.agentForThread(params.threadId);
    const tools = this.#creditMediaTools;
    if (!agentId || !tools) return fail(sourceText("error.billing.mediaSignInRequired"));
    const threadId = this.#conversation.publicThreadId(agentId, params.threadId);
    const sendLate = request.answerBeforeMs === undefined ? null : this.#attention.lateNoteSender(agentId, threadId);
    const answerBefore =
      sendLate && request.answerBeforeMs !== undefined
        ? { at: calledAt + request.answerBeforeMs, late: sendLate }
        : undefined;
    const messageId = n10.responseAttachmentMessageId(params.threadId, params.turnId, params.callId);
    if (
      params.tool !== n9.LIST_MEDIA_MODELS_TOOL &&
      this.#conversation.ensureSnapshot(agentId, threadId).messages.some(({ id }) => id === messageId)
    ) {
      return ok({ status: "shown", messageId });
    }
    const channelId = this.#channels.store.channelForThread(threadId);
    const approval = (reason: string) => {
      const parts = channelId ? dm(tf("W", { reason, channelName: this.#channels.store.get(channelId).name })) : null;
      return toolApproval(
        request.id,
        agentId,
        threadId,
        params.turnId,
        Array.isArray(parts) ? parts.filter(isString).join(" ") : reason,
      );
    };
    return yield* tools.handle({
      agentId,
      turnId: params.turnId,
      tool: params.tool,
      arguments: params.arguments,
      readInputs: (paths) => this.#readCreditMediaInputs(agentId, paths),
      approve: (reason, offer) =>
        this.#attention.awaitMediaApproval(client, request, approval(reason), offer).pipe(
          Effect.map((answer) => ({
            accepted: answer.decision === "accept",
            choice: answer.choice ?? null,
            via: answer.decision === "cancel" ? null : answer.via,
          })),
        ),
      hold: (reason, hold) => this.#attention.awaitCreditsHold(client, request, approval(reason), hold),
      requesters: this.#turnRequesters(agentId, params.turnId),
      ...(answerBefore ? { answerBefore } : {}),
      show: (media: n9.CreditMediaShown) =>
        Effect.uninterruptible(
          this.#addGeneratedMessage({
            agentId,
            threadId,
            turnId: params.turnId,
            messageId,
            file: { bytes: media.bytes, name: media.name, mimeType: media.mimeType },
            text: "",
            itemType: media.itemType,
            eventType: "response.attachments-added",
            detail: () => ({ turnId: params.turnId, messageId, attachmentCount: 1 }),
            imageGeneration: media.imageGeneration,
            videoGeneration: media.videoGeneration,
          }),
        ),
    });
  });

  #readCreditMediaInputs(agentId: string, paths: readonly string[]) {
    if (paths.length === 0) return Effect.succeed([]);
    return Effect.acquireUseRelease(
      this.#attachments.openSources(agentId, [...paths], { allowAnyReadablePath: true }),
      (sources) =>
        Effect.tryPromise({
          try: () =>
            Promise.all(
              paths.map(async (path, index) => {
                const source = sources[index];
                if (!source) {
                  const missing = tf("X", { path, found: false });
                  throw new n9.CreditMediaToolInputFailed(isString(missing) ? missing : `${path} was not found.`);
                }
                const { size } = await source.handle.stat();
                const mimeType = attachmentMimeTypeForName(path);
                const problem = tf("X", { path, found: true, size, mimeType });
                if (isString(problem)) {
                  throw new n9.CreditMediaToolInputFailed(problem);
                }
                if (size > CREDIT_MEDIA_INPUT_LIMIT_BYTES) {
                  throw new n9.CreditMediaToolInputFailed(
                    `${path} is larger than ${CREDIT_MEDIA_INPUT_LIMIT_BYTES / 1024 / 1024} MB. Make a smaller copy first.`,
                  );
                }
                if (!CREDIT_MEDIA_INPUT_TYPES.some((type) => type === mimeType)) {
                  throw new n9.CreditMediaToolInputFailed(`${path} is not a PNG, JPEG or WebP picture.`);
                }
                const bytes = Buffer.alloc(size);
                const { bytesRead } = await source.handle.read(bytes, 0, size, 0);
                return new Uint8Array(bytes.subarray(0, bytesRead));
              }),
            ),
          catch: (error) =>
            error instanceof n9.CreditMediaToolInputFailed
              ? error
              : new n9.CreditMediaToolInputFailed("OpenBot could not read the input pictures."),
        }),
      (sources) => Effect.promise(() => Promise.allSettled(sources.map((source) => source.handle.close()))),
    ).pipe(
      Effect.catch((failure) =>
        Effect.fail(
          failure instanceof n9.CreditMediaToolInputFailed
            ? failure
            : new n9.CreditMediaToolInputFailed("OpenBot could not open the input pictures."),
        ),
      ),
    );
  }

  readonly #mcpServerTool = Effect.fn("OpenBotToolRouter.mcpServerTool")(function* (
    this: OpenBotToolRouter,
    client: AgentClient,
    request: n4.AppServerRequest,
    params: n4.DynamicToolCallParams,
  ) {
    const agentId = this.#conversation.agentForThread(params.threadId);
    const servers = this.#mcpServers;
    if (!agentId || !servers || !n12.isMcpServerTool(params.tool)) {
      return fail(sourceText("error.agent.toolRequestInvalid"));
    }
    const threadId = this.#conversation.publicThreadId(agentId, params.threadId);
    const agent = this.#store.list().find((candidate) => candidate.id === agentId);
    const computerUse = agent ? agentComputerUseEnabled(agent) : false;
    const agentServers = { ...servers, builtIn: () => agentMcpServers(servers.builtIn(), computerUse) };
    return yield* n12.handleMcpServerTool(agentServers, {
      tool: params.tool,
      agentId,
      arguments: params.arguments,
      approve: (reason, cwd) =>
        this.#attention
          .awaitToolApproval(
            client,
            request,
            toolApproval(request.id, agentId, threadId, params.turnId, reason, { cwd: cwd ?? null }),
          )
          .pipe(
            Effect.map((decision) => decision === "accept"),
            toToolOperationFailed,
          ),
      keysFromPerson: (values) => this.#keysFromPerson(agentId, params.turnId, threadId, values),
      requestSignIn: (config) => toolStep(() => this.#postMcpSignInCard(agentId, threadId, params.turnId, config)),
      added: (config) => this.#recordMcpServerAdder(agentId, params.turnId, config),
      removed: (mcpServerId) => this.#keepMcpServerOwners(this.#mcpServerOwners?.removed(mcpServerId)),
    });
  });

  readonly #keysFromPerson = Effect.fn("OpenBotToolRouter.keysFromPerson")(function* (
    this: OpenBotToolRouter,
    agentId: string,
    turnId: string,
    threadId: string,
    values: readonly string[],
  ) {
    if (this.#messaging.store.linkForThread(threadId)) return false;
    const channelId = this.#channels.store.channelForThread(threadId);
    if (!channelId) return this.#requestedByPerson(agentId, turnId, threadId);
    for (const value of values) {
      const token = value.trim().split(/\s+/u).at(-1) ?? value;
      const holds = yield* this.#channels
        .localRequestHolds(channelId, agentId, turnId, token)
        .pipe(Effect.catch(() => Effect.succeed(false)));
      if (!holds) return false;
    }
    return true;
  });

  readonly #searchSignIns = Effect.fn("OpenBotToolRouter.searchSignIns")(function* (
    this: OpenBotToolRouter,
    agentId: string,
    params: n4.DynamicToolCallParams,
  ) {
    const servers = this.#mcpServers;
    if (!servers || params.tool !== "tool_search") return [];
    const configs = servers.list();
    const names = new Set(
      n18.namesInSearch(
        params,
        configs.map(({ name }) => name),
      ),
    );
    if (names.size === 0) return [];
    const threadId = this.#conversation.publicThreadId(agentId, params.threadId);
    return yield* n12
      .searchSignIns(
        servers,
        configs.filter(({ name }) => names.has(name)),
        (config) => toolStep(() => this.#postMcpSignInCard(agentId, threadId, params.turnId, config)),
      )
      .pipe(
        Effect.catch((failure) => {
          logger.warn("A tool search could not test an MCP server.", {
            error: servers.redact(n14.profileToolErrorMessage(failure.cause)),
          });
          return Effect.succeed([]);
        }),
      );
  });

  #recordMcpServerAdder(agentId: string, turnId: string, config: McpServerConfig) {
    const [personId, ...others] = this.#turnRequesters(agentId, turnId);
    if (personId === undefined || others.length > 0 || !(this.#channels.hooks.remotePerson?.(personId) ?? false)) {
      return Effect.void;
    }
    return this.#keepMcpServerOwners(this.#mcpServerOwners?.added(config.id, personId));
  }

  #keepMcpServerOwners(change: Effect.Effect<void, { readonly cause: unknown }> | undefined): Effect.Effect<void> {
    if (!change) return Effect.void;
    return change.pipe(
      Effect.catch((failure) =>
        Effect.sync(() =>
          logger.warn("OpenBot could not update who added an MCP server.", {
            error: failure.cause instanceof Error ? failure.cause.name : "unknown",
          }),
        ),
      ),
    );
  }

  #postMcpSignInCard(agentId: string, threadId: string, turnId: string, config: McpServerConfig): void {
    const itemType = mcpSignInItemType({ mcpServerId: config.id });
    const messages = this.#conversation.ensureSnapshot(agentId, threadId).messages;
    if (messages.some((message) => message.turnId === turnId && message.itemType === itemType)) return;
    this.#postSystemCard(agentId, threadId, turnId, {
      itemType,
      text: sourceText("status.agent.mcpSignInRequested", { name: config.name }),
      eventType: "mcp.sign_in_requested",
      detail: { mcpServerId: config.id },
    });
    this.#hooks.mcpSignInRequested(agentId, threadId, config.name);
  }

  #runRoutinePause(
    params: n4.DynamicToolCallParams,
    senderAgentId: string,
  ): { agentId: string; routineId: string; scheduledFor: string } | null {
    const activeIds = this.#routines
      .listFor(senderAgentId)
      .filter((routine) => routine.active)
      .map((routine) => routine.id);
    const senders = this.#mailbox
      .findDeliveriesByTurn(senderAgentId, params.turnId)
      .map(({ delivery }) => delivery.sender);
    return decodeRoutinePause(
      tf("Z", {
        senderAgentId,
        args: isDynamicRecord(params.arguments) ? params.arguments : null,
        activeIds,
        senders,
      }),
    );
  }

  endQuietRoutineRun(turnId: string): void {
    if (callToolRouterState<boolean>("toolRouterState.routineRunHas", { instance: this.#state, turnId }))
      this.#endRoutineRunTurn(turnId, "quiet", null);
  }

  #endRoutineRunTurn(
    turnId: string,
    ended: "failed" | "quiet",
    params: n4.DynamicToolCallParams | null,
  ): ("resumed" | "kept" | "failed")[] {
    const runTurn =
      callToolRouterState<RoutineRunTurn | null>("toolRouterState.routineRunGet", {
        instance: this.#state,
        turnId,
      }) ?? undefined;
    this.#noteRoutineRunTurn(turnId, { ended: runTurn?.ended === "failed" ? "failed" : ended, paused: [] });
    return (runTurn?.paused ?? []).map((pause) => this.#routines.resumeAfterRunPause(pause, params));
  }

  #noteRoutineRunTurn(turnId: string, state: RoutineRunTurn): void {
    callToolRouterState<null>("toolRouterState.routineRunSet", {
      instance: this.#state,
      turnId,
      state,
      maxTurns: ROUTINE_RUN_TURNS,
    });
  }

  #runsAgentTask(agentId: string, threadId: string, turnId: string): boolean {
    return tfb("aa", {
      isStartedTaskThread: this.#tasks.isStartedTaskThread(agentId, threadId),
      firstSenderKind: this.#mailbox.findDeliveriesByTurn(agentId, turnId)[0]?.delivery.sender.kind ?? null,
      hasChannel: Boolean(this.#channels.store.channelForThread(threadId)),
      hasLink: Boolean(this.#messaging.store.linkForThread(threadId)),
    });
  }

  #servesTeammateRequest(agentId: string, turnId: string, executionThreadId: string): boolean {
    return tfb("ab", {
      deliveryCount: this.#mailbox.findDeliveriesByTurn(agentId, turnId).length,
      openTeammateCount: this.#mailbox.openTeammateRequestIds(agentId, turnId).length,
      hasChannel: Boolean(this.#channels.store.channelForThread(executionThreadId)),
    });
  }

  #requestedOnlyByTeammates(agentId: string, turnId: string): boolean {
    return tfb("ac", {
      agentId,
      deliveries: this.#mailbox.findDeliveriesByTurn(agentId, turnId).map(({ delivery }) => ({
        senderKind: delivery.sender.kind,
        senderAgentId: delivery.sender.kind === "agent" ? delivery.sender.agentId : null,
      })),
    });
  }

  #requestedByPerson(agentId: string, turnId: string, threadId: string): boolean {
    return tfb("ad", {
      inPerson: this.#requestedInPersonChat(agentId, turnId, threadId),
      remote: this.#mailbox
        .findDeliveriesByTurn(agentId, turnId)
        .map(({ delivery }) => this.#remoteMember(delivery.messageId)),
    });
  }

  #requestedByAdministrator(agentId: string, turnId: string, threadId: string): boolean {
    return tfb("ae", {
      inPerson: this.#requestedInPersonChat(agentId, turnId, threadId),
      admin: this.#turnRequesters(agentId, turnId).map((personId) => this.#personCanAdminister(personId)),
    });
  }

  #requestersCanAdminister(agentId: string, turnId: string): boolean {
    return this.#turnRequesters(agentId, turnId).every((personId) => this.#personCanAdminister(personId));
  }

  #requestedInPersonChat(agentId: string, turnId: string, threadId: string): boolean {
    const executionThreadId = this.#conversation.publicThreadId(agentId, threadId);
    return tfb("af", {
      kinds: this.#mailbox.findDeliveriesByTurn(agentId, turnId).map(({ delivery }) => delivery.sender.kind),
      exec: this.#conversation.isExecutionThread(executionThreadId),
      person: this.#tasks.isPersonThread(agentId, executionThreadId),
      link: Boolean(this.#messaging.store.linkForThread(executionThreadId)),
      channel: Boolean(this.#channels.store.channelForThread(executionThreadId)),
    });
  }

  #withBrowserPrimer(threadId: string, result: n4.DynamicToolResult): n4.DynamicToolResult {
    if (
      callToolRouterState<boolean>("toolRouterState.browserSchemasHas", {
        instance: this.#state,
        threadId,
      })
    )
      return result;
    callToolRouterState<boolean>("toolRouterState.browserSchemasAdd", {
      instance: this.#state,
      threadId,
    });
    return {
      ...result,
      contentItems: [
        ...result.contentItems,
        { type: "inputText", text: JSON.stringify({ browserTools: n18.browserToolsPrimer() }) },
      ],
    };
  }

  #channelBrowserRefusal(threadId: string, agentId: string): n4.DynamicToolResult | null {
    const channelId = this.#channels.store.channelForThread(threadId);
    if (!channelId || !this.#channels.store.exists(channelId)) return null;
    const channel = this.#channels.store.get(channelId);
    if (channelAllowsBrowser(channel, agentId)) return null;
    const browserAgent = channelBrowserAgent(channel);
    const refusal = dmr(
      tf(
        "ag",
        typeof browserAgent === "string"
          ? {
              hasAgent: true,
              name: this.#channels.hooks.agents().find((agent) => agent.id === browserAgent)?.name ?? browserAgent,
              agentId: browserAgent,
            }
          : { hasAgent: false },
      ),
    );
    const items = refusal.contentItems;
    const text = Array.isArray(items) && isDynamicRecord(items[0]) && isString(items[0].text) ? items[0].text : "";
    return { success: false, contentItems: [{ type: "inputText", text }] };
  }

  #remoteMember(messageId: string): boolean {
    const member = this.#mailbox.senderMember(messageId);
    return member !== undefined && (this.#channels.hooks.remotePerson?.(member.id) ?? false);
  }

  #turnRequesters(agentId: string, turnId: string): string[] {
    const ids = new Set<string>();
    for (const { delivery } of this.#mailbox.findDeliveriesByTurn(agentId, turnId)) {
      if (delivery.sender.kind !== "user") continue;
      ids.add(this.#mailbox.senderMember(delivery.messageId)?.id ?? SIGNED_OUT_CHANNEL_MEMBER_ID);
    }
    return [...ids];
  }

  #chromeRequesters(agentId: string, turnId: string): string[] {
    const deliveries = this.#mailbox.findDeliveriesByTurn(agentId, turnId);
    return deliveries.some(({ delivery }) => this.#fromChrome(delivery.id))
      ? this.#turnRequesters(agentId, turnId)
      : [];
  }

  #turnRequestContext(agentId: string, turnId: string, threadId: string) {
    const turnDeliveries = this.#mailbox.findDeliveriesByTurn(agentId, turnId);
    const messagingReturn = turnDeliveries
      .map(({ delivery }) => this.#mailbox.messagingOrigin(delivery.id))
      .find((origin) => origin !== null);
    const senderTaskId =
      turnDeliveries
        .map(({ delivery }) => this.#mailbox.taskIdForDelivery(delivery.id))
        .find((taskId) => taskId !== null) ??
      this.#tasks.taskForThread(this.#conversation.publicThreadId(agentId, threadId));
    return { turnDeliveries, messagingReturn, senderTaskId };
  }

  #memberRequesters(agentId: string, turnId: string): string[] {
    const ids = new Set<string>();
    for (const { delivery } of this.#mailbox.findDeliveriesByTurn(agentId, turnId)) {
      if (delivery.sender.kind === "agent") {
        for (const id of this.#mailbox.requesterIds(delivery.messageId)) ids.add(id);
        continue;
      }
      const member = this.#mailbox.senderMember(delivery.messageId);
      if (member && this.#remoteMember(delivery.messageId)) ids.add(member.id);
    }
    return [...ids];
  }

  #reachableAgents(senderAgentId: string, requesterIds: readonly string[]): AgentSummary[] {
    return this.#hooks
      .listAgents()
      .filter(
        (agent) =>
          agent.id === senderAgentId ||
          requesterIds.every((personId) =>
            tfb("ah", { level: this.#channels.hooks.personAgentLevel?.(personId, agent.id) ?? "manage" }),
          ),
      );
  }

  #workflowMemberAccess(agentId: string, turnId: string): WorkflowMemberAccess | null {
    const memberIds = this.#memberRequesters(agentId, turnId);
    if (memberIds.length === 0) return null;
    return {
      admin: memberIds.every((personId) => this.#personCanAdminister(personId)),
      agentLevel: (targetAgentId) => {
        const level = tfs("ai", {
          levels: memberIds.map(
            (personId) => this.#channels.hooks.personAgentLevel?.(personId, targetAgentId) ?? "none",
          ),
        });
        if (level === "view" || level === "chat" || level === "manage") return level;
        return "none";
      },
    };
  }

  #fromRemoteMember(agentId: string, turnId: string): boolean {
    return this.#mailbox
      .findDeliveriesByTurn(agentId, turnId)
      .some(({ delivery }) => this.#remoteMember(delivery.messageId));
  }

  postVaultNote(agentId: string, threadId: string, turnId: string, text: string): void {
    this.#postSystemCard(agentId, threadId, turnId, {
      itemType: VAULT_CHANGE_ITEM_TYPE,
      text,
      eventType: "vault.changed",
      detail: {},
    });
  }

  #postSystemCard(
    agentId: string,
    threadId: string,
    turnId: string,
    card: {
      itemType: string;
      text: string;
      eventType: string;
      detail: { appId: string } | { mcpServerId: string } | { settingId: string } | Record<string, never>;
    },
  ): void {
    const snapshot = structuredClone(this.#conversation.ensureSnapshot(agentId, threadId));
    const message: ConversationMessage = {
      id: randomUUID(),
      turnId,
      author: "system",
      source: "system",
      status: "completed",
      createdAt: new Date().toISOString(),
      itemType: card.itemType,
      text: card.text,
    };
    snapshot.messages.push(message);
    snapshot.revision = this.#store.database.persistConversationChanges({
      agentId,
      threadId,
      activeTurnId: snapshot.activeTurnId,
      changedMessages: [message],
      eventType: card.eventType,
      detail: card.detail,
    });
    this.#conversation.setSnapshot(agentId, snapshot);
    this.#conversation.publishConversation(snapshot);
  }

  readonly #captureApprovalReason = Effect.fn("OpenBotToolRouter.captureApprovalReason")(function* (
    host: n16.ScreenCaptureHost,
    capture: n16.ScreenCaptureRequest,
  ) {
    if (capture.target === "region") {
      const { x, y, width, height } = capture.region;
      return dms(tf("captureReason", { kind: "region", x, y, width, height }));
    }
    if (capture.target === "window") {
      const listed = yield* Effect.result(host.listSources());
      if (Result.isFailure(listed)) return captureFailure(listed.failure);
      const window = listed.success.windows.find(({ id }) => id === capture.windowId);
      if (!window) return fail(dms(tf("ak", { kind: "window" })));
      return dms(tf("captureReason", { kind: "window", name: window.name }));
    }
    const displays = yield* host.listDisplays();
    const display = capture.displayId
      ? displays.find(({ id }) => id === capture.displayId)
      : displays.find(({ primary }) => primary);
    if (capture.displayId && !display) return fail(dms(tf("ak", { kind: "display" })));
    return dms(tf("captureReason", { kind: "display", name: display?.name ?? "" }));
  });

  readonly #showCapture = Effect.fn("OpenBotToolRouter.showCapture")(function* (
    this: OpenBotToolRouter,
    agentId: string,
    threadId: string,
    params: n4.DynamicToolCallParams,
    messageId: string,
    image: n16.ScreenCaptureImage,
  ) {
    yield* this.#addGeneratedMessage({
      agentId,
      threadId,
      turnId: params.turnId,
      messageId,
      file: {
        bytes: image.png,
        name: `Screen capture ${new Date().toISOString().replace(/[:.]/gu, "-")}.png`,
        mimeType: "image/png",
      },
      text: "",
      itemType: "agent_attachment",
      eventType: "response.attachments-added",
      detail: () => ({ turnId: params.turnId, messageId, attachmentCount: 1 }),
    });
    return {
      success: true,
      contentItems: [
        {
          type: "inputText",
          text: tfs("al", { messageId, sourceName: image.sourceName, width: image.width, height: image.height }),
        },
        { type: "inputImage", imageUrl: `data:image/png;base64,${Buffer.from(image.png).toString("base64")}` },
      ],
    } satisfies n4.DynamicToolResult;
  }, Effect.uninterruptible);

  readonly #createAgent = Effect.fn("OpenBotToolRouter.createAgent")(
    function* (
      this: OpenBotToolRouter,
      params: n4.DynamicToolCallParams,
      senderAgentId: string,
      folderRequest: () => n6.AgentFolderToolRequest,
    ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
      const args = n14.createAgentToolSchema.parse(params.arguments, { reportInput: true });
      const hue = args.avatarHue ?? null;
      const caller = this.#requireAgent(senderAgentId);
      const listed = this.#hooks.listModels();
      const statuses = this.#hooks.providerStatuses();
      const named = n13.requestedToolModel(args, listed, statuses);
      if (named) n13.requireRunnableProvider(named, statuses);
      const own =
        named === null
          ? rules<{ refused: boolean; position: number | null }>("inheritedModel", {
              provider: caller.provider,
              model: caller.model,
              listed: listed.map(({ provider, id }) => ({ provider, id })),
            })
          : null;
      const inherited = own === null || own.position === null ? null : (listed[own.position] ?? null);
      if (own?.refused) {
        throw new AgentSettingsRefused(sourceText("error.agent.creatorModelNotListed", { model: caller.model }));
      }
      if (inherited && args.reasoningEffort !== undefined) n13.requireReasoningEffort(inherited, args.reasoningEffort);
      const folderPlan =
        args.folders === undefined
          ? null
          : yield* Effect.interruptible(
              n6.planAgentFolderGrant(
                null,
                args.folders,
                (folders) => sourceText("status.agent.newAgentFolders", { agent: args.name, folders }),
                folderRequest(),
              ),
            );
      if (folderPlan?.kind === "answer") return folderPlan.response;
      let folderNotes = folderPlan?.notes ?? [];
      let foldersAdded: string[] = [];
      const requested = named ?? inherited;
      const reasoningEffort = args.reasoningEffort ?? (inherited ? caller.reasoningEffort : undefined);
      const lateEffort = requested === null ? args.reasoningEffort : undefined;
      const sectionId = this.#sidebarLayout?.getSnapshot().agentAssignments[senderAgentId] ?? null;
      const limits: Pick<UpdateAgentInput, "access" | "computerUse"> = {
        ...(workspaceAccessEnforced(caller) ? { access: "workspace" } : {}),
        ...(agentComputerUseEnabled(caller) ? {} : { computerUse: false }),
      };
      const { messagingReturn, senderTaskId } = this.#turnRequestContext(senderAgentId, params.turnId, params.threadId);
      const request: TeammateRequestSender = {
        agentId: senderAgentId,
        requesterIds: this.#memberRequesters(senderAgentId, params.turnId),
        ...(messagingReturn ? { messagingReturn } : {}),
        ...(senderTaskId ? { senderTaskId } : {}),
      };
      const create = (assign?: (agentId: string) => Effect.Effect<SidebarLayoutSnapshot, StoredStateFailure>) =>
        this.#hooks.createAgent(
          tr<CreateAgentInput>("createAgentInput", {
            args: {
              name: args.name,
              description: args.description,
              initialMessage: args.initialMessage,
            },
            avatarSeed: args.avatarSeed ?? randomUUID(),
            avatarHue: hue,
            requested,
            reasoningEffort: reasoningEffort ?? null,
            inherited: inherited !== null,
            callerProviderAccountId: caller.providerAccountId ?? null,
          }),
          (agent) =>
            Effect.gen({ self: this }, function* () {
              if (assign) yield* assign(agent.id).pipe(toToolOperationFailed);
              if (
                !this.#approvalAutomation.autoApproves(caller.id) &&
                this.#approvalAutomation.autoApproves(agent.id)
              ) {
                yield* this.#approvalAutomation
                  .set({ agentId: agent.id, autoApprove: false })
                  .pipe(toToolOperationFailed);
              }
              if (lateEffort !== undefined) {
                const models = this.#hooks.listModels();
                const model = models.find(
                  (candidate) => candidate.provider === agent.provider && candidate.id === agent.model,
                );
                if (!model) {
                  throw new Error(
                    sourceText("error.agent.modelNotListed", {
                      model: agent.model,
                      models: n13.modelList(models, agent.provider),
                    }),
                  );
                }
                n13.requireReasoningEffort(model, lateEffort);
              }
              if (folderPlan && folderPlan.paths.length > 0) {
                const granted = yield* n6.grantAgentFolders(folderPlan.folders, agent.id, folderPlan.paths);
                foldersAdded = granted.added;
                folderNotes = [...folderNotes, ...granted.notes];
              }
              const configured = this.#store.get(agent.id) ?? agent;
              const update = tr<UpdateAgentInput | null>("createAgentUpdateInput", {
                agentId: agent.id,
                hasTitle: args.title !== undefined,
                title: args.title ?? null,
                hasLateEffort: lateEffort !== undefined,
                lateEffort: lateEffort ?? null,
                limits,
              });
              if (!update) return configured;
              return yield* this.#store.updateAgent(update).pipe(toToolOperationFailed);
            }).pipe(Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause })))),
          request,
        );
      const sidebar = this.#sidebarLayout;
      const created =
        sidebar && sectionId !== null
          ? yield* sidebar.withProfileAssignment(sectionId, create).pipe(toToolOperationFailed)
          : yield* create().pipe(toToolOperationFailed);
      const snapshot = this.#conversation.ensureSnapshot(senderAgentId, params.threadId);
      this.#mailboxSync.syncMailboxMessages(snapshot);
      this.#conversation.emitConversation(snapshot);
      return tr<OpenBotToolResponse>("createAgentResponse", { created, foldersAdded, folderNotes });
    },
    Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause }))),
    Effect.uninterruptible,
  );

  readonly #updateProfile = Effect.fn("OpenBotToolRouter.updateProfile")(
    function* (
      this: OpenBotToolRouter,
      params: n4.DynamicToolCallParams,
      senderAgentId: string,
    ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
      const args = n14.updateProfileToolSchema.parse(params.arguments, { reportInput: true });
      const {
        agentId,
        avatarHue,
        avatarPath,
        provider,
        model,
        reasoningEffort,
        providerAccountId,
        backupModels,
        access,
        computerUse,
        ...fields
      } = args;
      const precheck = tfr("ap", { args });
      if (isString(precheck.die)) throw new Error(precheck.die);
      const runtimeRequest = { provider, model, reasoningEffort };
      if (
        Object.values(fields).every((value) => value === undefined) &&
        Object.values(runtimeRequest).every((value) => value === undefined) &&
        providerAccountId === undefined &&
        backupModels === undefined &&
        access === undefined &&
        computerUse === undefined &&
        avatarHue === undefined &&
        avatarPath === undefined
      ) {
        throw new Error("At least one profile field is required.");
      }
      const sender = this.#hooks.listAgents().find((agent) => agent.id === senderAgentId);
      if (!sender) throw new Error("The calling agent no longer exists.");
      const target = this.#requireAgent(agentId);
      if (n14.widensAgentSettings(target, access, computerUse)) {
        return fail(sourceText("error.agent.onlyUserWidensSettings"));
      }
      const accountFor = (ownProvider: AgentProvider) =>
        providerAccountId !== undefined
          ? (providerAccountId ?? undefined)
          : ownProvider === target.provider
            ? target.providerAccountId
            : undefined;
      const requestedProvider = provider ?? target.provider;
      const accountModels = this.#hooks.agentModels({
        provider: requestedProvider,
        providerAccountId: accountFor(requestedProvider),
      });
      const poolModel =
        !providerAccountId && model !== undefined ? this.#hooks.poolModel?.(requestedProvider, model) : undefined;
      const statuses = this.#hooks.providerStatuses();
      const runtime = n13.requestedRuntime(
        target,
        runtimeRequest,
        poolModel ? [...accountModels, poolModel] : accountModels,
        statuses,
      );
      n13.requireRunnableChange(target, runtime, statuses);
      const own = tr<AgentModelChoice>("profileOwnChoice", {
        target,
        runtime,
        hasProviderAccountId: providerAccountId !== undefined,
        providerAccountId: providerAccountId ?? null,
      });
      const backups =
        backupModels === undefined
          ? undefined
          : n13.requestedBackupModels(
              backupModels,
              (choice) => this.#hooks.agentModels(choice),
              this.#hooks.providerAccounts,
              own,
              statuses,
              target.backupModels,
            );
      const image =
        avatarPath === undefined
          ? undefined
          : yield* loadAvatarFile(avatarPath, sender.workspacePath, this.#avatarDecoder).pipe(toToolOperationFailed);
      const input = tr<UpdateAgentInput>("updateProfileInput", {
        args: {
          agentId,
          ...fields,
          ...(providerAccountId === undefined ? {} : { providerAccountId }),
          ...(avatarHue === undefined ? {} : { avatarHue }),
        },
        runtime,
        hasBackups: backups !== undefined,
        backups: backups ?? null,
        restriction: n14.restrictionInput(access, computerUse),
      });
      let updated = yield* this.#hooks.updateAgent(input, senderAgentId).pipe(toToolOperationFailed);
      if (image !== undefined) updated = yield* this.#hooks.setAvatar(agentId, image).pipe(toToolOperationFailed);
      else if (args.avatarSeed !== undefined)
        updated = yield* this.#hooks.setAvatar(agentId, null).pipe(toToolOperationFailed);
      return tr<OpenBotToolResponse>("updateProfileResponse", {
        updated,
        reasoning: n13.agentReasoningEffort(
          updated,
          this.#hooks.agentModels({ provider: updated.provider, providerAccountId: updated.providerAccountId }),
        ),
        accountSetup: n13.agentAccountSetup(updated),
        access: workspaceAccessEnforced(updated) ? "workspace" : "full",
        computerUse: agentComputerUseEnabled(updated),
      });
    },
    Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause }))),
    Effect.uninterruptible,
  );

  readonly #react = Effect.fn("OpenBotToolRouter.react")(
    function* (
      this: OpenBotToolRouter,
      params: n4.DynamicToolCallParams,
      senderAgentId: string,
    ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
      const args = params.arguments;
      if (!n4.isRecord(args) || !isMessageReaction(args.emoji)) {
        throw new Error("emoji must be exactly one complete Unicode emoji.");
      }
      if (this.#conversation.isExecutionThread(this.#conversation.publicThreadId(senderAgentId, params.threadId))) {
        return fail(tm({ key: "reactThread" }));
      }
      const delivery = this.#mailbox
        .findDeliveriesByTurn(senderAgentId, params.turnId)
        .findLast((candidate) => candidate.delivery.sender.kind === "user");
      if (!delivery) return fail(tm({ key: "reactNoUser" }));
      const emoji = args.emoji;
      yield* this.#mailbox
        .setReaction(senderAgentId, delivery.delivery.id, { kind: "agent", agentId: senderAgentId }, emoji)
        .pipe(toToolOperationFailed);
      const snapshot = this.#conversation.ensureSnapshot(senderAgentId, params.threadId);
      this.#mailboxSync.syncMailboxMessages(snapshot);
      this.#conversation.emitConversation(snapshot);
      return ok({ status: "reacted", messageId: delivery.delivery.id, emoji: args.emoji });
    },
    Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause }))),
    Effect.uninterruptible,
  );

  readonly #pin = Effect.fn("OpenBotToolRouter.pin")(
    function* (
      this: OpenBotToolRouter,
      params: n4.DynamicToolCallParams,
      senderAgentId: string,
    ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
      const args = n4.isRecord(params.arguments) ? params.arguments : {};
      const quote = typeof args.quote === "string" ? args.quote.trim() : "";
      const pinned = args.pinned !== false;
      const threadId = this.#conversation.publicThreadId(senderAgentId, params.threadId);
      const turnMessages = this.#mailbox
        .findDeliveriesByTurn(senderAgentId, params.turnId)
        .filter((candidate) => candidate.delivery.sender.kind === "user")
        .map((candidate) => candidate.delivery.id);
      const target = quote
        ? this.#messagePins.findByQuote(senderAgentId, threadId, quote, { exclude: new Set(turnMessages), pinned })?.id
        : turnMessages.at(-1);
      if (!target) return fail(tm({ key: "pinNoTarget", quote, pinned }));
      const result = yield* this.#messagePins
        .setByAgent({ agentId: senderAgentId, threadId, messageId: target, pinned })
        .pipe(toToolOperationFailed);
      if (result.refused) return fail(tm({ key: "pinRefused", refused: result.refused }));
      const taskId = this.#tasks.taskForThread(threadId);
      return ok(
        tfr("au", {
          taskId,
          senderAgentId,
          pinned,
          messageId: target,
          pins: result.snapshot.pins.map((pin) => ({
            taskId: pin.taskId ?? null,
            text: pin.text,
            pinnedBy: pin.pinnedBy,
          })),
        }).ok,
      );
    },
    Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause }))),
    Effect.uninterruptible,
  );

  readonly #sendMessage = Effect.fn("OpenBotToolRouter.sendMessage")(
    function* (
      this: OpenBotToolRouter,
      params: n4.DynamicToolCallParams,
      senderAgentId: string,
    ): Effect.fn.Return<OpenBotToolResponse, ToolOperationFailed> {
      const rawArgs = isDynamicRecord(params.arguments) ? params.arguments : null;
      const requesterIds = this.#memberRequesters(senderAgentId, params.turnId);
      const agents = this.#reachableAgents(senderAgentId, requesterIds);
      const argsPlan = tr<
        | { throwUnknown: string }
        | { throwMessage: string }
        | {
            ok: {
              recipientIds: string[];
              paths: string[];
              replyReference: string | null;
              text: string;
              hasExpectsReply: boolean;
              expectsReply: boolean | null;
            };
          }
      >("sendMessageArgs", {
        tool: params.tool,
        senderAgentId,
        identifierLimit: INPUT_LIMITS.identifier,
        args: rawArgs,
        knownIds: agents.map((agent) => agent.id),
      });
      if ("throwUnknown" in argsPlan) {
        throw new Error(
          unknownAgentMessage(
            argsPlan.throwUnknown,
            agents.filter((candidate) => candidate.id !== senderAgentId),
          ),
        );
      }
      if ("throwMessage" in argsPlan) throw new Error(argsPlan.throwMessage);
      const { recipientIds: recipientValues, paths, replyReference, text, hasExpectsReply } = argsPlan.ok;
      const expectsReply =
        hasExpectsReply && typeof argsPlan.ok.expectsReply === "boolean" ? argsPlan.ok.expectsReply : undefined;
      const { turnDeliveries, messagingReturn, senderTaskId } = this.#turnRequestContext(
        senderAgentId,
        params.turnId,
        params.threadId,
      );
      const replyTo = replyReference ? this.#mailbox.replyReferenceMessageId(replyReference) : null;
      const replyPlan = tr<{ error: string | null; answeredRequestIds: string[] }>("sendMessageReply", {
        replyReference,
        replyTo: replyTo ?? null,
        recipientIds: recipientValues,
        turnDeliveries,
      });
      if (replyPlan.error !== null) return fail(replyPlan.error);
      const answeredRequestIds = replyPlan.answeredRequestIds;
      const threadRequestIds = replyTo
        ? answeredRequestIds
        : answeredRequestIds.filter(
            (requestId) =>
              this.#mailbox.expectsReply(requestId) || this.#mailbox.sideThreadWaitsFor(senderAgentId, requestId),
          );
      const answerTaskIds = new Set(
        threadRequestIds.map((requestId) => this.#mailbox.answerTaskId(senderAgentId, requestId, recipientValues)),
      );
      const [answerTaskId = null] = answerTaskIds.size === 1 ? answerTaskIds : [];
      const taskId = answerTaskId && this.#tasks.threadId(answerTaskId) !== null ? answerTaskId : undefined;
      const messaging = this.#mailbox.answerReturn(answeredRequestIds, recipientValues);
      const receipt = yield* this.#mailbox
        .enqueue(
          tr<Parameters<MailboxStore["enqueue"]>[0]>("sendMessageEnqueue", {
            senderAgentId,
            requesterIds,
            recipientIds: recipientValues,
            text,
            paths,
            replyToMessageId: replyTo ?? null,
            hasExpectsReply: expectsReply !== undefined,
            expectsReply: expectsReply ?? null,
            messaging,
            messagingReturn,
            senderTaskId,
            taskId,
            idempotencyKey: toolCallIdempotencyKey(params),
          }),
        )
        .pipe(toToolOperationFailed);
      const deliveries = yield* Effect.forEach(
        receipt.deliveries,
        (delivery) =>
          this.#hooks.steerAgentMessage(delivery.recipientAgentId, delivery.id).pipe(
            Effect.map((steer) => {
              this.#mailboxSync.emitQueue(delivery.recipientAgentId);
              this.#drain.scheduleDrain(delivery.recipientAgentId);
              return sentDelivery(delivery, steer);
            }),
          ),
        { concurrency: "unbounded" },
      );
      const snapshot = this.#conversation.ensureSnapshot(senderAgentId, params.threadId);
      this.#mailboxSync.syncMailboxMessages(snapshot);
      this.#conversation.emitConversation(snapshot);
      return { success: true, contentItems: [{ type: "inputText", text: JSON.stringify({ ...receipt, deliveries }) }] };
    },
    Effect.catchDefect((cause) => Effect.fail(new ToolOperationFailed({ cause }))),
    Effect.uninterruptible,
  );
}

function sentDelivery(delivery: QueuedMessageReceipt["deliveries"][number], steer: AgentMessageSteer): SentDelivery {
  return tr<SentDelivery>("sentDelivery", { delivery, steer });
}
