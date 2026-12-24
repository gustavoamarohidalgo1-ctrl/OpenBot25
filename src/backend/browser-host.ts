import type {
  AgentScriptTab,
  AppliedProxy,
  BrowserAction,
  BrowserAgentChat,
  BrowserConsoleMessageDetails,
  BrowserDownloadNote,
  BrowserHostEvents,
  BrowserMainPage,
  BrowserSiteVisit,
  BrowserTeachRecording,
  BrowserToolCallOf,
  BrowserToolHandlers,
  BrowserToolName,
  BrowserUserBrowsing,
  BrowserUserControlHolder,
  BrowserUserControlOwner,
  BrowserViewOptions,
  ClosedTabResult,
  PreparedBrowserSecret,
  SnapshotDeliver,
  SnapshotToolPayload,
  ToolTab,
} from "./browser-host-types";

export type { AgentScriptTab, BrowserAgentChat, BrowserMainPage, BrowserSiteVisit, PreparedBrowserSecret } from "./browser-host-types";

import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { isIP } from "node:net";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type {
  AgentBrowserProfile,
  BrowserBounds,
  BrowserControlState,
  BrowserDiagnosticEntry,
  BrowserElementNote,
  BrowserElementNotesChange,
  BrowserEnvironment,
  BrowserHttpSignInInput,
  BrowserImageMode,
  BrowserJsonValue,
  BrowserLocation,
  BrowserNavigationDirection,
  BrowserPermissionAnswer,
  BrowserPreview,
  BrowserProxyFailure,
  BrowserSiteMemory,
  BrowserSnapshot,
  BrowserTab,
  BrowserTarget,
  BrowserTeachStep,
  BrowserViewTarget,
  BrowserVisibilityInput,
} from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import type { BrowserSignInStorage } from "@openbot/contracts/team-protocol/browser-sign-in-storage-v1";
import type * as n0 from "@openbot/contracts/team-protocol/browser-sign-in-v1";
import * as n1 from "@openbot/contracts/team-protocol/browser-view-v1";
import { sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger, redactText, toLogValue } from "@openbot/logging";
import { Deferred, Effect, Exit, Fiber, Option, Result, Scope, Semaphore } from "effect";
import {
  type AuthenticationResponseDetails,
  type AuthInfo,
  app,
  BaseWindow,
  BrowserWindow,
  type BrowserWindowConstructorOptions,
  clipboard,
  type Event as ElectronEvent,
  screen as electronScreen,
  type Input,
  Menu,
  type NativeImage,
  nativeImage,
  type Rectangle,
  type Session,
  session,
  type WebContents,
  WebContentsView,
  type WebContentsWillFrameNavigateEventParams,
  webContents,
} from "electron";
import { writeJsonFileAtomically } from "./atomic-json-file";
import type { BrowserCardFillResult } from "./browser-card-fill";
import * as n2 from "./browser-cdp";
import { refuseCookieBanners, stopCookieBanners } from "./browser-consent";
import { BrowserControlSessions } from "./browser-control-sessions";
import { browserViewCursor } from "./browser-cursor";
import { BrowserDiagnostics } from "./browser-diagnostics";
import { type BrowserOperationError, browserCall, browserFailure, browserSync } from "./browser-effects";
import { BrowserElementNotePicker } from "./browser-element-notes";
import { operations as browserHostOps, hostPlan, hostValue } from "./browser-host-native";
import * as n3 from "./browser-host-tab";
import { BrowserHintRequests, sessionBrowserUserAgent } from "./browser-identity";
import * as n4 from "./browser-location";
import * as n5 from "./browser-navigation";
import { BrowserPageRequests } from "./browser-page-requests";
import * as n6 from "./browser-policy";
import * as n7 from "./browser-profiles/browser-proxy-relay";
import type { BrowserProxyConnection } from "./browser-profiles/browser-proxy-store";
import { BrowserRecorder, recordingFrameSize } from "./browser-recorder";
import type { BrowserRulesContract } from "./browser-rust-contract";
import * as n8 from "./browser-script";
import { headersKeepingSessionCookies, keptSessionCookieExpiration } from "./browser-session-cookies";
import * as n9 from "./browser-shortcuts";
import { type DeliveredSnapshotPayload, fullSnapshotPayload } from "./browser-snapshot-delivery";
import * as n10 from "./browser-snapshot-native";
import * as n11 from "./browser-state";
import * as n12 from "./browser-tab-operations";
import * as n13 from "./browser-tool-actions";
import { repairBrowserToolInput } from "./browser-tool-input";
import * as n14 from "./browser-tools";
import { pageHoldsUnsentText, watchUserEdits } from "./browser-unsent-text";
import { runCauseEffect } from "./effect-boundary";
import * as n15 from "./model-text-limit";
import { hasLoneSurrogate } from "./native-guards";
import type { NativeRecord } from "./native-protocol-types";
import { nativeDocument, requireNative } from "./native-request";
import { isWebProtocol, websiteMatchesOrigin } from "./password-vault";
import { allowPinchZoom, blockPinchZoom } from "./pinch-zoom";
import type { DynamicToolCallParams, DynamicToolResult } from "./protocol";
import { isRecord } from "./protocol";
import { bridgeValue } from "./rust-backend";
import { rustLogic } from "./rust-logic";
import { stepPlace, stepText } from "./user-browsing-log";
import type { VaultCardSecret } from "./vault-items";

const DOCUMENT_ENUMERATION_TIMEOUT_MS = 10_000;
const PREVIEW_STALE_AFTER_MS = 1_000;
const PAGE_CHANGE_INTERVAL_MS = 250;
const VIEW_FRAME_QUALITY = 85;
const VIEW_FRAME_MAX_WIDTH = 1_280;
const VIEW_FRAME_MAX_HEIGHT = 800;
const VIEW_FRAME_LIMIT = 2_048;
const VIEW_FRAME_MAX_PIXELS = 2_048 * 1_080;
const viewFrameBox = (asked: n1.BrowserViewViewport | undefined): { maxWidth: number; maxHeight: number } =>
  browserHostOps.viewFrameBoxNative({
      askedWidth: asked?.width ?? null,
      askedHeight: asked?.height ?? null,
      baseWidth: VIEW_FRAME_MAX_WIDTH,
      baseHeight: VIEW_FRAME_MAX_HEIGHT,
      limit: VIEW_FRAME_LIMIT,
      maxPixels: VIEW_FRAME_MAX_PIXELS,
    });
const TAB_SET_TOOLS: ReadonlySet<string> = new Set(["open", "list_tabs", "status"]);
const VIEW_CONTEXT_MENU_MS = 1_500;
const DIALOG_ACTION_WAIT_MS = 10_000;
const OPEN_REDIRECT_WAIT_MS = 5_000;
const AGENT_OPEN_LOAD_TIMEOUT_MS = 30_000;
const AGENT_OPEN_SETTLE_MS = 5_000;
const SIGN_IN_STORAGE_WRITE_TIMEOUT_MS = 5_000;
const SERVICE_WORKER_CLEAR_WAIT_MS = 10_000;
const OPEN_REDIRECT_READS = 2;
const TOOL_QUEUE_WAIT_MS = 120_000;
const CLOSE_QUEUE_WAIT_MS = 10_000;
const CLOSED_PAGE_DRAIN_MS = 2_000;
const MAX_ACTIVE_DOWNLOADS = 4;
const MAX_DOWNLOAD_BYTES = 2 * 1024 * 1024 * 1024;
const DOWNLOAD_STALL_MS = 5 * 60_000;
const MAX_DOWNLOAD_NOTES = 20;
const IDLE_TAB_SLEEP_MS = 15 * 60_000;
const LOW_MEMORY_TAB_SLEEP_MS = 5 * 60_000;
const IDLE_TAB_SWEEP_MS = 60_000;
const MAX_IDLE_AWAKE_TABS = 3;
const AWAKE_TAB_GRACE_MS = 2 * 60_000;
const IDLE_TAB_FREEZE_MS = 2 * 60_000;
const UNSENT_TEXT_CHECK_MS = 2_000;
const PAGE_CLOSED_TAB_LIMIT = 32;
function proxyErrorInText(text: string): BrowserProxyFailure | undefined {
  const native = browserHostOps.proxyErrorInTextNative(text);
  return native === "unreachable" || native === "signIn" ? native : undefined;
}
function certificateLoadFailure(failure: BrowserOperationError): BrowserOperationError {
  return browserHostOps.certificateLoadFailureNative(String(failure.cause))
    ? browserFailure(new Error(sourceText("error.backend.browserCertificateUntrusted")))
    : failure;
}
const PROXY_SIGN_IN_ANSWERS = 8;
const proxyRules = (proxy: Extract<BrowserProxyConnection, { kind: "address" }>): string =>
  browserHostOps.proxyRulesNative(proxy.scheme, proxy.host, String(proxy.port));
const logger = createOpenBotLogger("browser-host");
const BROWSER_WEB_PREFERENCES = {
  sandbox: true,
  contextIsolation: true,
  nodeIntegration: false,
  nodeIntegrationInSubFrames: false,
  nodeIntegrationInWorker: false,
  webviewTag: false,
  webSecurity: true,
  allowRunningInsecureContent: false,
  backgroundThrottling: false,
  focusOnNavigation: false,
};
const USES_BACKGROUND_WINDOW =
  process.platform === "darwin" || process.platform === "win32" || process.platform === "linux";
const SHOWS_VIEWS_IN_BACKGROUND = process.platform === "linux";
const PAGE_ALERT_ACCEPTED = "The page showed an alert. OpenBot pressed OK so the app stays usable. Alert text: ";
function createBackgroundWindow(): BaseWindow {
  const window = new BaseWindow({
    show: false,
    ...(process.platform === "win32" ? { type: "toolbar" } : {}),
    frame: false,
    transparent: true,
    hasShadow: false,
    focusable: false,
    skipTaskbar: true,
    hiddenInMissionControl: true,
    resizable: false,
    movable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
  });
  window.setIgnoreMouseEvents(true);
  window.setOpacity(0);
  if (process.platform === "darwin") window.excludedFromShownWindowsMenu = true;
  return window;
}
const MIN_HIDDEN_VIEWPORT = { width: 800, height: 600 };
const CHROME_TOOLBAR_HEIGHT = 85;
const browserWebPreferences = (preload: string | undefined) =>
  preload === undefined
    ? BROWSER_WEB_PREFERENCES
    : { ...BROWSER_WEB_PREFERENCES, preload, nodeIntegrationInSubFrames: true };
const runBrowserTool = <Name extends BrowserToolName>(
  handlers: BrowserToolHandlers,
  tool: Name,
  call: BrowserToolCallOf<Name>,
  params: DynamicToolCallParams,
  hooks: n13.BrowserDynamicToolHooks,
): Effect.Effect<DynamicToolResult, BrowserOperationError> => handlers[tool](call, params, hooks);
function frameOrigins(contents: WebContents): string[] {
  if (contents.isDestroyed() || contents.mainFrame.isDestroyed()) return [];
  return contents.mainFrame.framesInSubtree.flatMap((frame) => (frame.isDestroyed() ? [] : [frame.origin]));
}
function markScriptedOrigin(tab: n3.BrowserHostTab, origin: string): void {
  const origins = tab.scriptedOrigins ?? new Set<string>();
  origins.add(origin);
  tab.scriptedOrigins = origins;
}
function markWorkerExposedOrigin(tab: n3.BrowserHostTab, origin: string): void {
  const origins = tab.workerExposedOrigins ?? new Set<string>();
  origins.add(origin);
  tab.workerExposedOrigins = origins;
}
const urlOrigin = (value: string): string | null => (URL.canParse(value) ? new URL(value).origin : null);
function urlCarriesSecret(url: string, secret: string): boolean {
  let decodedUrl: string | null = null;
  try {
    decodedUrl = decodeURIComponent(url.replaceAll("+", " "));
  } catch {}
  let paramValues: string[] | null = null;
  try {
    paramValues = [...new URL(url).searchParams.values()];
  } catch {}
  return hostValue("boolean", "urlCarriesSecret", { url, secret, decodedUrl, paramValues });
}
function urlValueIs(url: string, secret: string): boolean {
  const canParse = URL.canParse(url);
  const values = canParse
    ? [
        ...new URL(url).searchParams.values(),
        ...new URLSearchParams(new URL(url).hash.slice(1)).values(),
        ...new URL(url).pathname.split("/").map(safeDecode),
      ]
    : [];
  return browserHostOps.urlValueIsNative({ canParse, secret, values });
}
const keptSecretIn = (tab: n3.BrowserHostTab, url: string): boolean =>
  tab.keptSecrets?.some((secret) => (secret.length >= 8 ? urlCarriesSecret(url, secret) : urlValueIs(url, secret))) ===
  true;
const rejectTakeoverTool = (): Effect.Effect<DynamicToolResult, BrowserOperationError> =>
  Effect.fail(browserFailure(new Error(hostText("takeoverUnhandled"))));

const sameUserControlHolder = (left: BrowserUserControlHolder, right: BrowserUserControlHolder): boolean =>
  browserHostOps.sameUserControlHolderNative({
      leftKind: left.kind,
      rightKind: right.kind,
      leftSessionId: left.kind === "member" ? left.sessionId : null,
      rightSessionId: right.kind === "member" ? right.sessionId : null,
      leftMemberId: left.kind === "member" ? left.memberId : null,
      rightMemberId: right.kind === "member" ? right.memberId : null,
    });
const drivenByAgent = (state: BrowserControlState, tab: n3.BrowserHostTab): boolean =>
  browserHostOps.drivenByAgentNative({
      tabId: tab.id,
      ownerThreadId: tab.ownerThreadId ?? null,
      sessions: state.sessions.map((session) => ({ tabId: session.tabId, threadId: session.threadId })),
    });
const rules = rustLogic<BrowserRulesContract>("browserRules");
const releaseBrowserHostState = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "browserHostState.drop", instance });
  } catch {
    return;
  }
});

type BrowserHostStatePayload = {
  instance?: number;
  proxyId?: string;
  failure?: BrowserProxyFailure | null;
  memberId?: string | null;
  path?: string;
  id?: number | null;
  maxNotes?: number;
  tab?: BrowserDownloadNote["tab"];
  tabId?: string;
  threadId?: string | null;
  text?: string;
  ids?: number[];
  requestId?: string;
  value?: BrowserLocation;
  key?: string;
  token?: number;
  previous?: BrowserLocation | null;
  holder?: BrowserUserControlHolder;
  owner?: BrowserUserControlOwner;
  ownerThreadId?: string | null;
  ownerAgentId?: string | null;
  sharedThreadIds?: string[];
  limit?: number;
};

function browserHostState(op: string, payload: BrowserHostStatePayload = {}) {
  const encoded = JSON.parse(JSON.stringify({ op: `browserHostState.${op}`, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return bridgeValue(encoded);
}

function browserHostLogic<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `browserHostLogic.${op}`, ...fields }))),
  );
}

const hostText = (k: string, fields: DynamicRecord = {}): string => browserHostLogic<string>("text", { k, ...fields });

function createBrowserHostState(owner: BrowserHost): number {
  const created = browserHostState("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseBrowserHostState.register(owner, created.instance);
  return created.instance;
}

type StoredDownloadNote = {
  id: number;
  tab: BrowserDownloadNote["tab"];
  text: string;
};

type StoredPageClosedTab = {
  ownerThreadId: string | null;
  ownerAgentId: string | null;
  sharedThreadIds: string[];
};

export class BrowserHost {
  static readonly CONTROL_IDLE_GRACE_MS = BrowserControlSessions.IDLE_GRACE_MS;
  readonly #bridge = createBrowserHostState(this);
  readonly #window: BrowserWindow;
  readonly #session: Session;
  readonly #tabSessions = new Map<string, Session>();
  readonly #browserProfile: (agentId: string) => AgentBrowserProfile;
  readonly #profileExists: (profileId: string) => boolean;
  readonly #agentChat: (threadId: string) => BrowserAgentChat | null;
  readonly #profileProxy: (profileId: string) => BrowserProxyConnection | null;
  readonly #onProxyStatusChanged: () => void;
  readonly #computerExit: (memberId: string) => n7.RelayExit;
  readonly #appliedProxies = new Map<string, AppliedProxy>();
  readonly #proxyLock = Semaphore.makeUnsafe(1);
  readonly #proxySignInRefused = new WeakSet<n3.BrowserHostTab>();
  readonly #quitShortcut: (input: Input) => boolean;
  readonly #siteMemories: (agentId: string, hostname: string) => BrowserSiteMemory[];
  readonly #userBrowsing: BrowserUserBrowsing | null;
  readonly #hideFromWindowSwitchers: (window: BaseWindow) => void;
  readonly #downloadsRoot: string;
  readonly #statePath: string;
  #stateWritePath: string;
  readonly #tabs = new Map<string, n3.BrowserHostTab>();
  readonly #closingTabDrains = new Map<string, Fiber.Fiber<void, BrowserOperationError>>();
  readonly #listeners = new Set<(...args: BrowserHostEvents["changed"]) => void>();
  readonly #documentListeners = new Set<(...args: BrowserHostEvents["documentChanged"]) => void>();
  readonly #siteVisitListeners = new Set<(...args: BrowserHostEvents["siteVisited"]) => void>();
  readonly #controls = new BrowserControlSessions();
  readonly #elementNotes = new BrowserElementNotePicker(() => this.#emitChanged());
  readonly #downloadStallMs: number;
  readonly #downloadStallTimers = new Set<NodeJS.Timeout>();
  readonly #recorder: BrowserRecorder;
  readonly #pageRequests = new BrowserPageRequests();
  readonly #locations = new n4.BrowserLocationRequests((tabId) => {
    const tab = this.#tabs.get(tabId);
    if (tab) tab.permissionRequest = this.#locations.request(tabId);
    this.#emitChanged();
  });
  #activeTabId: string | null = null;
  #visible = false;
  #bounds: BrowserBounds | null = null;
  #attachedView: WebContentsView | null = null;
  #pictureInPictureWindow: BrowserWindow | null = null;
  #pictureInPictureShortcuts = false;
  #pictureInPictureOverlayView: WebContentsView | null = null;
  #mainPageListener: ((page: BrowserMainPage | null) => void) | null = null;
  #target: BrowserViewTarget = "main";
  readonly #mountedViews = new Map<WebContentsView, BrowserWindow>();
  #backgroundWindow: BaseWindow | null = null;
  #mainViewsInBackground = false;
  #attachedViewShown = false;
  readonly #teachRecordings = new Map<string, BrowserTeachRecording>();
  readonly #userControlWaiters = new Map<string, Set<Deferred.Deferred<void>>>();
  readonly #cacheTaintedOrigins = new WeakMap<Session, Set<string>>();
  readonly #originPurges = new WeakMap<Session, Map<string, Promise<boolean>>>();
  #persistLock = Semaphore.makeUnsafe(1);
  readonly #scope = Scope.makeUnsafe();
  #destroying: Deferred.Deferred<void, BrowserOperationError> | null = null;
  readonly #memoryLow: () => boolean;
  readonly #memoryCritical: () => boolean;
  readonly #tabLimit: () => number;
  readonly #idleTabSweep: NodeJS.Timeout;
  #pageChangeTimer: NodeJS.Timeout | null = null;
  #pageChangePending = false;
  readonly #awakeTabGraceMs: number;
  readonly #idleTabFreezeMs: number;
  readonly #webPreferences: ReturnType<typeof browserWebPreferences>;
  constructor(
    window: BrowserWindow,
    downloadsRoot: string,
    statePath: string,
    options: {
      recordingDurationMs?: number;
      recordingMaxConcurrent?: number;
      recordingMaxAggregateBytes?: number;
      memoryLow?: () => boolean;
      memoryCritical?: () => boolean;
      tabLimit?: () => number;
      browserProfile?: (agentId: string) => AgentBrowserProfile;
      profileExists?: (profileId: string) => boolean;
      agentChat?: (threadId: string) => BrowserAgentChat | null;
      profileProxy?: (profileId: string) => BrowserProxyConnection | null;
      onProxyStatusChanged?: () => void;
      computerExit?: (memberId: string) => n7.RelayExit;
      quitShortcut?: (input: Input) => boolean;
      pagePreload?: string;
      tabSleep?: { sweepMs: number; awakeGraceMs: number; freezeMs?: number };
      siteMemories?: (agentId: string, hostname: string) => BrowserSiteMemory[];
      userBrowsing?: BrowserUserBrowsing;
      hideFromWindowSwitchers?: (window: BaseWindow) => void;
      downloadStallMs?: number;
    } = {},
  ) {
    this.#window = window;
    if (USES_BACKGROUND_WINDOW) {
      const syncBackgroundWindow = () => {
        if (this.#syncBackgroundWindow()) this.#syncAttachedView();
      };
      window.on("hide", syncBackgroundWindow);
      window.on("show", syncBackgroundWindow);
      window.on("minimize", syncBackgroundWindow);
      window.on("restore", syncBackgroundWindow);
      window.once("closed", () => this.#closeBackgroundWindow());
    }
    this.#memoryLow = options.memoryLow ?? (() => false);
    this.#memoryCritical = options.memoryCritical ?? (() => false);
    this.#tabLimit = options.tabLimit ?? (() => INPUT_LIMITS.browserTabs);
    this.#awakeTabGraceMs = options.tabSleep?.awakeGraceMs ?? AWAKE_TAB_GRACE_MS;
    this.#idleTabFreezeMs = options.tabSleep?.freezeMs ?? IDLE_TAB_FREEZE_MS;
    this.#browserProfile = options.browserProfile ?? (() => ({ kind: "shared" }));
    this.#profileExists = options.profileExists ?? (() => false);
    this.#agentChat = options.agentChat ?? (() => null);
    this.#profileProxy = options.profileProxy ?? (() => null);
    this.#onProxyStatusChanged = options.onProxyStatusChanged ?? (() => {});
    this.#computerExit = options.computerExit ?? (() => () => Promise.reject(new Error("No computer exit")));
    this.#quitShortcut = options.quitShortcut ?? (() => false);
    this.#siteMemories = options.siteMemories ?? (() => []);
    this.#userBrowsing = options.userBrowsing ?? null;
    this.#hideFromWindowSwitchers = options.hideFromWindowSwitchers ?? (() => {});
    this.#webPreferences = browserWebPreferences(options.pagePreload);
    this.#downloadsRoot = downloadsRoot;
    this.#downloadStallMs = options.downloadStallMs ?? DOWNLOAD_STALL_MS;
    this.#statePath = statePath;
    this.#stateWritePath = statePath;
    this.#session = session.fromPartition("persist:openbot-browser", { cache: true });
    this.#recorder = new BrowserRecorder(
      downloadsRoot,
      (tabId, recording) => {
        const tab = this.#tabs.get(tabId);
        if (!tab) return;
        tab.recording = recording;
        this.#emitChanged();
      },
      {
        ...(options.recordingDurationMs === undefined ? {} : { maxRecordingMs: options.recordingDurationMs }),
        ...(options.recordingMaxConcurrent === undefined
          ? {}
          : { maxConcurrentRecordings: options.recordingMaxConcurrent }),
        ...(options.recordingMaxAggregateBytes === undefined
          ? {}
          : { maxAggregateBytes: options.recordingMaxAggregateBytes }),
      },
    );
    app.userAgentFallback = sessionBrowserUserAgent(app.userAgentFallback);
    this.#configureSession(this.#session, true);
    this.#controls.onChanged((state) => this.#syncAgentPinchZoom(state));
    this.#idleTabSweep = setInterval(() => {
      void runCauseEffect(this.#sleepIdleTabs()).catch((error) =>
        logger.warn("Unable to sleep browser tabs", { error: toLogValue(error) }),
      );
    }, options.tabSleep?.sweepMs ?? IDLE_TAB_SWEEP_MS);
    this.#idleTabSweep.unref();
  }
  #bCall(op: string, payload: BrowserHostStatePayload = {}) {
    return browserHostState(op, { instance: this.#bridge, ...payload });
  }
  #takeoverHas(tabId: string): boolean {
    return this.#bCall("takeoverHas", { tabId }) === true;
  }
  #tabHeldOrTakeover(tabId: string): boolean {
    return this.#bCall("tabHeldOrTakeover", { tabId }) === true;
  }
  #userControlGet(tabId: string): BrowserUserControlHolder | undefined {
    const raw = this.#bCall("userControlGet", { tabId });
    return raw === null ? undefined : JSON.parse(JSON.stringify(raw));
  }
  #pageClosedGet(tabId: string) {
    const raw = this.#bCall("pageClosedGet", { tabId });
    if (raw === null) return undefined;
    const parsed: StoredPageClosedTab = JSON.parse(JSON.stringify(raw));
    return {
      ownerThreadId: parsed.ownerThreadId,
      ownerAgentId: parsed.ownerAgentId,
      sharedThreadIds: new Set(parsed.sharedThreadIds),
    };
  }
  #proxyFailureValue(proxyId: string): BrowserProxyFailure | null {
    const raw = this.#bCall("proxyFailureGet", { proxyId });
    return raw === "unreachable" || raw === "signIn" ? raw : null;
  }
  #sharedLocationGet(tabId: string): BrowserLocation | undefined {
    const raw = this.#bCall("sharedLocationGet", { tabId });
    return raw === null ? undefined : JSON.parse(JSON.stringify(raw));
  }
  #alwaysLocationGet(key: string): BrowserLocation | undefined {
    const raw = this.#bCall("alwaysLocationGet", { key });
    return raw === null ? undefined : JSON.parse(JSON.stringify(raw));
  }
  readonly restore = Effect.fn("BrowserHost.restore")(function* (
    this: BrowserHost,
    agents: readonly n11.BrowserTabOwner[] = [],
  ): Effect.fn.Return<void, BrowserOperationError> {
    const { state, writePath } = yield* n11.readBrowserState(this.#statePath);
    this.#stateWritePath = writePath;
    if (state.tabs.length === 0) return;
    const storedTabs = n10.snapshotReply<"snapshotReownedTabs", n11.StoredBrowserTab[]>(
      "snapshotReownedTabs",
      "reownStoredTabs",
      { items: state.tabs, agents },
    );
    const tabSessions = n10.snapshotReply("snapshotTabSessions", "tabSessions", { items: state.tabs });
    const tabs: n3.BrowserHostTab[] = [];
    for (const [index, stored] of storedTabs.entries()) {
      const tabSession = tabSessions[index] ?? undefined;
      if (tabSession?.kind === "profile" && !this.#profileExists(tabSession.profileId)) continue;
      if (Exit.isFailure(yield* Effect.exit(this.#applyProfileProxy(tabSession)))) {
        logger.warn(hostText("proxyRestoredWarn"));
        continue;
      }
      const tab = this.#createTab(
        stored.id,
        stored.url,
        stored.ownerThreadId,
        stored.ownerAgentId,
        stored.environment,
        undefined,
        undefined,
        tabSession,
      );
      if (stored.sharedThreadIds) tab.sharedThreadIds = new Set(stored.sharedThreadIds);
      this.#tabs.set(tab.id, tab);
      this.#bindTabEvents(tab);
      tabs.push(tab);
    }
    this.#activeTabId = this.#tabs.has(state.activeTabId ?? "") ? state.activeTabId : (tabs[0]?.id ?? null);
    this.#syncAttachedView();
    this.#emitChanged();
    for (const tab of tabs) tab.pendingRestore = () => loadSavedPage(tab);
    const activeTab = this.#activeTabId ? this.#tabs.get(this.#activeTabId) : undefined;
    if (activeTab && this.#visible) yield* this.#wake(activeTab);
  }).bind(this);
  readonly #wake = Effect.fn("BrowserHost.wake")(function* (this: BrowserHost, tab: n3.BrowserHostTab) {
    const pending = tab.pendingRestore;
    if (!pending) return;
    tab.pendingRestore = undefined;
    tab.sleeping = undefined;
    yield* Effect.forkIn(
      n12.enqueueTabOperation(tab, pending, true).pipe(
        Effect.ignore,
        Effect.provideService(n12.BrowserToolHold, () => false),
        Effect.provideService(n12.BrowserToolQueueWait, undefined),
      ),
      tab.scope,
      { startImmediately: true },
    );
  });
  #lifecycleSummary(tabs: n3.BrowserHostTab[]) {
    return tabs.map((tab) => ({
      p: Boolean(tab.pendingRestore),
      pop: tab.popup,
      thr: tab.ownerThreadId,
      sh: tab.sharedThreadIds ? [...tab.sharedThreadIds] : [],
      rest: this.#mayRest(tab),
      freeze: this.#mayFreeze(tab),
      shown: this.#viewShown(tab.view),
      active: this.#activeTabId === tab.id,
      busy: this.#tabBusy(tab),
      lu: tab.lastUsedAt,
      bt: tab.contents.getBackgroundThrottling(),
      cl: Boolean(tab.closing),
      x: tab.contents.isDestroyed(),
    }));
  }
  readonly #sleepIdleTabs = Effect.fn("BrowserHost.sleepIdleTabs")(function* (this: BrowserHost) {
    const now = Date.now();
    this.#throttleHiddenTabs(now);
    const tabs = [...this.#tabs.values()];
    const plan = hostPlan("tabLifecyclePlan", {
        mode: "sweep",
        now,
        idleMs: this.#memoryLow() ? LOW_MEMORY_TAB_SLEEP_MS : IDLE_TAB_SLEEP_MS,
        maxAwake: MAX_IDLE_AWAKE_TABS,
        graceMs: this.#awakeTabGraceMs,
        tabs: this.#lifecycleSummary(tabs),
      });
    for (const step of plan.steps) {
      const tab = tabs[step.index];
      if (!tab) continue;
      if (step.action === "touch") tab.lastUsedAt = now;
      else yield* this.#sleep(tab);
    }
  });
  readonly releaseIdleTabs = Effect.fn("BrowserHost.releaseIdleTabs")(function* (
    this: BrowserHost,
    runningThreadIds: ReadonlySet<string>,
  ) {
    const tabs = [...this.#tabs.values()];
    const plan = hostPlan("tabLifecyclePlan", {
        mode: "release",
        tabs: this.#lifecycleSummary(tabs),
        runningThreadIds: [...runningThreadIds],
      });
    for (const step of plan.steps) {
      const tab = tabs[step.index];
      if (tab)
        yield* this.#sleep(tab).pipe(
          Effect.tapError((error) =>
            Effect.sync(() => logger.warn(hostText("sleepTabWarn"), { error: toLogValue(error) })),
          ),
          Effect.ignore,
        );
    }
  }).bind(this);
  #throttleHiddenTabs(now: number): void {
    const tabs = [...this.#tabs.values()];
    const plan = hostPlan("tabLifecyclePlan", {
        mode: "throttle",
        now,
        freezeMs: this.#idleTabFreezeMs,
        tabs: this.#lifecycleSummary(tabs),
      });
    for (const step of plan.steps) {
      const tab = tabs[step.index];
      if (!tab) continue;
      if (step.throttle === true) {
        tab.contents.setBackgroundThrottling(true);
        this.#setIdleFocus(tab, false);
      }
      if (step.freeze === true) this.#freeze(tab);
    }
  }
  #freeze(tab: n3.BrowserHostTab): void {
    if (tab.closing) return;
    if (tab.engine.frozen) {
      this.#setFrozen(tab, true);
      return;
    }
    Effect.runFork(
      this.#checkUnsentText(tab).pipe(
        Effect.flatMap((answer) =>
          Effect.sync(() => {
            if (Option.isNone(answer) || this.#viewShown(tab.view) || this.#tabBusy(tab) || !this.#mayFreeze(tab))
              return;
            this.#setFrozen(tab, true);
          }),
        ),
        Effect.forkIn(tab.scope, { startImmediately: true }),
      ),
    );
  }
  readonly #checkUnsentText = Effect.fn("BrowserHost.checkUnsentText")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
  ) {
    const contents = tab.contents;
    const answer = yield* browserCall(() => pageHoldsUnsentText(contents)).pipe(
      Effect.timeoutOption(UNSENT_TEXT_CHECK_MS),
      Effect.catch(() => Effect.succeed(Option.some(false))),
    );
    if (Option.isSome(answer)) tab.unsentText = answer.value;
    return answer;
  });
  readonly #holdsUnsentText = Effect.fn("BrowserHost.holdsUnsentText")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
  ) {
    if (tab.engine.frozen) return tab.unsentText !== false;
    if (tab.engine.dialog) return tab.unsentText === true;
    return Option.getOrElse(yield* this.#checkUnsentText(tab), () => tab.unsentText === true);
  });
  #unthrottle(tab: n3.BrowserHostTab): void {
    if (tab.contents.isDestroyed()) return;
    this.#thaw(tab);
    if (!tab.contents.getBackgroundThrottling()) return;
    tab.contents.setBackgroundThrottling(false);
    this.#setIdleFocus(tab, true);
  }
  #mayFreeze(tab: n3.BrowserHostTab): boolean {
    return !tab.pendingRestore && !tab.engine.dialog && this.#mayRest(tab);
  }
  #thaw(tab: n3.BrowserHostTab): void {
    if (!tab.engine.frozen) return;
    this.#setFrozen(tab, false);
    if (!tab.view.getVisible()) return;
    tab.view.setVisible(false);
    tab.view.setVisible(true);
  }
  #setFrozen(tab: n3.BrowserHostTab, frozen: boolean): void {
    if (tab.closing) return;
    Effect.runFork(
      tab.engine.setFrozen(frozen).pipe(
        Effect.tapError((error) =>
          Effect.sync(() => logger.warn(hostText("lifecycleWarn"), { error: toLogValue(error) })),
        ),
        Effect.ignore,
        Effect.forkIn(tab.scope, { startImmediately: true }),
      ),
    );
  }
  #setIdleFocus(tab: n3.BrowserHostTab, enabled: boolean): void {
    if (tab.closing) return;
    Effect.runFork(
      tab.engine.setIdleFocus(enabled).pipe(Effect.ignore, Effect.forkIn(tab.scope, { startImmediately: true })),
    );
  }
  #mayRest(tab: n3.BrowserHostTab): boolean {
    return (
      (tab.ownerThreadId !== null || tab.ownerAgentId !== null) &&
      !tab.closing &&
      !tab.contents.isDestroyed() &&
      !tab.hasSharedBrowsingContext &&
      ![...this.#tabs.values()].some((child) => child.openerTabId === tab.id) &&
      !tab.engine.hasUploadDocuments()
    );
  }
  #tabWatched(tab: n3.BrowserHostTab): boolean {
    return (this.#activeTabId === tab.id && this.#viewShown(tab.view)) || tab.viewInvalidations.size > 0;
  }
  #pageWatched(): boolean {
    return [...this.#tabs.values()].some((tab) => this.#tabWatched(tab));
  }
  #tabBusy(tab: n3.BrowserHostTab): boolean {
    return (
      tab.pendingOperations > (tab.previewCapture ? 1 : 0) ||
      tab.opening === true ||
      tab.viewInvalidations.size > 0 ||
      tab.recording ||
      tab.secret !== undefined ||
      tab.secretDocument === true ||
      tab.filledCard === true ||
      tab.permissionRequest !== undefined ||
      this.#tabHeldOrTakeover(tab.id)
    );
  }
  readonly #sleep = Effect.fn("BrowserHost.sleep")(function* (this: BrowserHost, tab: n3.BrowserHostTab) {
    if (yield* this.#holdsUnsentText(tab)) return;
    const saved = savedPreview(tab);
    const capture = saved ? undefined : yield* this.#previewCapture(tab);
    const sleeping: NonNullable<n3.BrowserHostTab["sleeping"]> = { title: tab.contents.getTitle(), preview: null };
    let unloaded = false;
    tab.sleeping = sleeping;
    tab.pendingRestore = () => (unloaded ? loadSavedPage(tab) : Effect.void);
    yield* Effect.forkIn(
      n12
        .enqueueTabOperation(
          tab,
          () =>
            Effect.gen({ self: this }, function* () {
              sleeping.preview =
                saved ??
                (capture ? yield* Deferred.await(capture.frame).pipe(Effect.catch(() => Effect.succeed(null))) : null);
              if (tab.sleeping !== sleeping || tab.closing || tab.contents.isDestroyed()) return;
              if (yield* this.#holdsUnsentText(tab)) {
                tab.sleeping = undefined;
                tab.pendingRestore = undefined;
                this.#emitChanged();
                return;
              }
              unloaded = true;
              tab.idleUnloadNoted = new Set();
              yield* this.#closeRenderer(tab);
            }),
          true,
        )
        .pipe(Effect.ignore, Effect.provideService(n12.BrowserToolQueueWait, undefined)),
      tab.scope,
      { startImmediately: true },
    );
    this.#emitChanged();
  });
  readonly #closeRenderer = Effect.fn("BrowserHost.closeRenderer")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
  ) {
    const { view, contents, engine } = tab;
    engine.releaseDialogs();
    this.#forgetLocation(tab.id);
    yield* engine.destroy();
    yield* browserSync(() => {
      if (tab.closing || this.#destroying || this.#tabs.get(tab.id) !== tab) return;
      const next = this.#createView(undefined, this.#tabSession(tab));
      this.#mountView(next);
      next.setBounds(view.getBounds());
      tab.view = next;
      tab.contents = next.webContents;
      tab.engine = engine.forContents(next.webContents);
      this.#bindTabEvents(tab);
      this.#unmountView(view);
      if (!contents.isDestroyed()) contents.close();
      this.#releaseScriptedDocument(tab);
      this.#syncAttachedView();
    });
  });
  onChanged(listener: (...args: BrowserHostEvents["changed"]) => void): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }
  onControlChanged(listener: (...args: BrowserHostEvents["controlChanged"]) => void): () => void {
    return this.#controls.onChanged(listener);
  }
  onDocumentChanged(listener: (...args: BrowserHostEvents["documentChanged"]) => void): () => void {
    this.#documentListeners.add(listener);
    return () => this.#documentListeners.delete(listener);
  }
  onSiteVisited(listener: (...args: BrowserHostEvents["siteVisited"]) => void): () => void {
    this.#siteVisitListeners.add(listener);
    return () => this.#siteVisitListeners.delete(listener);
  }
  getControlState(): BrowserControlState {
    return this.#controls.state();
  }
  endControl(threadId: string, turnId: string): void {
    this.#controls.end(threadId, turnId);
    for (const tab of this.#tabs.values()) tab.engine.handOffDialogs(threadId, turnId);
  }
  clearControls(): void {
    this.#controls.clear();
    for (const tab of this.#tabs.values()) tab.engine.handOffDialogs();
  }
  isPrivate(tabId: string): boolean {
    return Boolean(this.#tabs.get(tabId)?.privateSession);
  }
  privateTab(tabId: string): string | null {
    const privateSession = this.#tabs.get(tabId)?.privateSession;
    if (!privateSession) return null;
    return (
      [...this.#tabs.values()].findLast((tab) => tab.privateSession === privateSession && !tab.closing)?.id ?? null
    );
  }
  listTabs(): BrowserTab[] {
    return [...this.#tabs.values()]
      .filter((tab) => !tab.closing && !tab.contents.isDestroyed())
      .map((tab) => {
        const publicTab = n3.toPublicTab(tab);
        return this.#heldByUser(tab.id) ? { ...publicTab, userControl: true as const } : publicTab;
      });
  }
  tabProcessIds(): number[] {
    return [...this.#tabs.values()]
      .filter((tab) => !tab.closing && !tab.contents.isDestroyed())
      .map((tab) => tab.contents.getOSProcessId())
      .filter((pid) => pid > 0);
  }
  get activeTabId(): string | null {
    return this.#activeTabId;
  }
  get visible(): boolean {
    return this.#visible;
  }
  getDisplayState(): { tabs: BrowserTab[]; activeTabId: string | null } {
    return { tabs: this.listTabs(), activeTabId: this.#activeTabId };
  }
  setPictureInPictureWindow(window: BrowserWindow | null, options: { shortcuts?: boolean } = {}): void {
    this.#pictureInPictureWindow = window;
    this.#pictureInPictureShortcuts = window !== null && options.shortcuts === true;
    if (!window && this.#target === "picture-in-picture") {
      this.#visible = false;
      this.#target = "main";
      if (this.#attachedView) this.#mountView(this.#attachedView, this.#window);
    }
    this.#syncAttachedView();
  }
  setMainPageListener(listener: ((page: BrowserMainPage | null) => void) | null): void {
    this.#mainPageListener = listener;
    this.#syncAttachedView();
  }
  forwardDockShortcut(input: Input): boolean {
    if (this.#window.isDestroyed()) return false;
    if (n9.isToggleDevToolsShortcut(input)) {
      this.#window.webContents.toggleDevTools();
      return true;
    }
    if (!n9.isGlobalSearchShortcut(input) && !n9.isBrowserViewShortcut(input, process.platform === "darwin"))
      return false;
    this.#forwardKeyToWindow(input);
    return true;
  }
  setPictureInPictureOverlayView(view: WebContentsView | null): void {
    const previous = this.#pictureInPictureOverlayView;
    const window = this.#pictureInPictureWindow;
    if (previous && window && !window.isDestroyed()) window.contentView.removeChildView(previous);
    this.#pictureInPictureOverlayView = view;
    if (view && window && !window.isDestroyed()) window.contentView.addChildView(view);
  }
  readonly open = Effect.fn("BrowserHost.open")(function* (
    this: BrowserHost,
    url: string,
    ownerThreadId: string | null = null,
    ownerAgentId: string | null = null,
    focus = false,
  ): Effect.fn.Return<BrowserTab, BrowserOperationError> {
    return yield* this.#open(url, ownerThreadId, ownerAgentId, focus, false, null, "person");
  }).bind(this);
  readonly openPrivate = Effect.fn("BrowserHost.openPrivate")(function* (
    this: BrowserHost,
    url: string,
  ): Effect.fn.Return<BrowserTab, BrowserOperationError> {
    const privateSession = session.fromPartition(`openbot-private-${randomUUID()}`, { cache: false });
    this.#configureSession(privateSession, false);
    return yield* this.#open(url, null, null, false, true, null, "person", privateSession);
  }).bind(this);
  readonly #open = Effect.fn("BrowserHost.openTab")(function* (
    this: BrowserHost,
    url: string,
    ownerThreadId: string | null,
    ownerAgentId: string | null,
    focus: boolean,
    closeOnFailure: boolean,
    firstLoadTimeoutMs: number | null,
    openedBy: "person" | "agent",
    privateSession?: Session,
    firstLoadEnd: n5.NavigationEnd = "load",
  ): Effect.fn.Return<BrowserTab, BrowserOperationError> {
    if (!this.#hasTabCapacity(ownerThreadId, ownerAgentId))
      return yield* browserFailure(new Error(sourceText("error.backend.browserTabLimit", { limit: this.#tabLimit() })));
    if (this.#memoryLow()) {
      if (this.#ownedTabs(ownerThreadId, ownerAgentId).some((tab) => !tab.pendingRestore))
        return yield* browserFailure(new Error(sourceText("error.backend.browserLowMemory")));
      if (this.#memoryCritical()) return yield* browserFailure(new Error(sourceText("error.backend.browserNoMemory")));
    }
    const normalizedUrl = yield* browserSync(() => n6.normalizeBrowserUrl(url));
    const previouslyFocused = focus ? null : this.#focusedContentsOutsideTabs();
    const tabSession = privateSession || !ownerAgentId ? undefined : yield* this.#agentTabSession(ownerAgentId);
    yield* this.#applyProfileProxy(tabSession);
    const tab = this.#createTab(
      randomUUID(),
      normalizedUrl,
      ownerThreadId,
      ownerAgentId,
      n11.defaultBrowserEnvironment(),
      undefined,
      privateSession,
      tabSession,
    );
    this.#tabs.set(tab.id, tab);
    this.#bindTabEvents(tab);
    if (openedBy === "person" || !this.#pageWatched()) this.#activeTabId = tab.id;
    tab.focusOnVisible = focus;
    tab.focusOnCommit = focus;
    this.#syncAttachedView();
    if (!focus) n3.restoreWebContentsFocus(previouslyFocused, tab.contents);
    this.#emitChanged();
    return yield* Effect.gen({ self: this }, function* () {
      yield* this.#persistState();
      const loadGeneration = tab.loadGeneration;
      yield* Effect.gen({ self: this }, function* () {
        tab.opening = true;
        yield* n5
          .navigateAndWait(
            tab.contents,
            () => tab.contents.loadURL(normalizedUrl, n6.browserLoadOptions()),
            firstLoadTimeoutMs,
            "keep",
            firstLoadEnd,
          )
          .pipe(
            Effect.catchIf(n5.isCommittedNavigationTimeout, () => Effect.void),
            Effect.ensuring(Effect.sync(() => (tab.opening = false))),
          );
        if (focus) {
          this.#focusTab(tab);
          setImmediate(() => this.#focusTab(tab));
        } else n3.restoreWebContentsFocus(previouslyFocused, tab.contents);
      }).pipe(
        Effect.catch((operationFailure) =>
          Effect.gen({ self: this }, function* () {
            const error = operationFailure.cause;
            if (this.#tabs.get(tab.id) === tab && tab.loadGeneration !== loadGeneration) return;
            if (this.#tabs.get(tab.id) === tab && (closeOnFailure || tab.contents.isDestroyed())) {
              this.#unmountView(tab.view);
              this.#tabs.delete(tab.id);
              this.#forgetLocation(tab.id);
              this.#bCall("userControlDelete", { tabId: tab.id });
              this.#teachRecordings.delete(tab.id);
              this.#completeUserControlWaiters(tab.id);
              yield* tab.engine.destroy();
              tab.contents.close();
              if (this.#activeTabId === tab.id) this.#activeTabId = this.#tabs.keys().next().value ?? null;
              this.#syncAttachedView();
            }
            this.#emitChanged();
            yield* this.#persistState();
            const proxyFailure = yield* this.#loadFailure(tab, operationFailure, normalizedUrl);
            if (proxyFailure !== operationFailure) return yield* proxyFailure;
            const certificateFailure = closeOnFailure ? operationFailure : certificateLoadFailure(operationFailure);
            if (certificateFailure !== operationFailure) return yield* certificateFailure;
            return yield* browserFailure(
              new Error(sourceText("error.backend.browserOpenFailed", { url: normalizedUrl, reason: String(error) })),
            );
          }),
        ),
      );
      return n3.toPublicTab(tab);
    }).pipe(Effect.onInterrupt(() => this.close(tab.id).pipe(Effect.ignore)));
  }).bind(this);
  #hasTabCapacity(ownerThreadId: string | null, ownerAgentId: string | null): boolean {
    return this.#ownedTabs(ownerThreadId, ownerAgentId).length < this.#tabLimit();
  }
  #ownedTabs(ownerThreadId: string | null, ownerAgentId: string | null): n3.BrowserHostTab[] {
    return [...this.#tabs.values()].filter(
      (tab) =>
        !tab.closing &&
        !tab.contents.isDestroyed() &&
        tab.ownerThreadId === ownerThreadId &&
        (tab.ownerAgentId === null || tab.ownerAgentId === ownerAgentId),
    );
  }
  readonly activate = Effect.fn("BrowserHost.activate")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* this.#requireTab(tabId);
    this.#activeTabId = tabId;
    this.#syncAttachedView();
    this.#emitChanged();
    yield* this.#persistState();
  }).bind(this);
  readonly navigate = Effect.fn("BrowserHost.navigate")(function* (
    this: BrowserHost,
    tabId: string,
    direction: BrowserNavigationDirection,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* this.#leaveSilentPage(tabId, direction);
    yield* this.#enqueue(tabId, (tab) =>
      Effect.gen({ self: this }, function* () {
        yield* untilStopped(
          tab,
          n5.navigateAndWait(tab.contents, () => navigateHistory(tab.contents, direction)),
        );
      }),
    );
  }).bind(this);
  readonly loadUrl = Effect.fn("BrowserHost.loadUrl")(function* (
    this: BrowserHost,
    tabId: string,
    url: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const normalizedUrl = yield* browserSync(() => n6.normalizeBrowserUrl(url));
    yield* this.#leaveSilentPage(tabId);
    yield* this.#enqueue(
      tabId,
      (tab) =>
        Effect.gen({ self: this }, function* () {
          tab.loadGeneration += 1;
          tab.focusOnCommit = true;
          yield* untilStopped(
            tab,
            n5.navigateAndWait(tab.contents, () => tab.contents.loadURL(normalizedUrl, n6.browserLoadOptions())),
          ).pipe(
            Effect.catch((failure) =>
              this.#loadFailure(tab, failure, normalizedUrl).pipe(
                Effect.flatMap((loadFailure) => Effect.fail(certificateLoadFailure(loadFailure))),
              ),
            ),
            Effect.ensuring(
              Effect.sync(() => {
                tab.focusOnCommit = false;
              }),
            ),
          );
          this.#focusTab(tab);
        }),
      true,
    );
  }).bind(this);
  readonly reload = Effect.fn("BrowserHost.reload")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    const protection = tab?.secret;
    if (tab && protection?.submitted) return yield* this.#reloadProtected(tab, protection);
    yield* this.#leaveSilentPage(tabId);
    yield* this.#reloadPage(tabId);
  }).bind(this);
  readonly #reloadPage = Effect.fn("BrowserHost.reloadPage")(function* (this: BrowserHost, tabId: string) {
    yield* this.#enqueue(
      tabId,
      (tab) =>
        Effect.gen({ self: this }, function* () {
          return yield* untilStopped(
            tab,
            n5.navigateAndWait(tab.contents, () => {
              tab.contents.reloadIgnoringCache();
              return true;
            }),
          );
        }),
      true,
    );
  });
  readonly importSignIn = Effect.fn("BrowserHost.importSignIn")(function* (
    this: BrowserHost,
    tabId: string,
    cookies: readonly n0.BrowserSignInCookie[],
    storage: BrowserSignInStorage | null = null,
  ): Effect.fn.Return<{ cookies: number; storage: number }, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    const page = URL.canParse(tab.contents.getURL()) ? new URL(tab.contents.getURL()) : null;
    if (!page || (page.protocol !== "https:" && page.protocol !== "http:")) return { cookies: 0, storage: 0 };
    const target = this.#tabSession(tab);
    const plan = hostPlan("signInImportPlan", {
        valid: true,
        protocol: page.protocol,
        hostname: page.hostname,
        origin: page.origin,
        cookies: [...cookies],
        storage: storage ?? null,
        expiration: tab.privateSession ? null : keptSessionCookieExpiration(Date.now()),
      });
    if (!plan.valid) return { cookies: 0, storage: 0 };
    const results = yield* Effect.forEach(plan.cookies, (cookie) =>
      browserCall(() => target.cookies.set(cookie)).pipe(Effect.match({ onSuccess: () => 1, onFailure: () => 0 })),
    );
    const count = results.reduce((total, set) => total + set, 0);
    if (count > 0) yield* browserCall(() => target.cookies.flushStore());
    const script = plan.storageScript;
    const stored =
      script !== null
        ? yield* browserCall(() => tab.contents.executeJavaScript(script, true)).pipe(
            Effect.timeoutOption(SIGN_IN_STORAGE_WRITE_TIMEOUT_MS),
            Effect.map((set) => (Option.isSome(set) && isNumber(set.value) ? set.value : 0)),
            Effect.catch(() => Effect.succeed(0)),
          )
        : 0;
    if (count === 0 && stored === 0) return { cookies: 0, storage: 0 };
    this.#bCall("takeoverSignInMark", { tabId });
    yield* this.reload(tabId).pipe(Effect.ignore);
    return { cookies: count, storage: stored };
  }).bind(this);
  readonly answerHttpSignIn = Effect.fn("BrowserHost.answerHttpSignIn")(function* (
    this: BrowserHost,
    input: BrowserHttpSignInInput,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(input.tabId);
    const prompt = tab.httpSignIn;
    if (!prompt) return yield* browserFailure(new Error(sourceText("error.backend.browserHttpSignInInactive")));
    delete tab.httpSignIn;
    this.#emitChanged();
    if ("cancel" in input) return;
    tab.httpSignInAnswer = {
      origin: prompt.origin,
      realm: prompt.realm,
      username: input.username,
      password: input.password,
    };
    this.#bCall("takeoverSignInMark", { tabId: input.tabId });
    yield* this.reload(input.tabId).pipe(Effect.ignore);
  }).bind(this);
  readonly changeElementNotes = Effect.fn("BrowserHost.changeElementNotes")(function* (
    this: BrowserHost,
    input: BrowserElementNotesChange,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(input.tabId);
    if (input.kind === "start") return yield* this.#elementNotes.start(tab, input.labels);
    if (input.kind === "stop") return yield* this.#elementNotes.stop(tab);
    if (input.kind === "remove") return yield* this.#elementNotes.remove(tab, input.noteId);
    return yield* this.#elementNotes.open(tab, input.noteId);
  }).bind(this);
  readonly takeElementNotes = Effect.fn("BrowserHost.takeElementNotes")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<BrowserElementNote[], BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    return yield* this.#elementNotes.take(tab);
  }).bind(this);
  readonly stop = Effect.fn("BrowserHost.stop")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    if (!tab.contents.isLoading()) return;
    tab.loadGeneration += 1;
    yield* browserSync(() => tab.contents.stop());
  }).bind(this);
  readonly answerPermission = Effect.fn("BrowserHost.answerPermission")(function* (
    this: BrowserHost,
    answer: BrowserPermissionAnswer,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(answer.tabId);
    const origin = this.#locations.pendingOrigin(tab.id, answer.requestId);
    if (origin === null || this.#bCall("answeringLocationBegin", { requestId: answer.requestId }) !== true) return;
    yield* this.#applyLocationAnswer(tab, origin, answer).pipe(
      Effect.ensuring(Effect.sync(() => this.#bCall("answeringLocationEnd", { requestId: answer.requestId }))),
    );
  }).bind(this);
  readonly #applyLocationAnswer = Effect.fn("BrowserHost.applyLocationAnswer")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
    origin: string,
    answer: BrowserPermissionAnswer,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const location = answer.allow ? answer.location : undefined;
    let sharedToken: number | null = null;
    if (location) {
      const applied = yield* tab.engine.setLocation(location).pipe(
        Effect.as(true),
        Effect.catch(() => Effect.succeed(false)),
      );
      if (!applied) {
        this.#locations.decide(tab.id, answer.requestId, false);
        return yield* browserFailure(new Error(sourceText("error.backend.browserLocationFailed")));
      }
      const saved = this.#bCall("sharedLocationSet", { tabId: tab.id, value: location });
      sharedToken = isDynamicRecord(saved) && typeof saved.token === "number" ? saved.token : null;
    } else if (this.#bCall("sharedLocationDelete", { tabId: tab.id }) === true) yield* tab.engine.setLocation(null);
    const owner = n4.locationOwner(tab);
    const alwaysOwner =
      answer.allow && answer.always === true && owner ? (location ? owner : n4.EVERY_LOCATION_OWNER) : null;
    const alwaysKey = alwaysOwner && location ? n4.alwaysLocationKey(alwaysOwner, origin) : null;
    let alwaysToken: number | null = null;
    let alwaysBefore: BrowserLocation | null = null;
    if (alwaysKey && location) {
      const swapped = this.#bCall("alwaysLocationSwap", { key: alwaysKey, value: location });
      if (isDynamicRecord(swapped) && typeof swapped.token === "number") {
        alwaysToken = swapped.token;
        alwaysBefore =
          swapped.previous === null || swapped.previous === undefined
            ? null
            : JSON.parse(JSON.stringify(swapped.previous));
      }
    }
    if (this.#locations.decide(tab.id, answer.requestId, answer.allow, alwaysOwner)) return;
    if (alwaysKey && alwaysToken !== null)
      this.#bCall("alwaysLocationRollback", { key: alwaysKey, token: alwaysToken, previous: alwaysBefore });
    if (
      sharedToken !== null &&
      this.#bCall("sharedLocationDeleteIfToken", { tabId: tab.id, token: sharedToken }) === true
    ) {
      yield* tab.engine.setLocation(null);
    }
  }).bind(this);
  #locationAsker(contents: WebContents | null): { tab: n3.BrowserHostTab; owner: string; origin: string } | null {
    const tab = contents ? [...this.#tabs.values()].find((candidate) => candidate.contents === contents) : undefined;
    const owner = tab ? n4.locationOwner(tab) : null;
    if (!tab || !owner || tab.secret || tab.privateSession || tab.closing) return null;
    const origin = n4.locationOrigin(tab.contents.getURL());
    return origin ? { tab, owner, origin } : null;
  }
  #askLocation(contents: WebContents, answer: (granted: boolean) => void): void {
    const asker = this.#locationAsker(contents);
    if (!asker) {
      answer(false);
      return;
    }
    const { tab, owner, origin } = asker;
    this.#locations.ask(tab.id, owner, origin, (granted) => {
      const shared = granted
        ? (this.#sharedLocationGet(tab.id) ?? this.#alwaysLocationGet(n4.alwaysLocationKey(owner, origin)))
        : undefined;
      if (!shared) {
        answer(granted);
        return;
      }
      const saved = this.#bCall("sharedLocationSet", { tabId: tab.id, value: shared });
      const token = isDynamicRecord(saved) && typeof saved.token === "number" ? saved.token : -1;
      void runCauseEffect(tab.engine.setLocation(shared)).then(
        () => answer(this.#bCall("sharedLocationMatchesToken", { tabId: tab.id, token }) === true),
        () => answer(false),
      );
    });
  }
  #locationAllowed(contents: WebContents | null): boolean {
    const asker = this.#locationAsker(contents);
    return asker !== null && this.#locations.allowed(asker.tab.id, asker.owner, asker.origin);
  }
  #forgetLocation(tabId: string): void {
    this.#locations.forget(tabId);
    this.#bCall("sharedLocationDelete", { tabId });
  }
  readonly close = Effect.fn("BrowserHost.close")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    if (!tab) return;
    const tabIds = [...this.#tabs.keys()];
    const browserHadFocus = tab.focusedAtPageClose === true || this.#tabHasFocus();
    this.#unmountView(tab.view);
    this.#releaseScriptedDocument(tab);
    this.#tabs.delete(tabId);
    this.#forgetLocation(tabId);
    const signInSession = tab.popup ? undefined : tab.privateSession;
    const childDrains = [...this.#tabs.values()]
      .filter((child) => child.openerTabId === tabId || (signInSession && child.privateSession === signInSession))
      .map((child) => this.close(child.id));
    this.#bCall("clearTabControls", { tabId });
    this.#teachRecordings.delete(tabId);
    this.#completeUserControlWaiters(tabId);
    if (this.#activeTabId === tabId) {
      this.#activeTabId = rules("nextActiveTab", {
        closedTabId: tabId,
        openerTabId: tab.openerTabId ?? null,
        tabIds,
        openTabIds: [...this.#tabs.keys()],
      });
      const active = this.#activeTabId ? this.#tabs.get(this.#activeTabId) : undefined;
      if (active) {
        active.focusOnVisible = browserHadFocus;
        yield* this.#wake(active);
      }
    }
    this.#syncAttachedView();
    this.#emitChanged();
    tab.closing = true;
    tab.engine.releaseDialogs();
    const destroy = yield* Effect.forkIn(
      Effect.gen({ self: this }, function* () {
        const queueDrains = (milliseconds: number) =>
          Deferred.await(tab.queue).pipe(Effect.timeoutOption(milliseconds), Effect.map(Option.isSome));
        let drained = yield* queueDrains(CLOSE_QUEUE_WAIT_MS);
        if (!drained) {
          logger.warn(hostText("tabCloseDrainWarn"), {
            tabId,
            host: n6.logUrlHost(tab.requestedUrl),
            pendingOperations: tab.pendingOperations,
          });
          yield* browserSync(() => {
            if (!tab.contents.isDestroyed()) tab.contents.close();
          });
          drained = yield* queueDrains(CLOSED_PAGE_DRAIN_MS);
        }
        yield* Effect.all(childDrains, { concurrency: "unbounded", discard: true });
        const discarded = yield* Effect.exit(this.#recorder.discard(tabId, "tab-closed"));
        yield* tab.engine.destroy();
        if (drained) yield* Scope.close(tab.scope, Exit.void);
        else yield* Effect.forkDetach(Scope.close(tab.scope, Exit.void), { startImmediately: true });
        yield* browserSync(() => {
          if (!tab.contents.isDestroyed()) tab.contents.close();
        });
        const privateSession = tab.privateSession;
        if (privateSession && ![...this.#tabs.values()].some((other) => other.privateSession === privateSession))
          yield* browserCall(() => privateSession.clearStorageData()).pipe(Effect.ignore);
        if (Exit.isFailure(discarded)) return yield* Effect.failCause(discarded.cause);
      }),
      this.#scope,
      { startImmediately: true, uninterruptible: true },
    );
    this.#closingTabDrains.set(tab.id, destroy);
    const results = yield* Effect.all([Fiber.join(destroy), this.#persistState()].map(Effect.exit), {
      concurrency: "unbounded",
    });
    if (this.#closingTabDrains.get(tab.id) === destroy) this.#closingTabDrains.delete(tab.id);
    const failure = results.find(Exit.isFailure);
    if (failure) return yield* Effect.failCause(failure.cause);
  }, Effect.uninterruptible).bind(this);
  readonly beginTakeover = Effect.fn("BrowserHost.beginTakeover")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<boolean, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    if (!tab) return yield* browserFailure(new Error(sourceText("error.backend.browserTabNotFound")));
    const reloaded = yield* this.#leaveSilentPage(tabId);
    if (reloaded) yield* this.#reloadPage(tabId).pipe(Effect.timeoutOption(CRASH_RELOAD_TIMEOUT_MS), Effect.ignore);
    if (this.#tabs.get(tabId) !== tab || tab.closing)
      return yield* browserFailure(new Error(sourceText("error.backend.browserTabNotFound")));
    tab.engine.invalidateReferences();
    this.#bCall("takeoverBegin", { tabId });
    stopCookieBanners(tab.contents);
    this.#syncAttachedView();
    tab.diagnostics.clearDiagnostics();
    this.#emitChanged();
    yield* Effect.gen({ self: this }, function* () {
      yield* this.#enqueue(tabId, () => this.#recorder.discard(tabId, "tab-closed"), true);
    }).pipe(
      Effect.catch((operationFailure) =>
        Effect.gen({ self: this }, function* () {
          const error = operationFailure.cause;
          tab.diagnostics.clearDiagnostics();
          this.#bCall("takeoverDelete", { tabId });
          return yield* browserFailure(error);
        }),
      ),
    );
    return reloaded;
  }).bind(this);
  readonly takeUserControl = Effect.fn("BrowserHost.takeUserControl")(function* (
    this: BrowserHost,
    tabId: string,
    holder: BrowserUserControlHolder,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    if (!tab || tab.closing) return yield* browserFailure(new Error(sourceText("error.backend.browserTabNotFound")));
    if (tab.secret) return yield* browserFailure(new Error(sourceText("error.backend.browserUserControlBusy")));
    if (this.#heldByUser(tabId)) return;
    tab.engine.invalidateReferences();
    const savedHolder = this.#bCall("userControlSet", { tabId, holder });
    const token = isDynamicRecord(savedHolder) && typeof savedHolder.token === "number" ? savedHolder.token : -1;
    stopCookieBanners(tab.contents);
    tab.diagnostics.clearDiagnostics();
    this.#emitChanged();
    yield* this.#enqueue(tabId, () => this.#recorder.discard(tabId, "tab-closed"), true).pipe(
      Effect.catch((operationFailure) =>
        Effect.gen({ self: this }, function* () {
          if (this.#bCall("userControlMatchesToken", { tabId, token }) === true) this.#endUserControl(tabId);
          return yield* browserFailure(operationFailure.cause);
        }),
      ),
    );
  }).bind(this);
  releaseUserControl(tabId: string): void {
    if (!this.#heldByUser(tabId)) return;
    const tab = this.#tabs.get(tabId);
    if (tab) {
      tab.engine.invalidateReferences();
      tab.diagnostics.clearDiagnostics();
    }
    this.#endUserControl(tabId);
  }
  readonly startTeach = Effect.fn("BrowserHost.startTeach")(function* (
    this: BrowserHost,
    tabId: string,
    holder: BrowserUserControlHolder,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    if (!tab || tab.closing) return yield* browserFailure(new Error(sourceText("error.backend.browserTabNotFound")));
    if (tab.ownerAgentId === null || tab.privateSession)
      return yield* browserFailure(new Error(sourceText("error.backend.browserTeachUnavailable")));
    const held = this.#userControlGet(tabId);
    if (held && !sameUserControlHolder(held, holder))
      return yield* browserFailure(new Error(sourceText("error.backend.browserTeachBusy")));
    yield* this.takeUserControl(tabId, holder);
    const current = this.#userControlGet(tabId);
    if (this.#tabs.get(tabId) !== tab || !current || !sameUserControlHolder(current, holder))
      return yield* browserFailure(new Error(sourceText("error.backend.browserTabNotFound")));
    this.#teachRecordings.set(tabId, { holder: current, startedAt: Date.now(), steps: [] });
    const [cleanUrl, cleanTitle] = yield* tab.engine.scrubTextsAsync([tab.contents.getURL(), tab.contents.getTitle()]);
    const urlText = cleanUrl ?? tab.contents.getURL();
    const titleText = cleanTitle ?? tab.contents.getTitle();
    const { place, title } = n10.snapshotReply("snapshotStepPlace", "stepPlace", {
      url: urlText,
      title: titleText,
    });
    if (place) this.#recordTeachStep(tab, { kind: "page", ...place, ...(title ? { title } : {}) });
  }).bind(this);
  stopTeach(tabId: string, holder: BrowserUserControlHolder, save: boolean): BrowserTeachStep[] {
    const recording = this.#teachRecordings.get(tabId);
    if (!recording || !sameUserControlHolder(recording.holder, holder)) return [];
    this.#teachRecordings.delete(tabId);
    this.releaseUserControl(tabId);
    return save ? recording.steps : [];
  }
  #recordTeachStep(tab: n3.BrowserHostTab, step: BrowserTeachStep): boolean {
    const recording = this.#teachRecordings.get(tab.id);
    if (!recording) return false;
    const action = browserHostOps.teachStepUpdateNative({
        blocked: Boolean(tab.secret || tab.privateSession) || tab.contents.isDestroyed(),
        stepCount: recording.steps.length,
        elapsedMs: Date.now() - recording.startedAt,
        last: recording.steps.at(-1) ?? null,
        step,
      });
    if (action === "replace") recording.steps[recording.steps.length - 1] = step;
    else if (action === "push") recording.steps.push(step);
    return true;
  }
  releaseUserControlHeldBy(owner: BrowserUserControlOwner): void {
    const tabIds = this.#bCall("userControlTabsForOwner", { owner });
    if (!Array.isArray(tabIds)) return;
    for (const tabId of tabIds) if (isString(tabId)) this.releaseUserControl(tabId);
  }
  releaseUserControlRefused(refused: (tabId: string, holder: BrowserUserControlHolder) => boolean): void {
    const entries: Array<{ tabId: string; holder: BrowserUserControlHolder }> = JSON.parse(
      JSON.stringify(this.#bCall("userControlEntries")),
    );
    for (const { tabId, holder } of entries) if (refused(tabId, holder)) this.releaseUserControl(tabId);
  }
  userControlTabFor(params: DynamicToolCallParams): string | null {
    if (TAB_SET_TOOLS.has(params.tool))
      return this.listTabs().find((tab) => this.#heldByUser(tab.id) && this.#canUseToolTab(params, tab))?.id ?? null;
    const args = repairBrowserToolInput(params.tool, params.arguments).value;
    const tabId = isRecord(args) ? args.tabId : undefined;
    if (!isString(tabId) || !this.#heldByUser(tabId)) return null;
    const tab = this.listTabs().find((candidate) => candidate.id === tabId);
    return tab && this.#canUseToolTab(params, tab) ? tabId : null;
  }
  awaitUserControlRelease(tabId: string): Effect.Effect<void> {
    return Effect.suspend(() => {
      if (!this.#heldByUser(tabId)) return Effect.void;
      const released = Deferred.makeUnsafe<void>();
      const waiters = this.#userControlWaiters.get(tabId) ?? new Set<Deferred.Deferred<void>>();
      this.#userControlWaiters.set(tabId, waiters);
      waiters.add(released);
      return Deferred.await(released).pipe(
        Effect.ensuring(
          Effect.sync(() => {
            waiters.delete(released);
            if (waiters.size === 0 && this.#userControlWaiters.get(tabId) === waiters)
              this.#userControlWaiters.delete(tabId);
          }),
        ),
      );
    });
  }
  #heldByUser(tabId: string): boolean {
    return this.#bCall("userControlHas", { tabId }) === true;
  }
  #endUserControl(tabId: string): void {
    this.#bCall("userControlDelete", { tabId });
    this.#teachRecordings.delete(tabId);
    this.#completeUserControlWaiters(tabId);
    this.#emitChanged();
  }
  #completeUserControlWaiters(tabId: string): void {
    const waiters = this.#userControlWaiters.get(tabId);
    this.#userControlWaiters.delete(tabId);
    for (const released of waiters ?? []) Deferred.doneUnsafe(released, Exit.void);
  }
  readonly prepareSecret = Effect.fn("BrowserHost.prepareSecret")(function* (
    this: BrowserHost,
    params: DynamicToolCallParams,
  ): Effect.fn.Return<PreparedBrowserSecret, BrowserOperationError> {
    const call = yield* browserSync(() => n14.parseBrowserToolCall("submit_secret", params.arguments));
    if (call.tool !== "submit_secret") return yield* browserFailure(new Error(hostText("invalidSecretRequest")));
    const args = call.args;
    yield* browserSync(() => this.#requireToolTab(params, args.tabId));
    const tab = yield* this.#requireTab(args.tabId);
    if (tab.secret) return yield* browserFailure(new Error(sourceText("error.backend.authActive")));
    const url = yield* browserSync(() => new URL(n3.currentTabUrl(tab)));
    if (!isWebProtocol(url)) return yield* browserFailure(new Error(sourceText("error.backend.authWebPageRequired")));
    yield* browserSync(() => this.#requireIsolatedFromConnectedTabs(tab, url.origin));
    const secretPlan = hostPlan("secretRequestPlan", {
        method: args.method,
        digits: args.digits,
        targetCount: args.targets.length,
        loginIdPresent: Boolean(args.loginId),
        submissionClick: args.submission === "click",
        submitTargetPresent: Boolean(args.submitTarget),
      });
    if (secretPlan.code !== "ok")
      return yield* browserFailure(
        new Error(secretPlan.code === "digitsRange" ? sourceText("error.backend.authDigitsRange") : secretPlan.message),
      );
    const protection = { origin: url.origin, submitted: false, replaced: false, running: false };
    tab.secret = protection;
    stopCookieBanners(tab.contents);
    this.#syncAttachedView();
    return yield* Effect.gen({ self: this }, function* () {
      const entry = yield* this.#enqueue(
        args.tabId,
        (_tab, keepQueueBlocked) =>
          Effect.gen({ self: this }, function* () {
            yield* this.#recorder.discard(args.tabId, "requested");
            tab.diagnostics.clearDiagnostics();
            return yield* n12.boundEngineOperation(
              tab,
              tab.engine.prepareSecret(
                args.targets,
                args.submission,
                args.submitTarget,
                secretPlan.passwordSingleField,
              ),
              10_000,
              hostText("secretTargetTimeout"),
              keepQueueBlocked,
            );
          }),
        true,
      );
      const fieldOrigin = entry.origin;
      if (
        fieldOrigin !== url.origin &&
        (url.protocol === "http:" || !websiteMatchesOrigin({ url: url.origin, autofill: "anywhere" }, fieldOrigin))
      )
        return yield* browserFailure(new Error(hostText("secretFrameOtherSite")));
      const requireIsolated = () => {
        this.#requireIsolatedFromConnectedTabs(tab, url.origin);
        if (fieldOrigin !== url.origin) this.#requireIsolatedFromConnectedTabs(tab, fieldOrigin);
      };
      yield* browserSync(requireIsolated);
      const formPlan = hostPlan("secretFormPlan", {
          method: args.method,
          targetCount: args.targets.length,
          loginIdPresent: Boolean(args.loginId),
          hiddenPasswordFill: Boolean(entry.hiddenPasswordFill),
          kinds: entry.kinds.map((kind) => ({
            password: kind.password === true,
            oneTimeCode: kind.oneTimeCode === true,
          })),
        });
      if (formPlan.code !== "ok") return yield* browserFailure(new Error(formPlan.message));
      const { confirmation, withCode, codeFields, vaultFillable } = formPlan;
      const agentScriptedOrigin =
        this.#agentCodeReaches(tab, [url.origin]) ||
        (yield* this.#agentCodeCanRead(tab, [fieldOrigin], entry.servedByWorker));
      return {
        request: { method: args.method, origin: fieldOrigin, digits: secretPlan.requestDigits },
        agentScriptedOrigin,
        agentScriptTabs: agentScriptedOrigin ? this.#agentScriptTabs(params, tab, [url.origin, fieldOrigin]) : [],
        vaultFillable,
        withCode,
        cancel: () => {
          if (tab.secret === protection && !protection.submitted) {
            tab.secret = undefined;
            this.#syncAttachedView();
            this.#emitChanged();
          }
        },
        submit: (secret: string, vault: boolean, code?: string) =>
          Effect.gen({ self: this }, function* (): Effect.fn.Return<"submitted" | "takeover", BrowserOperationError> {
            if (tab.secret !== protection || protection.submitted)
              return yield* browserFailure(new Error(sourceText("error.backend.authExpired")));
            yield* browserSync(requireIsolated);
            const submitPlan = hostPlan("secretSubmitPlan", {
                method: args.method,
                digits: args.digits,
                vault,
                codePresent: code !== undefined,
                withCode,
                confirmation,
                codeFields,
                secret,
                code: code ?? null,
              });
            if (submitPlan.invalid)
              return yield* browserFailure(new Error(sourceText("error.backend.authDigitsRequired")));
            const values = submitPlan.values;
            const secrets = submitPlan.secrets;
            const keepPassword = args.method === "password" && entry.keepsPassword;
            protection.submitted = true;
            this.#invalidateViews(tab);
            protection.running = true;
            this.#syncAttachedView();
            let kept = false;
            let shown = false;
            let leaked = false;
            let stopWaiting = () => {};
            let submitSent = false;
            const contents = tab.contents;
            const blockLeak = (event: ElectronEvent<WebContentsWillFrameNavigateEventParams>) => {
              if (!secrets.some((value) => urlCarriesSecret(event.url, value))) return;
              leaked = true;
              event.preventDefault();
              stopWaiting();
            };
            if (vault) contents.on("will-frame-navigate", blockLeak);
            yield* Effect.gen({ self: this }, function* () {
              yield* this.#enqueue(
                args.tabId,
                (_tab, keepQueueBlocked) =>
                  Effect.gen({ self: this }, function* () {
                    yield* n12
                      .boundEngineOperation(
                        tab,
                        entry.enter(values, vault, () => {
                          submitSent = true;
                        }),
                        10_000,
                        hostText("secretSubmitTimeout"),
                        keepQueueBlocked,
                      )
                      .pipe(
                        Effect.catch((error) =>
                          submitSent && protection.replaced && n12.isTimeoutError(error.cause)
                            ? Effect.void
                            : Effect.fail(error),
                        ),
                      );
                    if (!protection.replaced && !leaked)
                      yield* Effect.callback<void>((resume) => {
                        const contents = tab.contents;
                        const cleanup = () => {
                          clearTimeout(timer);
                          stopWaiting = () => {};
                          contents.off("did-navigate", finish);
                          contents.off("destroyed", finish);
                        };
                        const finish = () => {
                          cleanup();
                          resume(Effect.void);
                        };
                        const timer = setTimeout(finish, 5_000);
                        stopWaiting = finish;
                        contents.once("did-navigate", finish);
                        contents.once("destroyed", finish);
                        return Effect.sync(cleanup);
                      });
                    if (!protection.replaced) {
                      const cleared = yield* n12
                        .boundEngineOperation(
                          tab,
                          entry.clear(secrets, keepPassword),
                          10_000,
                          hostText("secretCleanupTimeout"),
                          keepQueueBlocked,
                        )
                        .pipe(Effect.catch(() => Effect.succeed(false)));
                      if (!protection.replaced && (cleared || !leaked)) {
                        for (const value of secrets) entry.hide(value, !cleared || (keepPassword && value === secret));
                        kept = true;
                        shown = !cleared;
                      }
                    }
                    if (!protection.replaced && !kept)
                      yield* n12.boundEngineOperation(
                        tab,
                        reloadWithGet(tab),
                        10_000,
                        hostText("secretReloadTimeout"),
                        keepQueueBlocked,
                      );
                  }),
                true,
              );
            }).pipe(
              Effect.ensuring(
                Effect.sync(() => {
                  contents.off("will-frame-navigate", blockLeak);
                  protection.running = false;
                  tab.diagnostics.clearDiagnostics();
                  if (protection.replaced) {
                    tab.contents.navigationHistory.clear();
                    tab.secret = undefined;
                    this.#syncAttachedView();
                  } else if (kept) {
                    tab.secretDocument = true;
                    if (shown) tab.secretShown = true;
                    if (keepPassword) tab.keptSecrets = [...(tab.keptSecrets ?? []), secret];
                    tab.secret = undefined;
                    this.#syncAttachedView();
                  }
                  this.#emitChanged();
                }),
              ),
            );
            return !leaked && (protection.replaced || kept) ? "submitted" : "takeover";
          }),
      };
    }).pipe(
      Effect.catch((error) =>
        Effect.gen({ self: this }, function* () {
          tab.secret = undefined;
          this.#syncAttachedView();
          const message = error.cause instanceof Error ? error.cause.message : null;
          return yield* browserFailure(
            new Error(
              hostValue("text", "secretFailureMessage", { hasMessage: message !== null, message: message ?? "" }),
            ),
          );
        }),
      ),
    );
  }).bind(this);
  #requireIsolatedFromConnectedTabs(tab: n3.BrowserHostTab, origin: string): void {
    if (!tab.hasSharedBrowsingContext) return;
    const site = approximateSite(origin);
    for (const connected of this.#connectedTabs(tab)) {
      if (connected === tab) continue;
      if (
        frameOrigins(connected.contents).some(
          (frameOrigin) => frameOrigin !== "null" && approximateSite(frameOrigin) === site,
        )
      )
        throw new Error(hostText("secretConnectedSite"));
    }
  }
  #requireNoSecretDocument(tab: n3.BrowserHostTab, action: string): void {
    if ([...this.#connectedTabs(tab)].some((connected) => connected.secretDocument || connected.filledCard))
      throw new Error(hostText("guardSecretDocument", { action }));
  }
  #requireNoKeptPassword(tab: n3.BrowserHostTab, action: string): void {
    if (tab.keptSecrets) throw new Error(hostText("guardKeptPassword", { action }));
  }
  #blockKeptSecretNavigation(tab: n3.BrowserHostTab, event: { url: string; preventDefault: () => void }): boolean {
    if (!keptSecretIn(tab, event.url)) return false;
    event.preventDefault();
    tab.diagnostics.add({
      kind: "load",
      level: "error",
      message: hostText("secretKeptNavigationStopped"),
    });
    this.#emitChanged();
    return true;
  }
  #requireNoFilledCard(tab: n3.BrowserHostTab, action: string): void {
    if (tab.filledCard) throw new Error(hostText("guardFilledCard", { action }));
    if (tab.secretShown) throw new Error(hostText("guardSecretShown", { action }));
  }
  #cacheTainted(target: Session): Set<string> {
    const origins = this.#cacheTaintedOrigins.get(target) ?? new Set<string>();
    this.#cacheTaintedOrigins.set(target, origins);
    return origins;
  }
  #releaseScriptedDocument(tab: n3.BrowserHostTab): void {
    const scripted = tab.scriptedOrigins;
    const exposed = tab.workerExposedOrigins;
    const target = this.#tabSession(tab);
    const connectedTabs = scripted ? this.#connectedTabs(tab) : new Set<n3.BrowserHostTab>();
    const nativeRelease = browserHostOps.scriptedReleaseNative({
        hasScripted: scripted !== undefined,
        hasExposed: exposed !== undefined,
        scriptedOrigins: scripted ? [...scripted] : [],
        exposedOrigins: exposed ? [...exposed] : [],
        taintedOrigins: [...(this.#cacheTaintedOrigins.get(target) ?? [])],
        otherTabs: this.#sessionTabs(target).map((other) => ({
          isSelf: other === tab,
          frameOrigins: [...frameOrigins(other.contents)],
          connected: connectedTabs.has(other),
        })),
      });
    if (nativeRelease.earlyReturn === true) return;
    delete tab.scriptedOrigins;
    delete tab.workerExposedOrigins;
    if (Array.isArray(nativeRelease.purgeOrigins))
      for (const origin of nativeRelease.purgeOrigins) {
        if (typeof origin !== "string") continue;
        void this.#purgeOrigin(target, origin, ["cachestorage"]);
        void this.#originStoppedLoading(target, origin).then(() =>
          target.clearStorageData({ origin, storages: ["serviceworkers"] }).catch((error: unknown) => {
            logger.warn(hostText("clearWorkersWarn"), { origin, error: toLogValue(error) });
          }),
        );
      }
    if (!scripted) return;
    if (Array.isArray(nativeRelease.remarks)) {
      const sessionTabs = this.#sessionTabs(target);
      for (const remark of nativeRelease.remarks) {
        if (!isDynamicRecord(remark) || typeof remark.origin !== "string" || typeof remark.tabIndex !== "number")
          continue;
        const other = sessionTabs[remark.tabIndex];
        if (!other) continue;
        if (remark.kind === "worker") markWorkerExposedOrigin(other, remark.origin);
        else markScriptedOrigin(other, remark.origin);
      }
    }
  }
  #sessionTabs(target: Session): n3.BrowserHostTab[] {
    return [...this.#tabs.values()].filter((other) => this.#tabSession(other) === target);
  }
  #agentCodeReaches(tab: n3.BrowserHostTab, origins: string[]): boolean {
    const others = this.#sessionTabs(this.#tabSession(tab));
    return origins.some(
      (origin) =>
        tab.workerExposedOrigins?.has(origin) || others.some((candidate) => candidate.scriptedOrigins?.has(origin)),
    );
  }
  #agentScriptTabs(params: DynamicToolCallParams, tab: n3.BrowserHostTab, origins: string[]): AgentScriptTab[] {
    return this.#sessionTabs(this.#tabSession(tab))
      .filter((other) => other !== tab && origins.some((origin) => other.scriptedOrigins?.has(origin)))
      .map((other) => ({
        tabId: this.#canUseToolTab(params, other) ? other.id : null,
        ownerAgentId: other.ownerAgentId,
      }));
  }
  readonly #agentCodeCanRead = Effect.fn("BrowserHost.agentCodeCanRead")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
    origins: string[],
    servedByWorker: boolean,
  ): Effect.fn.Return<boolean> {
    if (this.#agentCodeReaches(tab, origins)) return true;
    const target = this.#tabSession(tab);
    const tainted = this.#cacheTaintedOrigins.get(target);
    const dirty = origins.filter((origin) => tainted?.has(origin));
    if (!tainted || dirty.length === 0) return false;
    const clean = servedByWorker ? [] : dirty.filter((origin) => !this.#originOpenElsewhere(target, origin, tab));
    const purges = dirty.map((origin) =>
      servedByWorker || clean.includes(origin)
        ? this.#purgeOrigin(target, origin)
        : (this.#originPurges.get(target)?.get(origin) ?? Promise.resolve(true)),
    );
    if (!(yield* Effect.promise(() => Promise.all(purges))).every(Boolean)) return true;
    if (this.#agentCodeReaches(tab, origins)) return true;
    if (!servedByWorker) {
      for (const origin of clean) if (!this.#originOpenElsewhere(target, origin, tab)) tainted.delete(origin);
      return false;
    }
    for (const origin of dirty) markWorkerExposedOrigin(tab, origin);
    return true;
  });
  #purgeOrigin(
    target: Session,
    origin: string,
    storages: ("cachestorage" | "serviceworkers")[] = ["cachestorage", "serviceworkers"],
  ): Promise<boolean> {
    const purges = this.#originPurges.get(target) ?? new Map<string, Promise<boolean>>();
    this.#originPurges.set(target, purges);
    const purge = (purges.get(origin) ?? Promise.resolve(true)).then(() =>
      target.clearStorageData({ origin, storages }).then(
        () => true,
        (error: unknown) => {
          logger.warn("Unable to clear a site's caches", { origin, error: toLogValue(error) });
          return false;
        },
      ),
    );
    purges.set(origin, purge);
    return purge;
  }
  #originStoppedLoading(target: Session, origin: string): Promise<void> {
    return new Promise((resolve) => {
      const watched = new Set<WebContents>();
      let settled = false;
      let timer: NodeJS.Timeout | undefined;
      const finish = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        for (const contents of watched) {
          contents.off("did-stop-loading", check);
          contents.off("destroyed", check);
        }
        resolve();
      };
      const check = () => {
        if (settled) return;
        const loading = this.#sessionTabs(target)
          .map((tab) => tab.contents)
          .filter(
            (contents) => !contents.isDestroyed() && contents.isLoading() && frameOrigins(contents).includes(origin),
          );
        const nativeWatch = browserHostOps.originWatcherNative({
          loadingCount: loading.length,
          unwatchedCount: loading.filter((contents) => !watched.has(contents)).length,
        });
        if (nativeWatch.finish === true) {
          finish();
          return;
        }
        for (const contents of loading) {
          if (watched.has(contents)) continue;
          watched.add(contents);
          contents.on("did-stop-loading", check);
          contents.once("destroyed", check);
        }
      };
      timer = setTimeout(finish, SERVICE_WORKER_CLEAR_WAIT_MS);
      timer.unref();
      check();
    });
  }
  #originOpenElsewhere(target: Session, origin: string, tab: n3.BrowserHostTab): boolean {
    return [...this.#tabs.values()].some(
      (other) => other !== tab && this.#tabSession(other) === target && frameOrigins(other.contents).includes(origin),
    );
  }
  #connectedTabs(tab: n3.BrowserHostTab): Set<n3.BrowserHostTab> {
    const connected = new Set([tab]);
    for (const current of connected)
      for (const candidate of this.#tabs.values())
        if (candidate.openerTabId === current.id || candidate.id === current.openerTabId) connected.add(candidate);
    return connected;
  }
  takeoverSignInArrived(tabId: string): boolean {
    return this.#bCall("takeoverSignInHas", { tabId }) === true;
  }
  endTakeover(tabId: string, completed = false): void {
    const tab = this.#tabs.get(tabId);
    if (tab) {
      tab.engine.invalidateReferences();
      tab.diagnostics.clearDiagnostics();
      if (completed && tab.checkOrigin) tab.checkAfterTakeover = tab.checkOrigin;
    }
    this.#bCall("takeoverEnd", { tabId });
    this.#syncAttachedView();
    this.#emitChanged();
    const protection = tab?.secret;
    if (tab && protection?.submitted)
      Effect.runFork(
        this.#reloadProtected(tab, protection).pipe(
          Effect.tapError((error) =>
            Effect.sync(() => logger.warn(hostText("reloadProtectedWarn"), { error: toLogValue(error) })),
          ),
          Effect.ignore,
          Effect.andThen(
            this.#enqueue(
              tab.id,
              (current) =>
                current.secret === protection
                  ? n5.navigateAndWait(current.contents, () => current.contents.loadURL("about:blank"))
                  : Effect.void,
              true,
            ),
          ),
          Effect.ignore,
          Effect.forkIn(tab.scope, { startImmediately: true }),
        ),
      );
  }
  #reloadProtected(tab: n3.BrowserHostTab, protection: NonNullable<n3.BrowserHostTab["secret"]>) {
    return Effect.gen({ self: this }, function* () {
      yield* this.#leaveSilentPage(tab.id, undefined, true);
      yield* this.#enqueue(
        tab.id,
        (current) =>
          Effect.gen(function* () {
            if (current.contents.isLoadingMainFrame())
              yield* n5.waitForLoading(current.contents, 10_000).pipe(Effect.ignore);
            if (current.secret !== protection) return;
            yield* untilStopped(current, reloadWithGet(current));
          }),
        true,
      );
    });
  }
  #reloadShownSecret(tab: n3.BrowserHostTab) {
    return this.#enqueue(
      tab.id,
      (current) => (current.secretShown ? untilStopped(current, reloadWithGet(current)) : Effect.void),
      true,
    );
  }
  readonly setVisible = Effect.fn("BrowserHost.setVisible")(function* (
    this: BrowserHost,
    input: BrowserVisibilityInput,
  ) {
    const active = this.#activeTabId ? this.#tabs.get(this.#activeTabId) : undefined;
    if (active && input.visible) yield* this.#wake(active);
    yield* browserSync(() => {
      if (!input.visible && input.target !== undefined && input.target !== this.#target) return;
      const restoreRendererFocus = !input.visible && this.#attachedView?.webContents.isFocused();
      this.#visible = input.visible;
      if (input.bounds) this.#bounds = validateBounds(input.bounds);
      if (input.target) this.#target = input.target;
      this.#syncAttachedView();
      if (restoreRendererFocus) this.#window.webContents.focus();
    });
  }).bind(this);
  readonly snapshot = Effect.fn("BrowserHost.snapshot")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<BrowserSnapshot, BrowserOperationError> {
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      Effect.gen({ self: this }, function* () {
        const revision = tab.revision + 1;
        return (yield* n12.readTabSnapshot(tab, revision, keepQueueBlocked)).snapshot;
      }),
    );
  }).bind(this);
  readonly act = Effect.fn("BrowserHost.act")(function* (
    this: BrowserHost,
    tabId: string,
    revision: number,
    action: BrowserAction,
  ): Effect.fn.Return<BrowserSnapshot, BrowserOperationError> {
    yield* this.#stopElementPicking(tabId);
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      Effect.gen({ self: this }, function* () {
        if (revision !== tab.revision) return yield* browserFailure(new Error(hostText("staleReferences")));
        const target =
          action.type === "click" || action.type === "type"
            ? ({ kind: "ref", ref: action.ref, revision } as const)
            : undefined;
        const startedAt = Date.now();
        const deadline = startedAt + 10_000;
        yield* Effect.gen({ self: this }, function* () {
          const dispatch = () =>
            Effect.gen({ self: this }, function* () {
              switch (action.type) {
                case "click":
                  if (!target) return yield* browserFailure(new Error("Legacy click requires a target."));
                  yield* tab.engine.click(target, {}, deadline);
                  return;
                case "type":
                  if (!target) return yield* browserFailure(new Error("Legacy type requires a target."));
                  yield* tab.engine.type(
                    target,
                    action.text ?? "",
                    { mode: "replace", submit: action.submit === true },
                    deadline,
                  );
                  return;
                case "key":
                  yield* tab.engine.press(action.key, undefined, deadline);
                  return;
                case "scroll":
                  yield* tab.engine.scroll(undefined, 0, action.deltaY, deadline);
                  return;
                case "back":
                case "forward": {
                  const direction: BrowserNavigationDirection = action.type === "back" ? "back" : "forward";
                  yield* n5.navigateAndWait(tab.contents, () => navigateHistory(tab.contents, direction));
                  return;
                }
                case "reload":
                  yield* n5.navigateAndWait(tab.contents, () => {
                    tab.contents.reloadIgnoringCache();
                    return true;
                  });
              }
            });
          const dispatchTimeout = Math.max(1, deadline - Date.now());
          yield* n12.boundEngineOperation(
            tab,
            dispatch(),
            dispatchTimeout,
            "Browser action timed out.",
            keepQueueBlocked,
          );
          const settleTimeout = Math.max(1, deadline - Date.now());
          yield* n12.boundEngineOperation(
            tab,
            tab.engine.settle(settleTimeout, startedAt),
            settleTimeout,
            "Browser action timed out.",
            keepQueueBlocked,
          );
          tab.diagnostics.action({
            action: action.type,
            ...(target ? { target: n5.describeBrowserTarget(target) } : {}),
            outcome: "success",
          });
        }).pipe(
          Effect.catch((operationFailure) =>
            Effect.gen({ self: this }, function* () {
              const error = operationFailure.cause;
              tab.diagnostics.action({
                action: action.type,
                ...(target ? { target: n5.describeBrowserTarget(target) } : {}),
                outcome: "error",
                detail: String(error),
              });
              return yield* browserFailure(error);
            }),
          ),
        );
        const nextRevision = tab.revision + 1;
        return (yield* n12.readTabSnapshot(tab, nextRevision, keepQueueBlocked)).snapshot;
      }),
    );
  }).bind(this);
  readonly screenshot = Effect.fn("BrowserHost.screenshot")(function* (
    this: BrowserHost,
    tabId: string,
    target?: BrowserTarget,
  ): Effect.fn.Return<string, BrowserOperationError> {
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireNoFilledCard(tab, "Browser screenshot"));
        yield* browserSync(() => this.#requireNoKeptPassword(tab, "Browser screenshot"));
        const image = yield* n12.boundEngineOperation(
          tab,
          tab.engine.screenshot(target, Date.now() + 10_000, true),
          10_000,
          hostText("screenshotTimeout"),
          keepQueueBlocked,
        );
        const imageUrl = yield* browserSync(() => boundedCaptureDataUrl(image));
        if (!target) n12.markImageTaken(tab);
        return imageUrl;
      }),
    );
  }).bind(this);
  readonly capturePreview = Effect.fn("BrowserHost.capturePreview")(function* (
    this: BrowserHost,
    tabId: string,
  ): Effect.fn.Return<BrowserPreview, BrowserOperationError> {
    const tab = this.#tabs.get(tabId);
    if (!tab) return yield* browserFailure(new Error(hostText("unknownTab", { tabId })));
    if (tab.sleeping) {
      if (tab.sleeping.preview) return tab.sleeping.preview;
      return yield* browserFailure(new Error(hostText("previewSleepingUnavailable")));
    }
    yield* this.#wake(tab);
    if (tab.secret?.submitted) return yield* browserFailure(new Error(hostText("previewProtected")));
    yield* browserSync(() => this.#requireNoFilledCard(tab, "Browser preview"));
    const cached = savedPreview(tab);
    if (cached && tab.pendingOperations > 0) return cached;
    const started = yield* this.#previewCapture(tab);
    const capture = Effect.gen({ self: this }, function* () {
      const frame = yield* Deferred.await(started.frame);
      if (showsCurrentPage(tab, started)) return frame;
      const retry = yield* this.#previewCapture(tab);
      const retried = yield* Deferred.await(retry.frame);
      if (!showsCurrentPage(tab, retry))
        return yield* browserFailure(new Error(sourceText("error.backend.browserPreviewPageChanged")));
      return retried;
    });
    if (!cached) return yield* capture;
    const stale = Effect.sleep(PREVIEW_STALE_AFTER_MS).pipe(
      Effect.andThen(Effect.suspend(() => (savedPreview(tab) === cached ? Effect.succeed(cached) : Effect.never))),
    );
    return yield* Effect.raceFirst(capture, stale);
  }).bind(this);
  readonly #previewCapture = Effect.fn("BrowserHost.previewCapture")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
  ) {
    if (tab.previewCapture && showsCurrentPage(tab, tab.previewCapture)) return tab.previewCapture;
    this.#thaw(tab);
    const page = currentPreviewPage(tab);
    const frame = Deferred.makeUnsafe<BrowserPreview, BrowserOperationError>();
    const capture = { ...page, frame };
    tab.previewCapture = capture;
    yield* Effect.forkIn(
      Effect.gen({ self: this }, function* () {
        const result = yield* Effect.exit(
          n12
            .enqueueTabOperation(tab, (_tab, keepQueueBlocked) =>
              Effect.gen({ self: this }, function* () {
                yield* browserSync(() => this.#requireNoFilledCard(tab, "Browser preview"));
                const image = yield* n12.boundEngineOperation(
                  tab,
                  tab.engine.screenshot(),
                  10_000,
                  "Browser preview timed out.",
                  keepQueueBlocked,
                );
                const size = image.getSize();
                if (size.width <= 0 || size.height <= 0)
                  return yield* browserFailure(new Error(hostText("previewEmpty")));
                const crop = hostPlan("previewCropPlan", { width: size.width, height: size.height });
                const cropped = image.crop({ x: crop.x, y: 0, width: crop.width, height: crop.height });
                const preview = cropped.resize({ width: 960, height: 600, quality: "good" });
                const dataUrl = `data:image/jpeg;base64,${preview.toJPEG(72).toString("base64")}`;
                const frame = { dataUrl, width: 960, height: 600 };
                if (showsCurrentPage(tab, page)) tab.preview = { ...page, frame };
                return frame;
              }),
            )
            .pipe(Effect.provideService(n12.BrowserToolQueueWait, undefined)),
        );
        if (tab.previewCapture === capture) tab.previewCapture = undefined;
        yield* Deferred.done(frame, result);
      }),
      tab.scope,
      { startImmediately: true },
    );
    return capture;
  });
  #invalidateViews(tab: n3.BrowserHostTab): void {
    tab.captureGeneration += 1;
    for (const invalidate of [...tab.viewInvalidations]) invalidate();
  }
  readonly startView = Effect.fn("BrowserHost.startView")(function* (
    this: BrowserHost,
    tabId: string,
    onFrame: (frame: n2.BrowserScreencastFrame) => void,
    onEnded?: (reason: string) => void,
    options: BrowserViewOptions = {},
  ): Effect.fn.Return<() => Effect.Effect<void>, BrowserOperationError> {
    const { onCursor, viewport, frameSize, onPageCopy, onDialog } = options;
    const tab = yield* this.#requireTab(tabId);
    const protection = tab.secret;
    if (protection?.submitted && !protection.running && this.#takeoverHas(tabId))
      yield* this.#reloadProtected(tab, protection).pipe(Effect.ignore);
    else if (tab.secretShown && this.#tabHeldOrTakeover(tabId)) yield* this.#reloadShownSecret(tab).pipe(Effect.ignore);
    if (tab.secret?.submitted)
      return yield* browserFailure(new Error(sourceText("error.backend.browserViewProtected")));
    yield* browserSync(() => this.#requireNoFilledCard(tab, "Browser view"));
    let generation = tab.captureGeneration;
    let invalidated = false;
    let stopped = false;
    let stopStream: (() => Effect.Effect<void>) | undefined;
    let resume: Deferred.Deferred<void> | undefined;
    let paused: Fiber.Fiber<void> | undefined;
    let sequence = 0;
    let lastCursor: n1.BrowserViewCursor | null = null;
    const showsPage = (streamGeneration: number) =>
      streamGeneration === generation &&
      !tab.secret?.submitted &&
      !tab.filledCard &&
      !tab.secretShown &&
      tab.captureGeneration === streamGeneration;
    const cursorChanged = (_event: unknown, type: string) => {
      if (tab.secret?.submitted || tab.captureGeneration !== generation) return;
      const cursor = browserViewCursor(type);
      if (cursor === lastCursor) return;
      lastCursor = cursor;
      onCursor?.(cursor);
    };
    const dialogEngine = tab.engine;
    let shownDialogId: string | null | undefined;
    const reportDialog = () => {
      const open = dialogEngine.dialog;
      const dialog = open && !tab.secret?.submitted && !tab.filledCard && !tab.secretShown ? open : undefined;
      if ((dialog?.id ?? null) === shownDialogId) return;
      shownDialogId = dialog?.id ?? null;
      onDialog?.(dialog ? { id: dialog.id, type: dialog.type, message: dialog.message } : null);
    };
    const stopDialog = onDialog ? dialogEngine.onDialogChange(reportDialog) : () => undefined;
    const stopEvents = () => {
      stopDialog();
      if (onCursor && !tab.contents.isDestroyed()) tab.contents.off("cursor-changed", cursorChanged);
    };
    const end = (reason: string) => {
      invalidated = true;
      tab.viewInvalidations.delete(invalidate);
      stopEvents();
      onEnded?.(reason);
    };
    const endForAuthentication = () => end(hostText("viewAuthenticationChanged"));
    const tabGone = () => tab.closing || tab.contents.isDestroyed() || this.#tabs.get(tab.id) !== tab;
    const openStream = (streamGeneration: number) =>
      tab.engine.startScreencast(
        {
          quality: VIEW_FRAME_QUALITY,
          ...viewFrameBox(frameSize),
          ...(viewport ? { viewport } : {}),
          ...(onDialog ? { watchDialogs: true } : {}),
          ...(onPageCopy
            ? {
                onPageCopy: (text: string) => {
                  if (showsPage(streamGeneration)) onPageCopy(text);
                },
              }
            : {}),
        },
        (frame) => {
          if (!showsPage(streamGeneration)) return;
          sequence += 1;
          onFrame({ ...frame, sequence });
        },
        (error) => {
          if (streamGeneration !== generation) return;
          tab.viewInvalidations.delete(invalidate);
          stopEvents();
          logger.warn("The live browser view stopped.", { error: toLogValue(error) });
          onEnded?.(hostText("viewStopped"));
        },
      );
    const pauseUntilProtectionEnds = (previous: () => Effect.Effect<void>) => {
      const protectionEnded = Deferred.makeUnsafe<void>();
      const stopListening = this.onChanged(() => {
        if (tabGone() || !tab.secret?.running) Deferred.doneUnsafe(protectionEnded, Effect.void);
      });
      const release = () => {
        stopListening();
        if (resume !== protectionEnded) return;
        resume = undefined;
        paused = undefined;
      };
      resume = protectionEnded;
      paused = Effect.runFork(
        Effect.gen(function* () {
          yield* previous();
          yield* Deferred.await(protectionEnded);
          stopListening();
          if (stopped) return;
          if (tabGone() || tab.secret?.submitted || tab.filledCard || tab.secretShown) return endForAuthentication();
          const streamGeneration = tab.captureGeneration;
          generation = streamGeneration;
          stopStream = yield* openStream(streamGeneration);
          if (stopped) return;
          release();
          if (!showsPage(streamGeneration) || tabGone()) invalidate();
        }).pipe(
          Effect.catchCause(() => Effect.sync(endForAuthentication)),
          Effect.ensuring(Effect.sync(release)),
        ),
      );
    };
    const invalidate = () => {
      if (paused) return;
      if (!stopStream || stopped || !tab.secret?.submitted || tab.filledCard) return endForAuthentication();
      pauseUntilProtectionEnds(stopStream);
    };
    tab.viewInvalidations.add(invalidate);
    if (onCursor) tab.contents.on("cursor-changed", cursorChanged);
    reportDialog();
    return yield* Effect.gen({ self: this }, function* () {
      stopStream = yield* this.#startViewStream(tab, () => openStream(generation));
      const stopOnce = () =>
        Effect.gen({ self: this }, function* () {
          tab.viewInvalidations.delete(invalidate);
          stopEvents();
          if (stopped) return;
          stopped = true;
          if (resume) Deferred.doneUnsafe(resume, Effect.void);
          if (paused) yield* Fiber.await(paused);
          tab.engine.releaseViewButton();
          if (stopStream) yield* stopStream();
        });
      if (invalidated) yield* stopOnce();
      return stopOnce;
    }).pipe(
      Effect.catch((operationFailure) =>
        Effect.gen({ self: this }, function* () {
          const error = operationFailure.cause;
          tab.viewInvalidations.delete(invalidate);
          stopEvents();
          return yield* browserFailure(error);
        }),
      ),
    );
  }).bind(this);
  readonly answerViewDialog = Effect.fn("BrowserHost.answerViewDialog")(function* (
    this: BrowserHost,
    tabId: string,
    id: string,
    accept: boolean,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    yield* tab.engine.answerPersonDialog(id, accept);
  }).bind(this);
  readonly dispatchViewInput = Effect.fn("BrowserHost.dispatchViewInput")(function* (
    this: BrowserHost,
    tabId: string,
    input: n2.BrowserViewportInput,
    onContextMenu?: (menu: n1.BrowserViewContextMenu) => void,
    personSeesDialogs = false,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    if (tab.secret?.submitted)
      return yield* browserFailure(new Error(sourceText("error.backend.browserInputProtected")));
    if (input.type !== "pointer" || input.action !== "move") tab.engine.invalidateReferences();
    if (personSeesDialogs && (input.type === "pointer" || input.type === "key") && input.action === "down")
      tab.engine.notePersonViewInput();
    if (input.type === "pointer" && input.action === "down")
      tab.viewContextMenu =
        input.button === "right" && onContextMenu
          ? { deliver: onContextMenu, until: Date.now() + VIEW_CONTEXT_MENU_MS }
          : null;
    yield* tab.engine.dispatchViewportInput(input);
  }).bind(this);
  readonly copyViewSelection = Effect.fn("BrowserHost.copyViewSelection")(function* (
    this: BrowserHost,
    tabId: string,
    max: number,
  ): Effect.fn.Return<string | null, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    if (tab.secret?.submitted)
      return yield* browserFailure(new Error(sourceText("error.backend.browserInputProtected")));
    return yield* tab.engine.viewportSelectionText(max);
  }).bind(this);
  readonly #toolHandlers: BrowserToolHandlers = {
    open: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const startedAt = Date.now();
        const tab = yield* this.#open(
          args.url,
          params.threadId,
          params.ownerAgentId ?? null,
          false,
          true,
          AGENT_OPEN_LOAD_TIMEOUT_MS,
          "agent",
          undefined,
          "ready",
        );
        this.#controls.updateTab(params, tab.id);
        yield* this.#enqueue(tab.id, (current) =>
          current.engine.settle(AGENT_OPEN_SETTLE_MS, startedAt).pipe(Effect.ignore),
        ).pipe(Effect.ignore);
        let read = yield* Effect.result(this.#finalStepsSnapshot(params, tab.id));
        for (
          let again = 0;
          again < OPEN_REDIRECT_READS &&
          Result.isFailure(read) &&
          read.failure.cause instanceof Error &&
          read.failure.cause.message === n2.SNAPSHOT_NAVIGATED_MESSAGE;
          again += 1
        ) {
          const contents = this.#tabs.get(tab.id)?.contents;
          if (contents?.isLoadingMainFrame())
            yield* n5.waitForLoading(contents, OPEN_REDIRECT_WAIT_MS).pipe(Effect.ignore);
          read = yield* Effect.result(this.#finalStepsSnapshot(params, tab.id));
        }
        if (Result.isSuccess(read)) return yield* snapshotTextResult(this.#snapshotReader(params), read.success);
        const error = read.failure.cause;
        return textResult({ tab, snapshotError: redactText(error instanceof Error ? error.message : String(error)) });
      }),
    list_tabs: (_call, params) => browserSync(() => textResult(this.#toolTabs(params))),
    status: (_call, params) =>
      Effect.gen({ self: this }, function* () {
        const control = {
          sessions: this.getControlState().sessions.filter((session) => session.threadId === params.threadId),
        };
        return textResult({ ...this.#toolTabs(params), control });
      }),
    snapshot: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        const mode = args.image ?? "auto";
        const capture = yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
          Effect.gen({ self: this }, function* () {
            if (mode === "always") {
              yield* browserSync(() => this.#requireNoFilledCard(tab, "A snapshot image"));
              yield* browserSync(() => this.#requireNoKeptPassword(tab, "A snapshot image"));
            }
            let imageUrl: string | null = null;
            const result = yield* n12.readTabSnapshot(
              tab,
              tab.revision + 1,
              keepQueueBlocked,
              undefined,
              undefined,
              (read) =>
                Effect.gen(function* () {
                  const recommended =
                    mode === "auto" && read.recommendImage && !tab.filledCard && !tab.secretShown && !tab.keptSecrets;
                  const imageCurrent = n12.hasCurrentImage(tab);
                  if (mode !== "always" && (!recommended || imageCurrent)) {
                    if (imageCurrent) n12.passImageOn(tab);
                    if (recommended)
                      read.snapshot.image = {
                        included: false,
                        reason: hostText("snapshotLastImage"),
                        width: read.snapshot.viewport.width,
                        height: read.snapshot.viewport.height,
                      };
                    return;
                  }
                  const image = yield* n12.boundEngineOperation(
                    tab,
                    tab.engine.screenshot(undefined, undefined, true),
                    10_000,
                    hostText("screenshotTimeout"),
                    keepQueueBlocked,
                  );
                  imageUrl = yield* browserSync(() => boundedCaptureDataUrl(image));
                  n12.markImageTaken(tab);
                }),
            );
            return { result, imageUrl };
          }),
        );
        return yield* this.#snapshotResult(
          this.#snapshotReader(params, args.full === true),
          capture.result,
          mode,
          capture.imageUrl,
        );
      }),
    navigate: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        return yield* snapshotTextResult(
          this.#snapshotReader(params),
          yield* this.#navigate(tabId, args, n12.readActionSnapshot),
        );
      }),
    click: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    type: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    fill_fields: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId));
        const tab = yield* this.#requireTab(args.tabId);
        const result = yield* n12.runTabFillFields(tab, args.revision, args.fields, args.timeoutMs ?? 10_000, () =>
          this.#requireToolTab(params, args.tabId),
        );
        const snapshotResult = yield* snapshotTextResult(this.#snapshotReader(params), result);
        return { ...snapshotResult, success: result.status === "completed" };
      }),
    press: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    hover: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    scroll: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    select_option: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    set_checked: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    drag: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    upload_files: (call, params, hooks) => this.#runInputTool(call, params, hooks),
    fill_card: ({ args }, params, hooks) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId));
        const vault = hooks.cardVault;
        const card = vault?.secret(args.cardId) ?? null;
        if (!vault || !card) return yield* browserFailure(new Error(hostText("cardIdMissing")));
        const first = yield* this.#fillCard(args, card, vault, this.#snapshotReader(params));
        if (first.status === "filled") return first.result;
        if (!(yield* vault.approve(args.cardId, first.page, first.frames)))
          return yield* browserFailure(new Error(hostText("cardOwnerDidNotApprove")));
        const second = yield* this.#fillCard(args, card, vault, this.#snapshotReader(params));
        if (second.status === "filled") return second.result;
        return yield* browserFailure(new Error(hostText("cardPageChangedApproval")));
      }),
    wait_for: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        return yield* snapshotTextResult(
          this.#snapshotReader(params),
          yield* this.#waitFor(tabId, args, (tab, keepQueueBlocked, timeoutMs, timeoutMessage) =>
            n12
              .readTabSnapshot(tab, tab.revision + 1, keepQueueBlocked, timeoutMs, timeoutMessage)
              .pipe(Effect.map((read) => read.snapshot)),
          ),
        );
      }),
    evaluate: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId));
        return valueTextResult(
          yield* this.#runEvaluation(
            args.tabId,
            args.expression,
            args.awaitPromise ?? true,
            n13.browserToolTimeout(args.timeoutMs),
          ),
        );
      }),
    set_environment: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        return yield* snapshotTextResult(
          this.#snapshotReader(params),
          yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
            Effect.gen({ self: this }, function* () {
              const resolved = n10.snapshotReply<
                "snapshotEnvironment",
                { error: string } | { environment: BrowserEnvironment }
              >("snapshotEnvironment", "resolveEnvironment", {
                args,
                environment: tab.environment,
                bounds: tab.view.getBounds(),
                browserDimension: INPUT_LIMITS.browserDimension,
              });
              if ("error" in resolved) return yield* Effect.fail(browserFailure(new Error(resolved.error)));
              const { environment } = resolved;
              yield* n12.boundEngineOperation(
                tab,
                tab.engine.setEnvironment(environment),
                10_000,
                hostText("environmentTimeout"),
                keepQueueBlocked,
              );
              tab.environment = environment;
              yield* this.#persistState();
              this.#emitChanged();
              return (yield* n12.readTabSnapshot(tab, tab.revision + 1, keepQueueBlocked)).snapshot;
            }),
          ),
        );
      }),
    recording_start: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        yield* this.#enqueue(tabId, (tab, keepQueueBlocked) => {
          this.#requireNoSecretDocument(tab, "Recording");
          return Effect.gen({ self: this }, function* () {
            const frameSize = recordingFrameSize(tab.environment);
            yield* this.#recorder.start(tabId, tab.contents, frameSize);
            if (!frameSize) return;
            yield* n12
              .boundEngineOperation(
                tab,
                tab.engine.setEnvironment(tab.environment),
                10_000,
                hostText("environmentTimeout"),
                keepQueueBlocked,
              )
              .pipe(Effect.ignore);
          });
        });
        return textResult({ recording: true, tabId, limits: { durationMs: 300_000, bytes: 104_857_600 } });
      }),
    recording_stop: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        return textResult({ artifact: yield* this.#enqueue(tabId, () => this.#recorder.stop(tabId)) });
      }),
    act: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId));
        return yield* snapshotTextResult(
          this.#snapshotReader(params),
          yield* this.act(args.tabId, args.revision, args.action),
        );
      }),
    screenshot: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId));
        const target: BrowserTarget | undefined = args.ref
          ? { kind: "ref", ref: args.ref, revision: Number(args.ref.split(":", 1)[0]) }
          : undefined;
        const imageUrl = yield* this.screenshot(args.tabId, target);
        return { success: true, contentItems: [{ type: "inputImage", imageUrl }] };
      }),
    run_script: ({ args }, params, hooks) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        yield* browserSync(() => this.#requireToolTab(params, tabId));
        const crashesAtStart = this.#tabs.get(tabId)?.crashes ?? 0;
        const crashed = () => (this.#tabs.get(tabId)?.crashes ?? 0) !== crashesAtStart;
        const run: n8.BrowserScriptResult = yield* n8.runBrowserScript({
          script: args.script,
          timeoutMs: args.timeoutMs ?? n14.BROWSER_SCRIPT_DEFAULT_TIMEOUT_MS,
          maxSteps: n14.BROWSER_SCRIPT_MAX_STEPS,
          runStep: (step) =>
            crashed()
              ? Effect.succeed<n8.BrowserStepOutcome>({ status: "page_crashed" })
              : Effect.raceFirst(
                  this.#runStep(params, tabId, step, hooks).pipe(
                    Effect.map((outcome): n8.BrowserStepOutcome => (crashed() ? { status: "page_crashed" } : outcome)),
                  ),
                  this.#rendererGone(tabId),
                ),
          currentUrl: () => {
            const tab = this.#tabs.get(tabId);
            return tab ? tab.engine.scrubText(n3.currentTabUrl(tab)) : undefined;
          },
        });
        const end = rules("scriptEnd", {
          status: run.status,
          restorePending: this.#tabs.get(tabId)?.pendingRestore !== undefined,
          finalSnapshot: args.finalSnapshot !== false,
        });
        let result: n8.BrowserScriptResult = end.crashKept ? { ...run, error: n8.BROWSER_PAGE_CRASH_KEPT } : run;
        let snapshot: BrowserSnapshot | undefined;
        let snapshotError: string | undefined;
        if (end.takeSnapshot) {
          const read = yield* Effect.result(this.#finalStepsSnapshot(params, tabId));
          if (Result.isSuccess(read)) snapshot = read.success;
          else {
            const error = read.failure.cause;
            if (error instanceof n12.BrowserUserControlHeld)
              result = { ...run, status: "user_control", error: n8.BROWSER_SCRIPT_USER_CONTROL_ERROR };
            else snapshotError = redactText(error instanceof Error ? error.message : String(error));
          }
        }
        const tab = snapshot || (result.status === "completed" && !snapshotError) ? undefined : this.#tabs.get(tabId);
        const cleanedUrl = tab
          ? ((yield* tab.engine.scrubTextsAsync([n3.currentTabUrl(tab)]))[0] ?? n3.currentTabUrl(tab))
          : undefined;
        const scriptResult = yield* snapshotTextResult(this.#snapshotReader(params), {
          tabId,
          ...result,
          ...n15.boundedScriptValue(result.value),
          ...(result.error === undefined ? {} : { error: redactText(result.error) }),
          ...(snapshotError === undefined ? {} : { snapshotError }),
          ...(tab && cleanedUrl !== undefined ? { url: cleanedUrl } : {}),
          ...(snapshot ? { snapshot } : {}),
        });
        return { ...scriptResult, success: result.status === "completed" };
      }),
    handle_dialog: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        yield* browserSync(() => this.#requireToolTab(params, args.tabId, true));
        const tab = yield* this.#requireTab(args.tabId);
        yield* tab.engine.answerDialog(args.dialogId, args.accept, {
          threadId: params.threadId,
          turnId: params.turnId,
        });
        const answered = args.accept ? "accepted" : "dismissed";
        const next = Option.getOrUndefined(
          yield* tab.engine.nextDialog().pipe(Effect.timeoutOption(DIALOG_ACTION_WAIT_MS)),
        );
        if (next) return textResult({ answered, ...n12.dialogTabResult(args.tabId, next) });
        const status = yield* this.#runAction(
          args.tabId,
          "handle_dialog",
          undefined,
          () => Effect.void,
          n12.readActionStatus,
        );
        return textResult({ answered, ...status });
      }),
    close_tab: ({ args }, params) =>
      Effect.gen({ self: this }, function* () {
        const tabId = args.tabId;
        const tab = this.#tabs.get(tabId);
        if (tab) {
          yield* browserSync(() => this.#requireToolTab(params, tabId, true, true));
          logger.info("Agent closed a browser tab.", {
            tabId,
            host: n6.logUrlHost(tab.requestedUrl),
            agentId: params.ownerAgentId ?? null,
          });
        }
        yield* this.close(tabId);
        return textResult({ closed: true });
      }),
    submit_secret: rejectTakeoverTool,
    request_takeover: rejectTakeoverTool,
    list_logins: rejectTakeoverTool,
    list_vault_items: rejectTakeoverTool,
    save_vault_item: rejectTakeoverTool,
    request_vault_item: rejectTakeoverTool,
    delete_vault_item: rejectTakeoverTool,
    request_link_payment: rejectTakeoverTool,
    request_near_payment: rejectTakeoverTool,
  };
  #siteRecall(params: DynamicToolCallParams) {
    const agentId = params.ownerAgentId;
    if (!agentId) return undefined;
    return { turnId: params.turnId, recall: (hostname: string) => this.#siteMemories(agentId, hostname) };
  }
  readonly handleDynamicTool = Effect.fn("BrowserHost.handleDynamicTool")(function* (
    this: BrowserHost,
    params: DynamicToolCallParams,
    hooks: n13.BrowserDynamicToolHooks = {},
  ): Effect.fn.Return<DynamicToolResult, BrowserOperationError> {
    let calledTabId: string | undefined;
    const outcome = yield* Effect.gen({ self: this }, function* () {
      const call = yield* browserSync(() => n14.parseBrowserToolCall(params.tool, params.arguments));
      if ("tabId" in call.args && isString(call.args.tabId)) calledTabId = call.args.tabId;
      yield* browserSync(() => this.#controls.begin(params, call));
      const run = runBrowserTool(this.#toolHandlers, call.tool, call, params, hooks);
      if (calledTabId === undefined || call.tool === "run_script") return { result: yield* run };
      return { result: yield* Effect.raceFirst(run, this.#pageCrashFailure(calledTabId)) };
    })
      .pipe(
        Effect.provideService(n12.BrowserToolHold, (tabId: string) => this.#heldByUser(tabId)),
        Effect.provideService(n12.BrowserToolQueueWait, TOOL_QUEUE_WAIT_MS),
        Effect.provideService(n12.BrowserDialogTurn, { threadId: params.threadId, turnId: params.turnId }),
        Effect.provideService(n12.BrowserSiteMemories, this.#siteRecall(params)),
        Effect.catch((operationFailure) =>
          Effect.sync((): { result: DynamicToolResult } | { heldTabId: string } => {
            const error = operationFailure.cause;
            if (error instanceof n12.BrowserUserControlHeld) return { heldTabId: error.tabId };
            return {
              result: { success: false, contentItems: [{ type: "inputText", text: redactText(String(error)) }] },
            };
          }),
        ),
      )
      .pipe(
        Effect.ensuring(
          Effect.sync(() => {
            this.#controls.finish(params);
          }),
        ),
      );
    if ("result" in outcome)
      return this.#withDownloadNotes(params, this.#withIdleUnloadNote(params, calledTabId, outcome.result));
    if (hooks.onUserControl) return yield* hooks.onUserControl(outcome.heldTabId);
    return {
      success: false,
      contentItems: [{ type: "inputText", text: new n12.BrowserUserControlHeld(outcome.heldTabId).message }],
    };
  }).bind(this);
  #withIdleUnloadNote(
    params: DynamicToolCallParams,
    tabId: string | undefined,
    result: DynamicToolResult,
  ): DynamicToolResult {
    const tab = tabId === undefined ? undefined : this.#tabs.get(tabId);
    const noted = tab?.idleUnloadNoted;
    if (!tab || !noted || tab.pendingRestore || noted.has(params.threadId)) return result;
    const listed = this.listTabs().find((candidate) => candidate.id === tab.id);
    if (!listed || !this.#canUseToolTab(params, listed)) return result;
    noted.add(params.threadId);
    return { ...result, contentItems: [...result.contentItems, { type: "inputText", text: hostText("idleUnload") }] };
  }
  #withDownloadNotes(params: DynamicToolCallParams, result: DynamicToolResult): DynamicToolResult {
    const candidates: StoredDownloadNote[] = JSON.parse(
      JSON.stringify(this.#bCall("downloadNotesForThread", { threadId: params.threadId })),
    );
    const notes = candidates.filter((note) => this.#canUseToolTab(params, note.tab));
    if (notes.length === 0) return result;
    this.#bCall("downloadNotesRemove", { ids: notes.map((note) => note.id) });
    const text = notes.map((note) => note.text).join("\n");
    return { ...result, contentItems: [...result.contentItems, { type: "inputText", text }] };
  }
  #toolTabs(params: DynamicToolCallParams): NativeRecord<"BrowserHost", [ToolTab]> {
    const chatOf = this.#cachedAgentChat();
    const sessions = this.getControlState().sessions.map(({ threadId, tabId }) => ({ threadId, tabId }));
    const now = Date.now();
    const allTabs = this.listTabs();
    const comparedIds = allTabs.flatMap((tab) => [tab.ownerThreadId, tab.ownerAgentId]);
    if ([params.threadId, params.ownerAgentId, ...comparedIds].some((id) => hasLoneSurrogate(id ?? "")))
      throw new Error("Native operation is unavailable.");
    const requesterChat = allTabs.length > 0 ? chatOf(params.threadId) : null;
    const tabs = allTabs.map((tab) => {
      const hostTab = this.#tabs.get(tab.id);
      return {
        id: tab.id,
        threadId: tab.ownerThreadId,
        agentId: tab.ownerAgentId,
        shared: hostTab?.sharedThreadIds?.has(params.threadId) ?? false,
        ownerChat: tab.ownerThreadId === null ? null : chatOf(tab.ownerThreadId),
        lastChat: hostTab?.lastToolChat ?? null,
      };
    });
    const scrubbed = allTabs.map(({ elementNotes: _userNotes, ...tab }) => {
      const engine = this.#tabs.get(tab.id)?.engine;
      return engine ? { ...tab, title: engine.scrubText(tab.title), url: engine.scrubText(tab.url) } : tab;
    });
    const listed = rules("toolTabs", {
      threadId: params.threadId,
      agentId: params.ownerAgentId ?? null,
      chatAgentId: requesterChat?.agentId ?? null,
      activeTabId: this.#activeTabId,
      now,
      sessions,
      tabs,
    });
    return {
      ...listed,
      tabs: listed.tabs.flatMap(({ index, chat, otherChatWorking }) => {
        const tab = scrubbed[index];
        return tab ? [{ ...tab, chat, ...(otherChatWorking ? { otherChatWorking } : {}) }] : [];
      }),
    };
  }
  #cachedAgentChat(): (threadId: string) => BrowserAgentChat | null {
    const known = new Map<string, BrowserAgentChat | null>();
    return (threadId) => {
      const cached = known.get(threadId);
      if (cached !== undefined) return cached;
      const chat = this.#agentChat(threadId);
      known.set(threadId, chat);
      return chat;
    };
  }
  readonly #fillCard = Effect.fn("BrowserHost.fillCard")(function* (
    this: BrowserHost,
    args: n14.BrowserToolArguments<"fill_card">,
    card: VaultCardSecret,
    vault: n13.BrowserCardVault,
    deliver: SnapshotDeliver,
  ) {
    const tab = yield* this.#requireTab(args.tabId);
    if (tab.secret) return yield* browserFailure(new Error(sourceText("error.backend.authActive")));
    let result: BrowserCardFillResult = { filled: [], unconfirmed: [] };
    const outcome: { approval: { page: string; frames: string[] } | null } = { approval: null };
    yield* this.#stopElementPicking(args.tabId);
    const snapshot = yield* this.#runAction(
      args.tabId,
      "fill_card",
      args.targets.number,
      (current, deadline, markDispatched) =>
        Effect.gen({ self: this }, function* () {
          const topOrigin = urlOrigin(n3.currentTabUrl(current));
          if (!topOrigin?.startsWith("https://")) return yield* browserFailure(new Error(hostText("cardNeedsHttps")));
          const frames = new Set<string>();
          let servedByWorker = false;
          result = yield* current.engine.fillCard(
            args.targets,
            card,
            {
              checkOrigin: (origin, frameServedByWorker) => {
                if (this.#agentCodeReaches(current, [origin, topOrigin])) throw new Error(hostText("agentCardFill"));
                this.#requireIsolatedFromConnectedTabs(current, topOrigin);
                if (origin !== topOrigin) this.#requireIsolatedFromConnectedTabs(current, origin);
                frames.add(origin);
                servedByWorker ||= frameServedByWorker;
              },
              allowFill: () =>
                Effect.gen({ self: this }, function* () {
                  if (yield* this.#agentCodeCanRead(current, [...frames], servedByWorker))
                    return yield* browserFailure(new Error(hostText("agentCardFill")));
                  if (!vault.approved(args.cardId, topOrigin, [...frames])) {
                    outcome.approval = { page: topOrigin, frames: [...frames] };
                    return false;
                  }
                  yield* this.#recorder.discard(args.tabId, "requested");
                  return true;
                }),
              onFill: () => {
                markDispatched();
                current.filledCard = true;
                this.#invalidateViews(current);
              },
            },
            deadline,
          );
          if (outcome.approval) return yield* browserFailure(new Error(hostText("cardWaitsApproval")));
        }),
      n12.readActionSnapshot,
      n13.browserToolTimeout(args.timeoutMs),
    ).pipe(Effect.catch((error) => (outcome.approval ? Effect.succeed(null) : Effect.fail(error))));
    if (outcome.approval) return { status: "approval" as const, ...outcome.approval };
    const filledResult = yield* snapshotTextResult(deliver, {
      filled: result.filled,
      ...(result.unconfirmed.length > 0 ? { unconfirmed: result.unconfirmed } : {}),
      snapshot,
    });
    return { status: "filled" as const, result: filledResult };
  });
  readonly #runInputTool = Effect.fn("BrowserHost.runInputTool")(function* (
    this: BrowserHost,
    call: n13.BrowserInputCall,
    params: DynamicToolCallParams,
    hooks: n13.BrowserDynamicToolHooks,
  ): Effect.fn.Return<DynamicToolResult, BrowserOperationError> {
    yield* browserSync(() => this.#requireToolTab(params, call.args.tabId));
    yield* this.#stopElementPicking(call.args.tabId);
    const action = yield* browserSync(() => n13.browserInputAction(call, hooks));
    const run = <A>(readResult: n12.ActionResultReader<A>) =>
      this.#runAction(
        call.args.tabId,
        action.name,
        action.target,
        (tab, deadline, markDispatched) => action.run(tab.engine, deadline, markDispatched),
        readResult,
        n13.browserToolTimeout(call.args.timeoutMs),
        call.tool === "upload_files" ? hooks.onUploadOperationStarted : undefined,
      );
    if (call.args.snapshot)
      return yield* snapshotTextResult(this.#snapshotReader(params), yield* run(n12.readActionSnapshot));
    return textResult(yield* run(n12.readActionStatus));
  });
  readonly #navigate = Effect.fn("BrowserHost.navigate")(function* <A>(
    this: BrowserHost,
    tabId: string,
    args: Pick<n14.BrowserToolArguments<"navigate">, "url" | "direction" | "timeoutMs">,
    readResult: n12.ActionResultReader<A>,
  ) {
    const { url, direction } = args;
    if (!url && !direction) return yield* browserFailure(new Error(hostText("navigateNeedsTarget")));
    if (url) yield* browserSync(() => n6.normalizeBrowserUrl(url));
    if (!this.#tabHeldOrTakeover(tabId)) yield* this.#leaveSilentPage(tabId, url ? undefined : direction);
    return yield* this.#runAction(
      tabId,
      "navigate",
      undefined,
      (tab, deadline, _markDispatched, keepPageLoading) =>
        Effect.gen({ self: this }, function* () {
          const operationTimeout = yield* browserSync(() => n12.remainingTime(deadline, "Browser navigate timed out."));
          const loadKeepingCommittedPage = (initiate: () => boolean | Promise<unknown>) =>
            n5
              .navigateAndWait(tab.contents, initiate, operationTimeout, "keep", "ready")
              .pipe(Effect.catchIf(n5.isCommittedNavigationTimeout, () => Effect.sync(keepPageLoading)));
          if (url) {
            const normalizedUrl = yield* browserSync(() => n6.normalizeBrowserUrl(url));
            tab.requestedUrl = normalizedUrl;
            yield* loadKeepingCommittedPage(() => tab.contents.loadURL(normalizedUrl, n6.browserLoadOptions())).pipe(
              Effect.catch((failure) =>
                this.#loadFailure(tab, failure, normalizedUrl).pipe(Effect.flatMap(Effect.fail)),
              ),
            );
          } else if (direction === "reload")
            yield* loadKeepingCommittedPage(() => {
              tab.contents.reloadIgnoringCache();
              return true;
            });
          else if (direction) yield* loadKeepingCommittedPage(() => navigateHistory(tab.contents, direction));
        }),
      readResult,
      n13.browserToolTimeout(args.timeoutMs),
    ).pipe(Effect.catch((failure) => this.#leavePageAfterNavigationTimeout(tabId, failure)));
  });
  readonly #leavePageAfterNavigationTimeout = Effect.fn("BrowserHost.leavePageAfterNavigationTimeout")(function* (
    this: BrowserHost,
    tabId: string,
    failure: BrowserOperationError,
  ) {
    if (!n12.isTimeoutError(failure.cause) || this.#tabHeldOrTakeover(tabId) || !(yield* this.#leaveSilentPage(tabId)))
      return yield* failure;
    return yield* browserFailure(new Error(hostText("stoppedPage")));
  });
  readonly #waitFor = Effect.fn("BrowserHost.waitFor")(function* <A>(
    this: BrowserHost,
    tabId: string,
    args: Omit<n14.BrowserToolArguments<"wait_for">, "tabId">,
    readResult: (
      tab: n3.BrowserHostTab,
      keepQueueBlocked: n3.KeepQueueBlocked,
      timeoutMs: number,
      timeoutMessage: string,
    ) => Effect.Effect<A, BrowserOperationError>,
  ) {
    const condition = {
      ...(args.target === undefined ? {} : { target: args.target }),
      ...(args.text === undefined ? {} : { text: args.text }),
      ...(args.url === undefined ? {} : { url: args.url }),
      ...(args.state === undefined ? {} : { state: args.state }),
    };
    if (!condition.target && !condition.text && !condition.url && !condition.state)
      return yield* browserFailure(new Error("wait_for requires a condition."));
    const timeoutMs = n13.browserToolTimeout(args.timeoutMs);
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      Effect.gen(function* () {
        const timeoutMessage = hostText("waitConditionTimeout");
        const deadline = Date.now() + timeoutMs;
        const waitTimeout = yield* browserSync(() => n12.remainingTime(deadline, timeoutMessage));
        yield* n12.boundEngineOperation(
          tab,
          tab.engine.waitFor(condition, waitTimeout),
          waitTimeout,
          timeoutMessage,
          keepQueueBlocked,
        );
        const readTimeout = yield* browserSync(() => n12.remainingTime(deadline, timeoutMessage));
        return yield* readResult(tab, keepQueueBlocked, readTimeout, timeoutMessage);
      }),
    );
  });
  readonly #runStep = Effect.fn("BrowserHost.runStep")(function* (
    this: BrowserHost,
    params: DynamicToolCallParams,
    tabId: string,
    step: n14.BrowserStep,
    hooks: n13.BrowserDynamicToolHooks,
  ): Effect.fn.Return<n8.BrowserStepOutcome> {
    const run = Effect.gen({ self: this }, function* (): Effect.fn.Return<
      n8.BrowserStepOutcome,
      BrowserOperationError
    > {
      yield* browserSync(() => this.#requireToolTab(params, tabId));
      const actionResult = (result: ClosedTabResult | n12.DialogTabResult | null): n8.BrowserStepOutcome => {
        if (result === null) return { status: "ok" };
        return "closed" in result ? { status: "tab_closed" } : { status: "dialog", dialog: result };
      };
      switch (step.action) {
        case "navigate":
          return actionResult(yield* this.#navigate(tabId, step, n12.skipActionResult));
        case "wait_for": {
          const { action: _action, ...args } = step;
          yield* this.#waitFor(tabId, args, () => Effect.void);
          return { status: "ok" };
        }
        case "evaluate":
          return {
            status: "ok",
            value: yield* this.#runEvaluation(
              tabId,
              step.expression,
              step.awaitPromise ?? true,
              n13.browserToolTimeout(step.timeoutMs),
              true,
              n14.BROWSER_SCRIPT_EVALUATE_MAX_BYTES,
            ),
          };
        case "sleep":
          yield* Effect.sleep(step.ms);
          return { status: "ok" };
        case "snapshot":
          return {
            status: "ok",
            value: yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
              n12.readTabSnapshot(tab, tab.revision + 1, keepQueueBlocked).pipe(Effect.map((read) => read.snapshot)),
            ),
          };
        case "click": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "type": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "press": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "hover": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "scroll": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "select_option": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
        case "set_checked": {
          const { action, ...args } = step;
          return actionResult(yield* this.#runInputStep({ tool: action, args: { ...args, tabId } }, hooks));
        }
      }
    });
    const outcome = (cause: unknown): n8.BrowserStepOutcome =>
      cause instanceof n12.BrowserUserControlHeld
        ? { status: "user_control" }
        : { status: "error", error: redactText(cause instanceof Error ? cause.message : String(cause)) };
    return yield* run.pipe(
      Effect.catch((failure) => Effect.succeed(outcome(failure.cause))),
      Effect.catchDefect((defect) =>
        Effect.sync(() => {
          logger.warn(hostText("scriptStepWarn"), { action: step.action, error: toLogValue(defect) });
          return outcome(defect);
        }),
      ),
    );
  });
  readonly #runInputStep = Effect.fn("BrowserHost.runInputStep")(function* (
    this: BrowserHost,
    call: n13.BrowserInputCall,
    hooks: n13.BrowserDynamicToolHooks,
  ) {
    yield* this.#stopElementPicking(call.args.tabId);
    const action = yield* browserSync(() => n13.browserInputAction(call, hooks));
    return yield* this.#runAction(
      call.args.tabId,
      action.name,
      action.target,
      (tab, deadline, markDispatched) => action.run(tab.engine, deadline, markDispatched),
      n12.skipActionResult,
      n13.browserToolTimeout(call.args.timeoutMs),
    );
  });
  readonly #finalStepsSnapshot = Effect.fn("BrowserHost.finalStepsSnapshot")(function* (
    this: BrowserHost,
    params: DynamicToolCallParams,
    tabId: string,
  ) {
    yield* browserSync(() => this.#requireToolTab(params, tabId));
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      n12.readTabSnapshot(tab, tab.revision + 1, keepQueueBlocked).pipe(Effect.map((read) => read.snapshot)),
    );
  });
  readonly resolveUploadTarget = Effect.fn("BrowserHost.resolveUploadTarget")(function* (
    this: BrowserHost,
    params: DynamicToolCallParams,
  ): Effect.fn.Return<n2.BrowserUploadAssignment, BrowserOperationError> {
    const args = yield* browserSync(() => n14.parseBrowserToolArguments("upload_files", params.arguments));
    const tabId = args.tabId;
    yield* browserSync(() => this.#requireToolTab(params, tabId));
    const target = args.target;
    const timeoutMs = n13.browserToolTimeout(args.timeoutMs);
    return yield* this.#enqueue(tabId, (tab, keepQueueBlocked) =>
      n12.boundEngineOperation(
        tab,
        tab.engine.resolveUploadTarget(target),
        timeoutMs,
        hostText("uploadTargetTimeout"),
        keepQueueBlocked,
      ),
    ).pipe(
      Effect.provideService(n12.BrowserToolHold, (heldTabId: string) => this.#heldByUser(heldTabId)),
      Effect.provideService(n12.BrowserToolQueueWait, TOOL_QUEUE_WAIT_MS),
    );
  }).bind(this);
  readonly destroy = Effect.fn("BrowserHost.destroy")(function* (this: BrowserHost) {
    if (this.#destroying) return yield* Deferred.await(this.#destroying);
    const done = Deferred.makeUnsafe<void, BrowserOperationError>();
    this.#destroying = done;
    clearInterval(this.#idleTabSweep);
    for (const timer of this.#downloadStallTimers) clearTimeout(timer);
    this.#downloadStallTimers.clear();
    this.#stopPageChanges();
    this.#closeBackgroundWindow();
    const result = yield* Effect.exit(
      Effect.gen({ self: this }, function* () {
        const persistence = yield* Effect.forkIn(this.#persistState(), this.#scope, { startImmediately: true });
        const drains = [...this.#closingTabDrains.values()].map(Fiber.join);
        for (const target of this.#persistentSessions()) target.flushStorageData();
        for (const tab of this.#tabs.values()) {
          tab.closing = true;
          tab.engine.releaseDialogs();
          this.#unmountView(tab.view);
          drains.push(
            Effect.gen(function* () {
              yield* Deferred.await(tab.queue);
              yield* tab.engine.destroy();
              yield* Scope.close(tab.scope, Exit.void);
              if (!tab.contents.isDestroyed()) tab.contents.close();
            }),
          );
        }
        this.#tabs.clear();
        this.#locations.clear();
        this.#bCall("clearDestroyState");
        for (const tabId of [...this.#userControlWaiters.keys()]) this.#completeUserControlWaiters(tabId);
        this.#listeners.clear();
        this.#controls.dispose();
        this.#documentListeners.clear();
        this.#siteVisitListeners.clear();
        const results = yield* Effect.all(
          [
            browserCall(() => Promise.all(this.#persistentSessions().map((target) => target.cookies.flushStore()))),
            Fiber.join(persistence),
            Effect.all(drains.map(Effect.exit), { concurrency: "unbounded" }).pipe(
              Effect.flatMap((results) =>
                this.#recorder.destroy().pipe(
                  Effect.andThen(
                    Effect.suspend(() => {
                      const failure = results.find(Exit.isFailure);
                      return failure ? Effect.failCause(failure.cause) : Effect.void;
                    }),
                  ),
                ),
              ),
            ),
          ].map(Effect.exit),
          { concurrency: "unbounded" },
        );
        this.#closingTabDrains.clear();
        for (const target of this.#persistentSessions()) target.flushStorageData();
        yield* this.#persistLock.withPermit(Effect.void);
        yield* Effect.forEach([...this.#appliedProxies.keys()], this.#dropAppliedProxy, { discard: true });
        yield* Scope.close(this.#scope, Exit.void);
        const failure = results.find(Exit.isFailure);
        if (failure) return yield* Effect.failCause(failure.cause);
      }).pipe(Effect.uninterruptible),
    );
    yield* Deferred.done(done, result);
    return yield* result;
  }, Effect.uninterruptible).bind(this);
  readonly flushPersistentStorage = Effect.fn("BrowserHost.flushPersistentStorage")(function* (
    this: BrowserHost,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const sessions = this.#persistentSessions();
    for (const target of sessions) target.flushStorageData();
    yield* browserCall(() => Promise.all(sessions.map((target) => target.cookies.flushStore())));
    yield* this.#persistState();
  }).bind(this);
  readonly clearAgentSession = Effect.fn("BrowserHost.clearAgentSession")(function* (
    this: BrowserHost,
    agentId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* this.clearTabSession({ kind: "agent", key: n11.agentBrowserSessionKey(agentId) });
  }).bind(this);
  readonly clearTabSession = Effect.fn("BrowserHost.clearTabSession")(function* (
    this: BrowserHost,
    tabSession: n11.BrowserTabSession,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const partition = n11.browserTabPartition(tabSession);
    if (this.tabIdsInSession(tabSession).length > 0)
      return yield* browserFailure(new Error(sourceText("error.backend.browserSessionInUse")));
    if (!this.#tabSessions.has(partition) && !existsSync(join(app.getPath("sessionData"), "Partitions", partition)))
      return;
    const target = this.#tabSessions.get(partition) ?? session.fromPartition(`persist:${partition}`, { cache: true });
    this.#tabSessions.delete(partition);
    yield* this.#dropAppliedProxy(partition);
    yield* browserCall(() => target.clearStorageData());
    yield* browserCall(() => target.clearCache());
  }).bind(this);
  tabIdsInSession(tabSession: n11.BrowserTabSession): string[] {
    const partition = n11.browserTabPartition(tabSession);
    return [...this.#tabs.values()]
      .filter((tab) => tab.tabSession && n11.browserTabPartition(tab.tabSession) === partition)
      .map((tab) => tab.id);
  }
  listTabSessions(): { tabId: string; tabSession: n11.BrowserTabSession }[] {
    return [...this.#tabs.values()].flatMap((tab) =>
      tab.tabSession && !tab.closing ? [{ tabId: tab.id, tabSession: tab.tabSession }] : [],
    );
  }
  readonly #agentTabSession = Effect.fn("BrowserHost.agentTabSession")(function* (
    this: BrowserHost,
    agentId: string,
  ): Effect.fn.Return<n11.BrowserTabSession | undefined, BrowserOperationError> {
    const profile = this.#browserProfile(agentId);
    if (profile.kind === "shared") return undefined;
    if (profile.kind === "agent") return { kind: "agent", key: n11.agentBrowserSessionKey(agentId) };
    if (!this.#profileExists(profile.profileId))
      return yield* browserFailure(new Error(sourceText("error.backend.browserProfileMissing")));
    return { kind: "profile", profileId: profile.profileId };
  }).bind(this);
  readonly #applyProfileProxy = Effect.fn("BrowserHost.applyProfileProxy")(function* (
    this: BrowserHost,
    tabSession: n11.BrowserTabSession | undefined,
  ): Effect.fn.Return<void, BrowserOperationError> {
    if (tabSession?.kind !== "profile") return;
    yield* this.#proxyLock.withPermit(this.#setSessionProxy(tabSession));
  }).bind(this);
  readonly #setSessionProxy = Effect.fn("BrowserHost.setSessionProxy")(function* (
    this: BrowserHost,
    tabSession: Extract<n11.BrowserTabSession, { kind: "profile" }>,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const proxy = yield* browserSync(() => this.#profileProxy(tabSession.profileId));
    const partition = n11.browserTabPartition(tabSession);
    const key = JSON.stringify(proxy);
    const previous = this.#appliedProxies.get(partition);
    if (previous?.key === key) return;
    const target = this.#persistentTabSession(tabSession);
    this.#appliedProxies.delete(partition);
    const computerExit = this.#computerExit;
    const applied = yield* Effect.gen(function* () {
      const exit =
        proxy?.kind === "computer"
          ? computerExit(proxy.memberId)
          : proxy?.scheme === "socks5" && proxy.username !== null
            ? n7.socksExit({
                host: proxy.host,
                port: proxy.port,
                username: proxy.username,
                password: proxy.password ?? "",
              })
            : null;
      const relay = exit === null ? null : yield* n7.openBrowserProxyRelay(exit);
      const rules =
        relay !== null ? `http://${relay.host}:${relay.port}` : proxy?.kind === "address" ? proxyRules(proxy) : null;
      yield* Effect.gen(function* () {
        yield* browserCall(() =>
          target.setProxy(rules === null ? { mode: "system" } : { mode: "fixed_servers", proxyRules: rules }),
        );
        yield* browserCall(() => target.closeAllConnections());
        yield* browserCall(() => target.clearAuthCache());
      }).pipe(Effect.onError(() => relay?.close ?? Effect.void));
      const signIn =
        relay ??
        (proxy?.kind !== "address" || proxy.username === null
          ? null
          : { host: proxy.host, port: proxy.port, username: proxy.username, password: proxy.password ?? "" });
      return { key, proxy, signIn, relay } satisfies AppliedProxy;
    }).pipe(Effect.ensuring(previous?.relay?.close ?? Effect.void));
    this.#appliedProxies.set(partition, applied);
  }).bind(this);
  readonly #dropAppliedProxy = Effect.fn("BrowserHost.dropAppliedProxy")(function* (
    this: BrowserHost,
    partition: string,
  ) {
    yield* this.#proxyLock.withPermit(
      Effect.suspend(() => {
        const applied = this.#appliedProxies.get(partition);
        this.#appliedProxies.delete(partition);
        return applied?.relay?.close ?? Effect.void;
      }),
    );
  }).bind(this);
  readonly releaseProfileProxy = Effect.fn("BrowserHost.releaseProfileProxy")(function* (
    this: BrowserHost,
    profileId: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const tabSession: n11.BrowserTabSession = { kind: "profile", profileId };
    const partition = n11.browserTabPartition(tabSession);
    yield* this.#proxyLock.withPermit(
      Effect.gen({ self: this }, function* () {
        const applied = this.#appliedProxies.get(partition);
        if (applied === undefined || this.tabIdsInSession(tabSession).length > 0) return;
        const proxy = yield* browserSync(() => this.#profileProxy(profileId));
        if (applied.key === JSON.stringify(proxy)) return;
        this.#appliedProxies.delete(partition);
        if (applied.relay) yield* applied.relay.close;
      }),
    );
  }).bind(this);
  #tabProxySignIn(tab: Pick<n3.BrowserHostTab, "tabSession">): AppliedProxy["signIn"] {
    if (tab.tabSession?.kind !== "profile") return null;
    return this.#appliedProxies.get(n11.browserTabPartition(tab.tabSession))?.signIn ?? null;
  }
  #tabProxy(tab: Pick<n3.BrowserHostTab, "tabSession">): BrowserProxyConnection | null {
    if (tab.tabSession?.kind !== "profile") return null;
    return this.#appliedProxies.get(n11.browserTabPartition(tab.tabSession))?.proxy ?? null;
  }
  #tabRelay(tab: Pick<n3.BrowserHostTab, "tabSession">): n7.BrowserProxyRelay | null {
    if (tab.tabSession?.kind !== "profile") return null;
    return this.#appliedProxies.get(n11.browserTabPartition(tab.tabSession))?.relay ?? null;
  }
  #tabProxyFailure(tab: n3.BrowserHostTab, error: BrowserProxyFailure): n7.RelayExitFailure {
    if (this.#proxySignInRefused.has(tab)) return "signIn";
    return this.#tabRelay(tab)?.exitFailure() ?? error;
  }
  #noteProxyLoad(tab: n3.BrowserHostTab, failure: BrowserProxyFailure | null): void {
    const proxy = this.#tabProxy(tab);
    if (proxy === null) return;
    const changed = this.#bCall("proxyFailureSet", {
      proxyId: proxy.proxyId,
      failure,
      memberId: proxy.kind === "computer" ? proxy.memberId : null,
    });
    if (changed === true) this.#onProxyStatusChanged();
  }
  readonly #loadFailure = Effect.fn("BrowserHost.loadFailure")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
    failure: BrowserOperationError,
    url: string,
  ) {
    const proxyFailure = this.#proxyLoadFailure(tab, failure);
    if (proxyFailure !== failure || !browserHostOps.emptyResponseErrorNative(String(failure.cause)))
      return proxyFailure;
    const route = yield* Effect.tryPromise(() => this.#tabSession(tab).resolveProxy(url)).pipe(
      Effect.orElseSucceed(() => "DIRECT"),
    );
    if (!browserHostOps.isProxyRouteNative(route)) return failure;
    return browserFailure(
      new Error(
        sourceText(
          this.#tabProxy(tab) === null
            ? "error.backend.browserSystemProxyOrSiteClosed"
            : "error.backend.browserProfileProxyOrSiteClosed",
        ),
      ),
    );
  }).bind(this);
  #proxyLoadFailure(tab: n3.BrowserHostTab, failure: BrowserOperationError): BrowserOperationError {
    const proxy = this.#tabProxy(tab);
    const proxyError = proxyErrorInText(String(failure.cause));
    const storedReason = proxy ? this.#proxyFailureValue(proxy.proxyId) : null;
    const nativeProxy = browserHostOps.proxyFailureNative({
        proxyErrorFound: proxyError !== undefined,
        proxyPresent: proxy !== null,
        proxyKind: proxy?.kind ?? null,
        computerSystem:
          tab.tabSession?.kind !== "profile" || this.#appliedProxies.has(n11.browserTabPartition(tab.tabSession)),
        exitAddress: proxy?.kind === "computer" ? this.#tabRelay(tab)?.exitFailure() === "address" : false,
        reasonSignIn:
          proxy !== null && proxyError !== undefined
            ? (storedReason ?? this.#tabProxyFailure(tab, proxyError)) === "signIn"
            : false,
      });
    if (nativeProxy.code === "original") return failure;
    if (nativeProxy.code === "systemProxy")
      return browserFailure(new Error(sourceText("error.backend.browserSystemProxyFailed")));
    if (nativeProxy.code === "computerLocalAddress")
      return browserFailure(new Error(sourceText("error.backend.browserProxyComputerLocalAddress")));
    if (nativeProxy.code === "computerUnreachable")
      return browserFailure(new Error(sourceText("error.backend.browserProxyComputerUnreachable")));
    if (nativeProxy.code === "signIn" && proxy !== null && proxy.kind === "address")
      return browserFailure(new Error(sourceText("error.backend.browserProxySignInRefused", { name: proxy.host })));
    if (proxy !== null && proxy.kind === "address")
      return browserFailure(new Error(sourceText("error.backend.browserProxyUnreachable", { name: proxy.host })));
    throw new Error("Native operation is unavailable.");
  }
  proxyFailure(proxyId: string): BrowserProxyFailure | null {
    return this.#proxyFailureValue(proxyId);
  }
  forgetProxyFailure(proxyId: string): void {
    this.#bCall("proxyFailureDelete", { proxyId });
  }
  forgetComputerFailures(memberId: string): void {
    this.#bCall("proxyFailuresForgetMember", { memberId });
  }
  #persistentSessions(): Session[] {
    return [this.#session, ...this.#tabSessions.values()];
  }
  #tabSession(tab: Pick<n3.BrowserHostTab, "privateSession" | "tabSession">): Session {
    return tab.privateSession ?? (tab.tabSession ? this.#persistentTabSession(tab.tabSession) : this.#session);
  }
  #persistentTabSession(tabSession: n11.BrowserTabSession): Session {
    const partition = n11.browserTabPartition(tabSession);
    const existing = this.#tabSessions.get(partition);
    if (existing) return existing;
    const target = session.fromPartition(`persist:${partition}`, { cache: true });
    this.#configureSession(target, true);
    this.#tabSessions.set(partition, target);
    return target;
  }
  #createTab(
    id: string,
    requestedUrl: string,
    ownerThreadId: string | null,
    ownerAgentId: string | null,
    environment: BrowserEnvironment = n11.defaultBrowserEnvironment(),
    popupOptions?: BrowserWindowConstructorOptions,
    privateSession?: Session,
    tabSession?: n11.BrowserTabSession,
  ): n3.BrowserHostTab {
    if (this.#destroying) throw new Error("BrowserHost is shutting down.");
    const view = this.#createView(
      popupOptions,
      this.#tabSession({ ...(privateSession ? { privateSession } : {}), ...(tabSession ? { tabSession } : {}) }),
    );
    this.#mountView(view);
    const diagnostics = new BrowserDiagnostics();
    const queue = Deferred.makeUnsafe<void>();
    Deferred.doneUnsafe(queue, Exit.void);
    return {
      id,
      view,
      contents: view.webContents,
      popup: popupOptions !== undefined,
      ...(privateSession ? { privateSession } : {}),
      ...(tabSession ? { tabSession } : {}),
      requestedUrl,
      ownerThreadId,
      ownerAgentId,
      revision: 0,
      queue,
      scope: Scope.makeUnsafe(),
      pendingOperations: 0,
      focusOnVisible: false,
      environment,
      engine: new n2.BrowserCdpEngine(view.webContents, undefined, this.#pageRequests),
      diagnostics,
      recording: false,
      captureGeneration: 0,
      loadGeneration: 0,
      documents: 0,
      viewInvalidations: new Set(),
      viewContextMenu: null,
      lastUsedAt: Date.now(),
    };
  }
  #createView(popupOptions: BrowserWindowConstructorOptions | undefined, tabSession: Session): WebContentsView {
    const view = new WebContentsView({
      ...(popupOptions?.webContents ? { webContents: popupOptions.webContents } : {}),
      webPreferences: { ...popupOptions?.webPreferences, session: tabSession, ...this.#webPreferences },
    });
    view.webContents.setAudioMuted(true);
    view.setBackgroundColor("#0b0b0b");
    allowPinchZoom(view.webContents);
    return view;
  }
  #configureSession(target: Session, keepSessionCookies: boolean): void {
    app.userAgentFallback = sessionBrowserUserAgent(app.userAgentFallback);
    target.setUserAgent(sessionBrowserUserAgent(target.getUserAgent()), n6.preferredBrowserLanguageCodes());
    const hintRequests = new BrowserHintRequests();
    const tabFor = (id: number | undefined) => [...this.#tabs.values()].find((tab) => tab.contents.id === id);
    target.webRequest.onBeforeSendHeaders((details, callback) => {
      this.#pageRequests.started(details);
      const contents = details.webContents;
      const pageUrl =
        details.resourceType === "mainFrame"
          ? details.url
          : contents && !contents.isDestroyed()
            ? contents.getURL()
            : "";
      callback({
        requestHeaders: n6.browserRequestHeaders(
          details.url,
          details.requestHeaders,
          hintRequests.requested(details.url, pageUrl),
        ),
      });
    });
    target.webRequest.onHeadersReceived((details, callback) => {
      if (details.resourceType === "mainFrame") hintRequests.note(details.url, details.responseHeaders);
      const responseHeaders = keepSessionCookies ? headersKeepingSessionCookies(details.responseHeaders) : null;
      callback(responseHeaders ? { responseHeaders } : {});
    });
    target.webRequest.onCompleted((details) => {
      this.#pageRequests.ended(details);
      const tab = tabFor(details.webContentsId);
      if (tab && details.resourceType === "mainFrame")
        this.#noteProxyLoad(tab, details.statusCode === 407 ? "signIn" : null);
      if (!tab || tab.secret || tab.keptSecrets) return;
      const [diagnostic, page] = browserHostLogic<[BrowserDiagnosticEntry, boolean]>("networkCompleted", {
        method: details.method,
        statusCode: details.statusCode,
        urlField: diagnosticUrlField(details.url),
      });
      tab.diagnostics.add(diagnostic);
      if (page) this.#emitPageChange();
    });
    target.webRequest.onErrorOccurred((details) => {
      this.#pageRequests.ended(details);
      const tab = tabFor(details.webContentsId);
      const proxyError = browserHostOps.proxyNetErrorNative(details.error);
      if (tab && details.resourceType === "mainFrame" && (proxyError === "unreachable" || proxyError === "signIn")) {
        const failure = this.#tabProxyFailure(tab, proxyError);
        this.#noteProxyLoad(tab, failure === "address" ? null : failure);
      }
      if (!tab || tab.secret || tab.keptSecrets) return;
      const [diagnostic, page] = browserHostLogic<[BrowserDiagnosticEntry, boolean]>("networkError", {
        method: details.method,
        error: details.error,
        resourceType: details.resourceType,
        urlField: diagnosticUrlField(details.url),
      });
      tab.diagnostics.add(diagnostic);
      if (page) this.#emitPageChange();
    });
    target.setPermissionRequestHandler((webContents, permission, callback, details) => {
      if (permission === "geolocation") {
        this.#askLocation(webContents, callback);
        return;
      }
      callback(
        n6.isAllowedBrowserPermission(permission) || this.#recorder.allowsTabCapture(webContents, permission, details),
      );
    });
    target.setPermissionCheckHandler((webContents, permission) =>
      permission === "geolocation" ? this.#locationAllowed(webContents) : n6.isAllowedBrowserPermission(permission),
    );
    target.on("will-download", (event, item, contents) => {
      const tab = [...this.#tabs.values()].find((candidate) => candidate.contents === contents);
      if (tab?.secret) {
        event.preventDefault();
        return;
      }
      let noteId: number | null = null;
      const noteDownload = (text: string) => {
        if (!tab || tab.secret || tab.keptSecrets) return;
        const scrubbed = redactText(tab.engine.scrubText(hostText("downloadNotePrefix", { tabId: tab.id, text })));
        const { id, ownerThreadId, ownerAgentId, sharedThreadIds } = tab;
        const saved = this.#bCall("downloadNoteUpsert", {
          id: noteId,
          maxNotes: MAX_DOWNLOAD_NOTES,
          tab: { id, ownerThreadId, ownerAgentId, ...(sharedThreadIds ? { sharedThreadIds } : {}) },
          threadId: tab.lastToolChat?.threadId ?? ownerThreadId,
          text: scrubbed,
        });
        if (isDynamicRecord(saved) && typeof saved.id === "number") noteId = saved.id;
      };
      const stopped = (message: string) => {
        if (!tab || tab.secret || tab.keptSecrets) return;
        tab.diagnostics.add(
          browserHostLogic<BrowserDiagnosticEntry>("networkDiagnostic", {
            level: "error",
            message,
            urlField: diagnosticUrlField(item.getURL()),
          }),
        );
        noteDownload(message);
        this.#emitChanged();
      };
      const downloadSnapshot: { reserved: string[]; active: number } = JSON.parse(
        JSON.stringify(this.#bCall("downloadSnapshot")),
      );
      const startPlan = hostPlan("downloadStartPlan", {
          root: this.#downloadsRoot,
          name: item.getFilename(),
          reserved: downloadSnapshot.reserved,
          active: downloadSnapshot.active,
          total: item.getTotalBytes(),
          maxActive: MAX_ACTIVE_DOWNLOADS,
          maxBytes: MAX_DOWNLOAD_BYTES,
          now: Date.now(),
        });
      if (startPlan.code !== "start") {
        event.preventDefault();
        stopped(
          startPlan.code === "active"
            ? hostText("downloadActiveRefused", { maxActive: MAX_ACTIVE_DOWNLOADS })
            : hostText("downloadTooLarge"),
        );
        return;
      }
      const downloadPath = startPlan.path;
      this.#bCall("downloadStart", { path: downloadPath });
      item.setSavePath(downloadPath);
      noteDownload(hostText("downloadStarted", { path: downloadPath }));
      let stallBytes = item.getReceivedBytes();
      let lastProgressAt = Date.now();
      let stallTimer: NodeJS.Timeout | undefined;
      const stopStallTimer = () => {
        if (!stallTimer) return;
        clearTimeout(stallTimer);
        this.#downloadStallTimers.delete(stallTimer);
        stallTimer = undefined;
      };
      const watchStall = (delayMs: number) => {
        stallTimer = setTimeout(checkStall, delayMs);
        stallTimer.unref();
        this.#downloadStallTimers.add(stallTimer);
      };
      const checkStall = () => {
        stopStallTimer();
        if (this.#destroying) return;
        const received = item.getReceivedBytes();
        if (received > stallBytes) {
          stallBytes = received;
          lastProgressAt = Date.now();
        }
        const remainingMs = lastProgressAt + this.#downloadStallMs - Date.now();
        if (remainingMs > 0) {
          watchStall(remainingMs);
          return;
        }
        logger.warn(hostText("downloadStallWarn"), { stallMs: this.#downloadStallMs });
        item.cancel();
        stopped(hostText("downloadStalled"));
      };
      watchStall(this.#downloadStallMs);
      item.on("updated", () => {
        const received = item.getReceivedBytes();
        if (received > stallBytes) {
          stallBytes = received;
          lastProgressAt = Date.now();
        }
        if (item.getState() !== "progressing" || received <= MAX_DOWNLOAD_BYTES) return;
        logger.warn(hostText("downloadLimitWarn"), { limitBytes: MAX_DOWNLOAD_BYTES });
        item.cancel();
        stopped(hostText("downloadTooLarge"));
      });
      item.once("done", (_doneEvent, state) => {
        stopStallTimer();
        this.#bCall("downloadDone", { path: downloadPath });
        if (state === "interrupted") stopped(hostText("downloadInterrupted"));
        if (state !== "completed") return;
        if (!tab || tab.secret || tab.keptSecrets) return;
        const [diagnostic, note] = browserHostLogic<[BrowserDiagnosticEntry, string]>("downloadCompleted", {
          path: downloadPath,
          bytes: item.getReceivedBytes(),
          urlField: diagnosticUrlField(item.getURL()),
        });
        tab.diagnostics.add(diagnostic);
        noteDownload(note);
      });
    });
  }
  #agentRunsTab(tab: n3.BrowserHostTab): boolean {
    return (tab.ownerThreadId !== null || tab.ownerAgentId !== null) && !tab.secret && !this.#tabHeldOrTakeover(tab.id);
  }
  #siteSignIn(
    tab: n3.BrowserHostTab,
    details: AuthenticationResponseDetails,
    authInfo: AuthInfo,
    event: ElectronEvent,
    callback: (username?: string, password?: string) => void,
  ): void {
    const scheme = authInfo.scheme.toLowerCase();
    const url = URL.canParse(details.url) ? new URL(details.url) : null;
    if (
      !details.isRequestForNavigation ||
      (scheme !== "basic" && scheme !== "digest") ||
      url?.protocol !== "https:" ||
      details.url !== tab.mainFrameRequestUrl ||
      tab.secret
    )
      return;
    const answer = tab.httpSignInAnswer;
    delete tab.httpSignInAnswer;
    if (answer && answer.origin === url.origin && answer.realm === authInfo.realm) {
      event.preventDefault();
      callback(answer.username, answer.password);
      return;
    }
    tab.httpSignIn = { origin: url.origin, realm: authInfo.realm, refused: !details.firstAuthAttempt };
    this.#emitChanged();
  }
  #bindTabEvents(tab: n3.BrowserHostTab): void {
    const contents = tab.contents;
    const changed = () => this.#emitChanged();
    tab.engine.acceptPageAlerts((message) => {
      if (tab.closing || !this.#agentRunsTab(tab)) return false;
      tab.diagnostics.add({ kind: "console", level: "warning", message: `${PAGE_ALERT_ACCEPTED}${message}` });
      return true;
    });
    if (this.#tabProxy(tab)) contents.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    let proxySignIns = 0;
    contents.on("login", (event, details, authInfo, callback) => {
      if (!authInfo.isProxy) {
        this.#siteSignIn(tab, details, authInfo, event, callback);
        return;
      }
      event.preventDefault();
      const signIn = this.#tabProxySignIn(tab);
      if (
        signIn === null ||
        proxySignIns >= PROXY_SIGN_IN_ANSWERS ||
        authInfo.host.replace(/^\[|\]$/gu, "") !== signIn.host.replace(/^\[|\]$/gu, "") ||
        authInfo.port !== signIn.port
      ) {
        this.#proxySignInRefused.add(tab);
        callback();
        return;
      }
      proxySignIns += 1;
      callback(signIn.username, signIn.password);
    });
    contents.on("did-navigate", () => {
      proxySignIns = 0;
      this.#proxySignInRefused.delete(tab);
      delete tab.httpSignInAnswer;
    });
    contents.on("did-start-navigation", (details) => {
      if (!details.isMainFrame || details.isSameDocument) return;
      tab.mainFrameRequestUrl = n6.withoutFragment(details.url);
      if (!tab.httpSignIn) return;
      delete tab.httpSignIn;
      changed();
    });
    contents.on("did-redirect-navigation", (details) => {
      if (details.isMainFrame) tab.mainFrameRequestUrl = n6.withoutFragment(details.url);
    });
    contents.on("close", () => {
      if (tab.contents !== contents) return;
      if (!tab.closing && !this.#destroying && this.#tabs.get(tab.id) === tab) this.#notePageClosedTab(tab);
      tab.closing = true;
      tab.focusedAtPageClose = contents.isFocused();
    });
    contents.once("destroyed", () => {
      if (tab.contents !== contents) return;
      setImmediate(() => {
        void runCauseEffect(this.close(tab.id)).catch((error) =>
          logger.warn("Unable to clean up browser tab", { error: toLogValue(error) }),
        );
      });
    });
    let documentGeneration = 0;
    contents.on("did-frame-navigate", (_event, _url, _code, _status, isMainFrame) => {
      const generation = ++documentGeneration;
      if (!tab.engine.hasUploadDocuments()) {
        if (this.#tabs.get(tab.id) !== tab) return;
        for (const listener of this.#documentListeners) listener(tab.id, new Set());
        return;
      }
      if (this.#tabs.get(tab.id) !== tab) return;
      void runCauseEffect(
        this.#enqueue(tab.id, (queuedTab, keepQueueBlocked) =>
          n12.boundEngineOperation(
            queuedTab,
            queuedTab.engine.documentIds(),
            DOCUMENT_ENUMERATION_TIMEOUT_MS,
            hostText("documentEnumerationTimeout"),
            keepQueueBlocked,
          ),
        ),
      )
        .then((documentIds) => {
          if (generation !== documentGeneration || this.#tabs.get(tab.id) !== tab) return;
          for (const listener of this.#documentListeners) listener(tab.id, documentIds);
        })
        .catch((error) => {
          if (n12.isTimeoutError(error)) return;
          if (!isMainFrame || generation !== documentGeneration || this.#tabs.get(tab.id) !== tab) return;
          for (const listener of this.#documentListeners) listener(tab.id, new Set());
        });
    });
    contents.on("before-input-event", (event, input) => {
      if (this.#mountedViews.get(tab.view) === this.#window && this.#quitShortcut(input)) {
        event.preventDefault();
        return;
      }
      if (n9.isToggleDevToolsShortcut(input)) {
        event.preventDefault();
        this.#window.webContents.toggleDevTools();
        return;
      }
      if (n9.isGlobalSearchShortcut(input)) {
        event.preventDefault();
        this.#window.webContents.focus();
        const modifiers: Array<"meta" | "control"> = [input.meta ? "meta" : "control"];
        this.#window.webContents.sendInputEvent({ type: "keyDown", keyCode: "K", modifiers });
        this.#window.webContents.sendInputEvent({ type: "keyUp", keyCode: "K", modifiers });
        return;
      }
      if (n9.isCollapseBrowserShortcut(input)) {
        this.#collapseOnEscape(tab);
        return;
      }
      const shortcutWindow = this.#shortcutWindow(tab.view);
      if (n9.isBrowserViewShortcut(input, process.platform === "darwin") && shortcutWindow) {
        event.preventDefault();
        this.#forwardKeyToWindow(input, shortcutWindow);
        return;
      }
      if (!n9.isCloseBrowserTabShortcut(input)) return;
      event.preventDefault();
      setImmediate(() => void runCauseEffect(this.close(tab.id)).catch(() => undefined));
    });
    contents.on("context-menu", (event, params) => {
      const viewMenu = tab.viewContextMenu;
      const viewActive = Boolean(viewMenu && Date.now() <= viewMenu.until);
      tab.viewContextMenu = null;
      const plan = browserHostLogic<{
        items: string[];
        preventDefault: boolean;
        deliverView: boolean;
        viewMenu?: n1.BrowserViewContextMenu;
      }>("contextMenu", {
        selectionText: params.selectionText,
        isEditable: params.isEditable,
        linkURL: params.linkURL,
        srcURL: params.srcURL,
        mediaType: params.mediaType,
        viewActive,
        secret: Boolean(tab.secret),
        maxLength: n1.BROWSER_VIEW_CONTEXT_MENU_URL_MAX_LENGTH,
      });
      if (plan.preventDefault) event.preventDefault();
      if (viewActive) {
        if (plan.deliverView && plan.viewMenu) viewMenu?.deliver(plan.viewMenu);
        return;
      }
      if (plan.items.length === 0) return;
      const window = this.#mountedViews.get(tab.view);
      if (!window || window.isDestroyed()) return;
      const onPage = (act: (target: WebContents) => void) => () => {
        if (!contents.isDestroyed()) act(contents);
      };
      Menu.buildFromTemplate(
        plan.items.map((item) => {
          if (item === "separator") return { type: "separator" } as const;
          if (item === "copy-link") return { label: "Copy Link", click: () => clipboard.writeText(params.linkURL) };
          if (item === "copy-image-address")
            return { label: "Copy Image Address", click: () => clipboard.writeText(params.srcURL) };
          if (item === "cut") return { label: "Cut", click: onPage((target) => target.cut()) };
          if (item === "copy") return { label: "Copy", click: onPage((target) => target.copy()) };
          if (item === "paste") return { label: "Paste", click: onPage((target) => target.paste()) };
          return { label: "Select All", click: onPage((target) => target.selectAll()) };
        }),
      ).popup({ window });
    });
    this.#bindUserBrowsing(tab);
    contents.on("did-start-loading", () => this.#emitPageChange());
    contents.on("dom-ready", () => {
      watchUserEdits(contents);
      void contents.insertCSS(hostText("scrollbarGutterCss")).catch(() => undefined);
      if (this.#agentRunsTab(tab)) refuseCookieBanners(contents);
      if (this.#tabs.get(tab.id) === tab) this.#elementNotes.pageLoaded(tab);
    });
    contents.on("did-stop-loading", () => {
      if (tab.closing || tab.contents !== contents || contents.isDestroyed()) return;
      this.#emitPageChange();
      Effect.runFork(
        this.#syncViewBackground(tab).pipe(Effect.ignore, Effect.forkIn(tab.scope, { startImmediately: true })),
      );
    });
    contents.on("console-message", (...eventArgs) => {
      const details = browserHostLogic<BrowserConsoleMessageDetails | null>("consoleEvent", {
        args: eventArgs.slice(1),
        heldOrTakeover: this.#tabHeldOrTakeover(tab.id),
        secret: Boolean(tab.secret),
        secretDocument: Boolean(tab.secretDocument),
      });
      if (!details) return;
      tab.diagnostics.add({
        kind: "console",
        level: details.level,
        message: details.message,
        ...diagnosticUrlField(details.sourceId),
      });
      if (details.level === "error") this.#emitPageChange();
    });
    contents.on("did-fail-load", (_event, code, description, url, isMainFrame) => {
      if (!isMainFrame || code === -3 || tab.secret || tab.keptSecrets) return;
      tab.diagnostics.add({
        kind: "load",
        level: "error",
        message: `${code}: ${description}`,
        ...diagnosticUrlField(url),
      });
      this.#emitChanged();
    });
    contents.on("page-title-updated", () => this.#emitPageChange());
    contents.on("render-process-gone", (_event, details) => {
      if (tab.closing || tab.contents !== contents || contents.isDestroyed() || details.reason === "clean-exit") return;
      if (tab.endingSilentPage) return;
      tab.crashes = (tab.crashes ?? 0) + 1;
      if (tab.secret) return;
      const reload =
        (tab.ownerThreadId !== null || tab.ownerAgentId !== null) &&
        !tab.filledCard &&
        !tab.pendingRestore &&
        !this.#tabHeldOrTakeover(tab.id);
      tab.diagnostics.add({
        kind: "load",
        level: "error",
        message: reload ? n8.BROWSER_PAGE_CRASH_RELOADED : n8.BROWSER_PAGE_CRASH_KEPT,
      });
      if (reload) tab.pendingRestore = () => reloadCrashedPage(tab);
      this.#emitChanged();
    });
    let focusedBeforeCommit: WebContents | null = null;
    let focusPageAtCommit = false;
    const restoreFocusAfterCommit = () => {
      const previous = focusedBeforeCommit;
      focusedBeforeCommit = null;
      if (previous && contents.isFocused() && BrowserWindow.getFocusedWindow())
        n3.restoreWebContentsFocus(previous, contents);
    };
    const focusPersonRequestedPage = () => {
      if (!focusPageAtCommit) return false;
      focusPageAtCommit = false;
      if (this.#activeTabId !== tab.id || contents.isDestroyed()) return true;
      if (!this.#viewShown(tab.view)) tab.focusOnVisible = true;
      else if (BrowserWindow.getFocusedWindow()) this.#focusTab(tab);
      return true;
    };
    contents.on("did-start-navigation", (details) => {
      if (!details.isMainFrame || details.isSameDocument) return;
      focusPageAtCommit = tab.focusOnCommit === true;
      focusedBeforeCommit = focusPageAtCommit ? null : this.#focusedContentsOutsideTabs();
      tab.focusOnCommit = false;
    });
    contents.on("did-navigate", () => {
      if (!focusPersonRequestedPage()) restoreFocusAfterCommit();
    });
    contents.on("did-fail-load", (_event, code, _description, _url, isMainFrame) => {
      if (!isMainFrame || (code !== -3 && focusPersonRequestedPage())) return;
      if (contents.isFocused()) restoreFocusAfterCommit();
    });
    contents.on("did-navigate", (_event, url) => {
      if (
        this.#locations.navigated(tab.id, n4.locationOrigin(url)) &&
        this.#bCall("sharedLocationDelete", { tabId: tab.id }) === true
      )
        void runCauseEffect(tab.engine.setLocation(null)).catch(() => {});
      tab.documents += 1;
      this.#releaseScriptedDocument(tab);
      if (tab.secretDocument) {
        tab.secretDocument = false;
        tab.secretShown = false;
        tab.keptSecrets = undefined;
        contents.navigationHistory.clear();
      }
      if (tab.filledCard) {
        tab.filledCard = false;
        contents.navigationHistory.clear();
      }
      if (tab.secret?.submitted) {
        tab.secret.replaced = true;
        if (!tab.secret.running) {
          contents.navigationHistory.clear();
          tab.secret = undefined;
          this.#syncAttachedView();
          tab.diagnostics.clearDiagnostics();
        }
      }
      if (this.#tabs.get(tab.id) !== tab) return;
      if (n11.isPersistableBrowserUrl(url)) tab.requestedUrl = n11.persistentBrowserUrl(url);
      this.#noteSiteVisit(tab, url);
      tab.revision += 1;
      changed();
      this.#schedulePersist();
    });
    contents.on("did-navigate-in-page", (_event, url, isMainFrame) => {
      if (this.#tabs.get(tab.id) !== tab) return;
      if (isMainFrame && n11.isPersistableBrowserUrl(url) && !keptSecretIn(tab, url))
        tab.requestedUrl = n11.persistentBrowserUrl(url);
      tab.revision += 1;
      if (isMainFrame) this.#elementNotes.pageChanged(tab);
      this.#emitPageChange();
      this.#schedulePersist();
    });
    contents.on("will-navigate", (event, url) => {
      if (!n6.isAllowedMainUrl(url)) event.preventDefault();
    });
    contents.on("will-frame-navigate", (event) => {
      this.#blockKeptSecretNavigation(tab, event);
    });
    contents.on("will-redirect", (event) => {
      if (this.#blockKeptSecretNavigation(tab, event) || !event.isMainFrame) return;
      if (!n6.isAllowedMainUrl(event.url)) event.preventDefault();
    });
    contents.setWindowOpenHandler(({ url, referrer, postBody, disposition }) => {
      if (this.#destroying || this.#tabs.get(tab.id) !== tab) return { action: "deny" };
      const unsupported = !["foreground-tab", "background-tab", "new-window"].includes(disposition);
      const failure =
        tab.secret || keptSecretIn(tab, url)
          ? sourceText("error.backend.popupSecureInput")
          : unsupported
            ? sourceText("error.backend.popupUnsupportedType")
            : !n6.isAllowedMainUrl(url)
              ? sourceText("error.backend.popupUnsupportedAddress")
              : !this.#hasTabCapacity(tab.ownerThreadId, tab.ownerAgentId)
                ? sourceText("error.backend.popupTabLimit")
                : this.#memoryLow()
                  ? sourceText("error.backend.browserLowMemory")
                  : undefined;
      if (failure) {
        tab.popupFailure = { id: randomUUID(), message: failure };
        this.#emitChanged();
        return { action: "deny" };
      }
      let popup: n3.BrowserHostTab | undefined;
      return {
        action: "allow",
        outlivesOpener: true,
        overrideBrowserWindowOptions: { webPreferences: { ...this.#webPreferences, session: this.#tabSession(tab) } },
        createWindow: (options) => {
          if (popup) return popup.contents;
          popup = this.#createTab(
            randomUUID(),
            url,
            tab.ownerThreadId,
            tab.ownerAgentId,
            structuredClone(tab.environment),
            options,
            tab.privateSession,
            tab.tabSession,
          );
          popup.contents.setBackgroundThrottling(false);
          if (tab.sharedThreadIds?.size) popup.sharedThreadIds = new Set(tab.sharedThreadIds);
          if (options.webContents?.opener) {
            popup.openerTabId = tab.id;
            popup.hasSharedBrowsingContext = true;
            tab.hasSharedBrowsingContext = true;
          }
          this.#tabs.set(popup.id, popup);
          this.#bindTabEvents(popup);
          tab.popupFailure = undefined;
          if (this.#tabWatched(tab) || !this.#pageWatched()) this.#activeTabId = popup.id;
          popup.focusOnVisible = this.#tabHasFocus();
          this.#syncAttachedView();
          this.#emitChanged();
          this.#schedulePersist();
          const created = popup;
          void runCauseEffect(
            n12.enqueueTabOperation(created, () => created.engine.setEnvironment(created.environment), true),
          ).catch((error) => {
            logger.warn(hostText("popupEnvironmentWarn"), { error: toLogValue(error) });
          });
          if (!options.webContents)
            void created.contents
              .loadURL(url, {
                httpReferrer: referrer,
                ...(postBody
                  ? {
                      postData: postBody.data,
                      extraHeaders: `content-type: ${postBody.contentType}${postBody.boundary ? `; boundary=${postBody.boundary}` : ""}`,
                    }
                  : {}),
              })
              .catch(() => {
                if (this.#tabs.get(tab.id) !== tab) return;
                tab.popupFailure = { id: randomUUID(), message: sourceText("error.backend.popupLoadFailed") };
                this.#emitChanged();
              });
          return created.contents;
        },
      };
    });
  }
  #shortcutWindow(view: WebContentsView): BrowserWindow | null {
    const mounted = this.#mountedViews.get(view);
    if (mounted === this.#window) return mounted;
    return this.#pictureInPictureShortcuts && mounted === this.#pictureInPictureWindow ? mounted : null;
  }
  #forwardKeyToWindow(input: Input, window: BrowserWindow = this.#window): void {
    if (window.isDestroyed()) return;
    const keyCode = hostValue("text", "keyCode", { key: input.key });
    const modifiers: Array<"shift" | "control" | "alt" | "meta"> = [];
    if (input.shift) modifiers.push("shift");
    if (input.control) modifiers.push("control");
    if (input.alt) modifiers.push("alt");
    if (input.meta) modifiers.push("meta");
    window.webContents.focus();
    window.webContents.sendInputEvent({ type: "keyDown", keyCode, modifiers });
    window.webContents.sendInputEvent({ type: "keyUp", keyCode, modifiers });
  }
  #collapseOnEscape(tab: n3.BrowserHostTab): void {
    if (!this.#collapsesOnEscape(tab)) return;
    const frame = tab.contents.focusedFrame ?? tab.contents.mainFrame;
    if (!frame || frame.isDestroyed()) return;
    void frame
      .executeJavaScript(n9.EDITABLE_FOCUS_SCRIPT, true)
      .then((editable) => {
        if (editable !== false) return;
        if (!this.#collapsesOnEscape(tab) || this.#window.isDestroyed()) return;
        this.#window.webContents.focus();
        this.#window.webContents.sendInputEvent({ type: "keyDown", keyCode: "Escape" });
        this.#window.webContents.sendInputEvent({ type: "keyUp", keyCode: "Escape" });
      })
      .catch(() => undefined);
  }
  #collapsesOnEscape(tab: n3.BrowserHostTab): boolean {
    return this.#target === "main" && this.#visible && this.#activeTabId === tab.id && this.#attachedView === tab.view;
  }
  readonly #syncViewBackground = Effect.fn("BrowserHost.syncViewBackground")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* Effect.gen({ self: this }, function* () {
      const background = yield* browserCall(() =>
        tab.contents.executeJavaScript(
          `(() => {
          const transparent = "rgba(0, 0, 0, 0)";
          const body = document.body ? getComputedStyle(document.body).backgroundColor : transparent;
          if (body !== transparent) return body;
          const root = getComputedStyle(document.documentElement).backgroundColor;
          if (root !== transparent) return root;
          return location.href === "about:blank" ? "#0b0b0b" : "#ffffff";
        })()`,
          true,
        ),
      );
      if (isString(background)) tab.view.setBackgroundColor(background);
    }).pipe(Effect.catch(() => Effect.void));
  });
  #snapshotReader(params: DynamicToolCallParams, full = false): SnapshotDeliver {
    const reader = { threadId: params.threadId, turnId: params.turnId, full };
    return (snapshot) =>
      Effect.gen({ self: this }, function* () {
        const tab = this.#tabs.get(snapshot.tabId);
        if (!tab) return fullSnapshotPayload(snapshot);
        const outcome = n10.deliverSnapshot(
          snapshot,
          tab.delivered,
          reader,
          tab.engine.referenceFloor,
          (ref) => tab.engine.isCurrentReference(ref),
        );
        tab.delivered = outcome.delivered;
        return outcome.payload;
      });
  }
  readonly #snapshotResult = Effect.fn("BrowserHost.snapshotResult")(function* (
    this: BrowserHost,
    deliver: SnapshotDeliver,
    result: n2.SnapshotReadResult,
    mode: BrowserImageMode,
    imageUrl: string | null,
  ) {
    if (!imageUrl) return yield* snapshotTextResult(deliver, result.snapshot);
    result.snapshot.image = {
      included: true,
      reason: mode === "always" ? "requested" : result.imageReason,
      width: result.snapshot.viewport.width,
      height: result.snapshot.viewport.height,
    };
    return {
      success: true,
      contentItems: [
        { type: "inputText" as const, text: yield* snapshotJson(deliver, result.snapshot) },
        { type: "inputImage" as const, imageUrl },
      ],
    };
  });
  #blockMainPinchZoom(blocked: boolean): void {
    if (!this.#window.isDestroyed()) blockPinchZoom(this.#window.webContents, blocked);
  }
  #syncAgentPinchZoom(state: BrowserControlState): void {
    for (const tab of this.#tabs.values()) {
      if (!tab.contents.isDestroyed()) blockPinchZoom(tab.contents, drivenByAgent(state, tab));
    }
  }
  #syncAttachedView(): void {
    const tab = this.#activeTabId ? this.#tabs.get(this.#activeTabId) : null;
    const targetWindow = this.#target === "picture-in-picture" ? this.#pictureInPictureWindow : this.#window;
    const nativeView = browserHostOps.syncAttachedViewNative({
      visible: this.#visible,
      hasBounds: this.#bounds !== null,
      hasTab: tab !== null,
      tabClosing: tab?.closing ?? false,
      tabDestroyed: tab?.contents.isDestroyed() ?? false,
      secretSubmitted: tab?.secret?.submitted ?? false,
      takeoverHas: tab ? this.#takeoverHas(tab.id) : false,
      hasTargetWindow: targetWindow !== null,
      targetDestroyed: targetWindow?.isDestroyed() ?? false,
      attachedDiffers: tab ? this.#attachedView !== tab.view : false,
    });
    if (nativeView === "hide") {
      this.#hideAttachedView();
      this.#mainPageListener?.(null);
      this.#blockMainPinchZoom(false);
      return;
    }
    if (!tab || !targetWindow) return;
    if (nativeView === "mountNew") this.#hideAttachedView();
    this.#mountView(tab.view, targetWindow);
    this.#attachedView = tab.view;
    tab.view.setBorderRadius(0);
    const zoomFactor = targetWindow.webContents.getZoomFactor();
    const currentBounds = this.#bounds;
    if (!currentBounds) return;
    const bounds = validateBounds({
      x: currentBounds.x * zoomFactor,
      y: currentBounds.y * zoomFactor,
      width: currentBounds.width * zoomFactor,
      height: currentBounds.height * zoomFactor,
    });
    tab.view.setBounds(bounds);
    this.#unthrottle(tab);
    tab.view.setVisible(true);
    this.#attachedViewShown = true;
    tab.contents.invalidate();
    this.#raisePictureInPictureOverlay();
    this.#mainPageListener?.(this.#target === "main" ? { tabId: tab.id, bounds, zoomFactor } : null);
    this.#blockMainPinchZoom(this.#target === "main");
    if (tab.focusOnVisible && !this.#inBackgroundWindow(tab.view)) {
      tab.focusOnVisible = false;
      tab.contents.focus();
    }
  }
  #hideAttachedView(): void {
    this.#attachedViewShown = false;
    if (this.#attachedView) this.#hideView(this.#attachedView);
  }
  #hideView(view: WebContentsView): void {
    view.setVisible(SHOWS_VIEWS_IN_BACKGROUND && this.#inBackgroundWindow(view));
  }
  #viewShown(view: WebContentsView): boolean {
    return SHOWS_VIEWS_IN_BACKGROUND ? view === this.#attachedView && this.#attachedViewShown : view.getVisible();
  }
  #raisePictureInPictureOverlay(): void {
    const overlay = this.#pictureInPictureOverlayView;
    const window = this.#pictureInPictureWindow;
    if (this.#target !== "picture-in-picture" || !overlay || !window || window.isDestroyed()) return;
    window.contentView.removeChildView(overlay);
    window.contentView.addChildView(overlay);
  }
  #focusTab(tab: n3.BrowserHostTab): void {
    if (
      this.#tabs.get(tab.id) !== tab ||
      this.#activeTabId !== tab.id ||
      !this.#viewShown(tab.view) ||
      tab.contents.isDestroyed()
    )
      return;
    if (this.#inBackgroundWindow(tab.view)) {
      tab.focusOnVisible = true;
      return;
    }
    tab.contents.focus();
  }
  #mountView(view: WebContentsView, window = this.#window): void {
    const parent = this.#nativeParent(window);
    const currentWindow = this.#mountedViews.get(view);
    const nativeMount = browserHostOps.mountViewDecisionNative({
      isMainWindow: window === this.#window,
      sameWindow: currentWindow === window,
    });
    if (nativeMount.syncBackground === true) this.#syncBackgroundWindow();
    if (nativeMount.code === "sameWindow") {
      parent.contentView.addChildView(view);
      return;
    }
    const currentParent = currentWindow && this.#nativeParent(currentWindow);
    if (currentParent && !currentParent.isDestroyed()) currentParent.contentView.removeChildView(view);
    parent.contentView.addChildView(view);
    this.#mountedViews.set(view, window);
    view.setVisible(true);
    view.setBounds(this.#hiddenViewBounds(window));
    this.#hideView(view);
  }
  #hiddenViewBounds(window: BrowserWindow): Rectangle {
    const boundsForNative = this.#bounds && window === this.#window ? this.#bounds : null;
    const { width, height } = electronScreen.getPrimaryDisplay().workAreaSize;
    return hostPlan("hiddenBoundsPlan", {
        hasBounds: boundsForNative !== null,
        isMainWindow: window === this.#window,
        width: boundsForNative?.width ?? 0,
        height: boundsForNative?.height ?? 0,
        zoomFactor: boundsForNative ? window.webContents.getZoomFactor() : 1,
        screenWidth: width,
        screenHeight: height,
        minWidth: MIN_HIDDEN_VIEWPORT.width,
        minHeight: MIN_HIDDEN_VIEWPORT.height,
        toolbarHeight: CHROME_TOOLBAR_HEIGHT,
        dimLimit: INPUT_LIMITS.browserDimension,
      });
  }
  #nativeParent(window: BrowserWindow): BaseWindow {
    return window === this.#window && this.#mainViewsInBackground && this.#backgroundWindow
      ? this.#backgroundWindow
      : window;
  }
  #inBackgroundWindow(view: WebContentsView): boolean {
    const window = this.#mountedViews.get(view);
    return window !== undefined && this.#nativeParent(window) !== window;
  }
  #syncBackgroundWindow(): boolean {
    const window = this.#window;
    const backgroundState = !window.isVisible() || window.isMinimized();
    const nativeWindow = browserHostOps.backgroundWindowGuardNative({
        usesBackground: USES_BACKGROUND_WINDOW,
        windowDestroyed: window.isDestroyed(),
        destroying: this.#destroying !== null,
        darwinHidden: process.platform === "darwin" && app.isHidden(),
        background: backgroundState,
        currentBackground: this.#mainViewsInBackground,
      });
    if (nativeWindow.code !== "proceed") return false;
    const background = backgroundState;
    const from = this.#nativeParent(window);
    if (background) {
      this.#backgroundWindow ??= this.#openBackgroundWindow();
      this.#backgroundWindow.setBounds(this.#backgroundBounds(window));
      this.#backgroundWindow.showInactive();
    }
    this.#mainViewsInBackground = background;
    this.#moveMainViews(from, this.#nativeParent(window), background);
    if (!background) this.#backgroundWindow?.hide();
    return true;
  }
  #openBackgroundWindow(): BaseWindow {
    const background = createBackgroundWindow();
    this.#hideFromWindowSwitchers(background);
    background.once("closed", () => {
      if (this.#backgroundWindow !== background) return;
      this.#backgroundWindow = null;
      if (!this.#mainViewsInBackground) return;
      this.#mainViewsInBackground = false;
      if (!this.#window.isDestroyed()) this.#moveMainViews(background, this.#window, false);
    });
    return background;
  }
  #moveMainViews(from: BaseWindow, to: BaseWindow, background: boolean): void {
    for (const [view, owner] of this.#mountedViews) {
      if (owner !== this.#window) continue;
      if (!from.isDestroyed()) from.contentView.removeChildView(view);
      to.contentView.addChildView(view);
      if (SHOWS_VIEWS_IN_BACKGROUND)
        view.setVisible(background || (view === this.#attachedView && this.#attachedViewShown));
    }
  }
  #backgroundBounds(window: BrowserWindow): Rectangle {
    const nativeBounds = browserHostOps.backgroundBoundsDecisionNative({
        showsInBackground: SHOWS_VIEWS_IN_BACKGROUND,
        win32NotMinimized: process.platform !== "win32" || !window.isMinimized(),
      });
    if (nativeBounds.code === "tiny") {
      const { x, y } = window.getContentBounds();
      return { x, y, width: 1, height: 1 };
    }
    if (nativeBounds.code === "contentBounds") return window.getContentBounds();
    const { x, y, width, height } = window.getNormalBounds();
    let right = width;
    let bottom = height;
    for (const [view, owner] of this.#mountedViews) {
      if (owner !== window) continue;
      const bounds = view.getBounds();
      right = Math.max(right, bounds.x + bounds.width);
      bottom = Math.max(bottom, bounds.y + bounds.height);
    }
    return { x, y, width: right, height: bottom };
  }
  #closeBackgroundWindow(): void {
    const background = this.#backgroundWindow;
    this.#backgroundWindow = null;
    this.#mainViewsInBackground = false;
    if (!background || background.isDestroyed()) return;
    for (const view of [...background.contentView.children]) background.contentView.removeChildView(view);
    background.destroy();
  }
  #unmountView(view: WebContentsView): void {
    view.setVisible(false);
    const window = this.#mountedViews.get(view);
    const parent = window && this.#nativeParent(window);
    if (parent && !parent.isDestroyed()) parent.contentView.removeChildView(view);
    this.#mountedViews.delete(view);
    if (this.#attachedView === view) {
      this.#attachedView = null;
      this.#attachedViewShown = false;
    }
  }
  #rendererGone(tabId: string): Effect.Effect<n8.BrowserStepOutcome> {
    return Effect.callback<n8.BrowserStepOutcome>((resume) => {
      const contents = this.#tabs.get(tabId)?.contents;
      if (!contents || contents.isDestroyed()) return;
      const gone = (_event: Electron.Event, details: Electron.RenderProcessGoneDetails) => {
        const tab = this.#tabs.get(tabId);
        if (details.reason !== "clean-exit" && tab && !tab.closing && !tab.endingSilentPage)
          resume(Effect.succeed({ status: "page_crashed" }));
      };
      contents.on("render-process-gone", gone);
      return Effect.sync(() => contents.off("render-process-gone", gone));
    });
  }
  #pageCrashFailure(tabId: string): Effect.Effect<never, BrowserOperationError> {
    return this.#rendererGone(tabId).pipe(
      Effect.flatMap(() =>
        Effect.fail(
          browserFailure(
            new Error(
              this.#tabs.get(tabId)?.pendingRestore === undefined
                ? n8.BROWSER_PAGE_CRASH_KEPT
                : n8.BROWSER_PAGE_CRASH_RELOADED,
            ),
          ),
        ),
      ),
    );
  }
  readonly #requireTab = Effect.fn("BrowserHost.requireTab")(function* (this: BrowserHost, tabId: string) {
    const tab = this.#tabs.get(tabId);
    if (!tab) return yield* browserFailure(new Error(hostText("unknownTab", { tabId })));
    yield* this.#wake(tab);
    tab.lastUsedAt = Date.now();
    this.#unthrottle(tab);
    return tab;
  });
  #requireToolTab(params: DynamicToolCallParams, tabId: string, dialogTool = false, closing = false): void {
    const tab = this.listTabs().find((candidate) => candidate.id === tabId);
    const closedTab = tab ? undefined : this.#pageClosedGet(tabId);
    const secret = this.#tabs.get(tabId)?.secret;
    const hostTab = this.#tabs.get(tabId);
    const engine = hostTab?.engine;
    const dialog = engine?.dialog;
    const nativeTab = browserHostLogic<{ code: string; message?: string }>("requireToolTab", {
      tabId,
      tabFound: tab !== undefined,
      closedUsable: closedTab !== undefined && this.#canUseToolTab(params, { ...closedTab, id: tabId }),
      canUseTab: tab ? this.#canUseToolTab(params, tab) : false,
      secretPresent: secret !== undefined,
      secretSkip: secret !== undefined && closing && secret.submitted && !secret.running,
      takeover: this.#takeoverHas(tabId),
      heldByUser: this.#heldByUser(tabId),
      dialogPresent: dialog !== undefined,
      dialogTool,
      dialogOwned:
        dialog !== undefined && !dialogTool
          ? (engine?.dialogOwnedBy({ threadId: params.threadId, turnId: params.turnId }) ?? false)
          : false,
      dialog: dialog ? { type: dialog.type, message: dialog.message, id: dialog.id } : null,
    });
    if (nativeTab.code === "throwHeld") throw new n12.BrowserUserControlHeld(tabId);
    if (nativeTab.code !== "ok" && nativeTab.code !== "dialog") throw new Error(nativeTab.message ?? "");
    if (hostTab) hostTab.lastToolChat = { threadId: params.threadId, at: Date.now() };
    if (nativeTab.code === "dialog") throw new Error(nativeTab.message ?? "");
  }
  #canUseToolTab(
    params: DynamicToolCallParams,
    tab: Pick<BrowserTab, "id" | "ownerThreadId" | "ownerAgentId"> & { sharedThreadIds?: ReadonlySet<string> },
  ): boolean {
    const chatOf = this.#agentChat;
    const shared = (tab.sharedThreadIds ?? this.#tabs.get(tab.id)?.sharedThreadIds)?.has(params.threadId) ?? false;
    return hostValue("boolean", "toolTabUsable", {
        rt: params.threadId,
        ra: params.ownerAgentId ?? null,
        tt: tab.ownerThreadId,
        ta: tab.ownerAgentId,
        sh: shared,
        rs: chatOf(params.threadId)?.agentId ?? null,
        os: tab.ownerThreadId === null ? null : (chatOf(tab.ownerThreadId)?.agentId ?? null),
      });
  }
  #notePageClosedTab(tab: n3.BrowserHostTab): void {
    if (tab.ownerThreadId === null && tab.ownerAgentId === null) return;
    logger.info(hostText("pageClosedLog"), { tabId: tab.id, host: n6.logUrlHost(tab.requestedUrl) });
    this.#bCall("pageClosedPut", {
      tabId: tab.id,
      ownerThreadId: tab.ownerThreadId,
      ownerAgentId: tab.ownerAgentId,
      sharedThreadIds: tab.sharedThreadIds ? [...tab.sharedThreadIds] : [],
      limit: PAGE_CLOSED_TAB_LIMIT,
    });
  }
  toolCanUseTab(params: DynamicToolCallParams, tabId: string): boolean {
    const tab = this.listTabs().find((candidate) => candidate.id === tabId);
    return tab !== undefined && this.#canUseToolTab(params, tab);
  }
  shareTab(tabId: string, target: { agentId: string; threadId: string }): void {
    const tab = this.#tabs.get(tabId);
    if (!tab || tab.closing || tab.privateSession || tab.ownerAgentId === null) return;
    if (tab.ownerAgentId !== target.agentId || tab.ownerThreadId === target.threadId) return;
    if (tab.sharedThreadIds?.has(target.threadId)) return;
    tab.sharedThreadIds = (tab.sharedThreadIds ?? new Set()).add(target.threadId);
    this.#schedulePersist();
  }
  contextCompacted(threadId: string): void {
    for (const tab of this.#tabs.values()) if (tab.delivered?.threadId === threadId) delete tab.delivered;
  }
  unshareThread(threadId: string): void {
    let changed = false;
    for (const tab of this.#tabs.values()) changed = tab.sharedThreadIds?.delete(threadId) === true || changed;
    if (changed) this.#schedulePersist();
  }
  agentTab(tabId: string, agentId: string): { title: string; url: string } | null {
    const tab = this.#tabs.get(tabId);
    if (!tab || tab.closing || tab.contents.isDestroyed() || tab.ownerAgentId !== agentId) return null;
    const { title, url } = n3.toPublicTab(tab);
    return { title: tab.engine.scrubText(title), url: tab.engine.scrubText(url) };
  }
  readonly #startViewStream = Effect.fn("BrowserHost.startViewStream")(function* (
    this: BrowserHost,
    tab: n3.BrowserHostTab,
    open: () => Effect.Effect<() => Effect.Effect<void>, BrowserOperationError>,
  ) {
    const start = yield* Effect.forkChild(open(), { startImmediately: true });
    for (;;) {
      const done = yield* Fiber.await(start).pipe(Effect.timeoutOption(VIEW_START_CHECK_MS));
      if (Option.isSome(done) && Exit.isSuccess(done.value)) return done.value.value;
      const agentOperationRuns = tab.pendingOperations > (tab.previewCapture ? 1 : 0);
      if (agentOperationRuns && Option.isNone(done)) continue;
      if (agentOperationRuns || !(yield* this.#pageStopped(tab))) return yield* Fiber.join(start);
      break;
    }
    yield* Fiber.interrupt(start);
    const late = yield* Fiber.await(start);
    if (Exit.isSuccess(late)) yield* late.value();
    yield* this.#reloadPage(tab.id).pipe(Effect.timeoutOption(CRASH_RELOAD_TIMEOUT_MS), Effect.ignore);
    return yield* open();
  });
  readonly #pageStopped = Effect.fn("BrowserHost.pageStopped")(function* (this: BrowserHost, tab: n3.BrowserHostTab) {
    if (tab.secret) return false;
    if (tab.endingSilentPage || (!tab.contents.isDestroyed() && tab.contents.isCrashed())) return true;
    return yield* this.#leaveSilentPage(tab.id);
  });
  readonly #leaveSilentPage = Effect.fn("BrowserHost.leaveSilentPage")(function* (
    this: BrowserHost,
    tabId: string,
    direction?: BrowserNavigationDirection | "reload",
    afterSignIn = false,
  ) {
    const tab = this.#tabs.get(tabId);
    if (!tab || tab.closing || tab.pendingRestore || tab.contents.isDestroyed()) return false;
    const protection = tab.secret;
    const blockedBySignIn = () =>
      tab.secret !== protection || (protection !== undefined && !(afterSignIn && signInEnded(protection)));
    if (blockedBySignIn()) return false;
    if (direction === "back" && !n3.hasHistoryEntry(tab.contents, -1)) return false;
    if (direction === "forward" && !n3.hasHistoryEntry(tab.contents, 1)) return false;
    if (yield* tab.engine.pageAnswers().pipe(Effect.orElseSucceed(() => true))) return false;
    if (blockedBySignIn() || tab.closing || tab.contents.isDestroyed()) return false;
    logger.warn(hostText("endingSilentPageLog"));
    const contents = tab.contents;
    yield* Effect.callback<void>((resume) => {
      const gone = () => resume(Effect.void);
      contents.once("render-process-gone", gone);
      tab.endingSilentPage = true;
      contents.forcefullyCrashRenderer();
      return Effect.sync(() => {
        if (!contents.isDestroyed()) contents.off("render-process-gone", gone);
      });
    }).pipe(
      Effect.timeoutOption(SILENT_PAGE_EXIT_WAIT_MS),
      Effect.ensuring(
        Effect.sync(() => {
          tab.endingSilentPage = false;
        }),
      ),
    );
    return true;
  });
  readonly #enqueue = Effect.fn("BrowserHost.enqueue")(function* <T>(
    this: BrowserHost,
    tabId: string,
    operation: (
      tab: n3.BrowserHostTab,
      keepQueueBlocked: n3.KeepQueueBlocked,
    ) => Effect.Effect<T, BrowserOperationError>,
    allowProtected = false,
  ) {
    const tab = yield* this.#requireTab(tabId);
    return yield* n12.enqueueTabOperation(tab, operation, allowProtected);
  });
  #stopElementPicking(tabId: string): Effect.Effect<void> {
    const tab = this.#tabs.get(tabId);
    return tab?.elementNotes?.picking ? this.#elementNotes.stop(tab).pipe(Effect.ignore) : Effect.void;
  }
  readonly #runAction = Effect.fn("BrowserHost.runAction")(function* <A>(
    this: BrowserHost,
    tabId: string,
    action: string,
    target: BrowserTarget | undefined,
    operation: (
      tab: n3.BrowserHostTab,
      deadline: number,
      markDispatched: () => void,
      keepPageLoading: () => void,
    ) => Effect.Effect<void, BrowserOperationError>,
    readResult: n12.ActionResultReader<A>,
    timeoutMs?: number,
    onOperationStarted?: (completion: Fiber.Fiber<void, BrowserOperationError>) => void,
  ): Effect.fn.Return<A | ClosedTabResult | n12.DialogTabResult, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    return yield* n12.runTabAction(tab, action, target, operation, readResult, timeoutMs, onOperationStarted);
  });
  readonly #runEvaluation = Effect.fn("BrowserHost.runEvaluation")(function* (
    this: BrowserHost,
    tabId: string,
    expression: string,
    awaitPromise: boolean,
    timeoutMs: number,
    undefinedAsNull = false,
    maxBytes?: number,
  ): Effect.fn.Return<BrowserJsonValue, BrowserOperationError> {
    const tab = yield* this.#requireTab(tabId);
    const markScripted = () => {
      const origin = urlOrigin(n3.currentTabUrl(tab));
      if (!origin) return;
      markScriptedOrigin(tab, origin);
      this.#cacheTainted(this.#tabSession(tab)).add(origin);
    };
    return yield* n12
      .runTabEvaluation(
        tab,
        () => {
          this.#requireNoSecretDocument(tab, "Page evaluation");
          markScripted();
        },
        expression,
        awaitPromise,
        timeoutMs,
        undefinedAsNull,
        maxBytes,
      )
      .pipe(Effect.ensuring(Effect.sync(markScripted)));
  });
  #tabHasFocus(): boolean {
    const focusedContents = webContents.getFocusedWebContents();
    return focusedContents !== null && [...this.#tabs.values()].some((tab) => tab.contents === focusedContents);
  }
  #focusedContentsOutsideTabs(): WebContents | null {
    const focusedContents = webContents.getFocusedWebContents();
    return focusedContents && ![...this.#tabs.values()].some((candidate) => candidate.contents === focusedContents)
      ? focusedContents
      : null;
  }
  #userBrowsingAgent(tab: n3.BrowserHostTab): string | null {
    const agentId = tab.ownerAgentId;
    if (agentId === null || tab.secret || tab.privateSession || tab.contents.isDestroyed()) return null;
    if (!this.#tabHeldOrTakeover(tab.id)) return null;
    return this.#userBrowsing?.enabled() ? agentId : null;
  }
  #recordUserStep(tab: n3.BrowserHostTab, step: BrowserTeachStep): void {
    if (this.#recordTeachStep(tab, step)) return;
    const agentId = this.#userBrowsingAgent(tab);
    if (agentId !== null) this.#userBrowsing?.record(agentId, step);
  }
  #bindUserBrowsing(tab: n3.BrowserHostTab): void {
    const contents = tab.contents;
    const records = () => this.#teachRecordings.has(tab.id) || this.#userBrowsingAgent(tab) !== null;
    const recordPage = () => {
      const recordsActive = records();
      const place = recordsActive ? stepPlace(tab.engine.scrubText(contents.getURL())) : null;
      const nativePage = browserHostOps.recordPageDecisionNative({ recordsActive, placePresent: place !== null });
      if (nativePage.code === "skip") return;
      if (!place) return;
      const title = stepText(tab.engine.scrubText(contents.getTitle()));
      this.#recordUserStep(tab, { kind: "page", ...place, ...(title ? { title } : {}) });
    };
    contents.on("did-finish-load", recordPage);
    contents.on("page-title-updated", recordPage);
    contents.on("did-navigate-in-page", (_event, _url, isMainFrame) => {
      if (isMainFrame) recordPage();
    });
    let press: { x: number; y: number; inPage: boolean } | null = null;
    contents.on("before-mouse-event", (_event, input) => {
      const recordsActive = records();
      const place =
        input.type === "mouseDown" && recordsActive ? stepPlace(tab.engine.scrubText(contents.getURL())) : null;
      const nativeMouse = browserHostOps.mousePressDecisionNative({
          isMouseDown: input.type === "mouseDown",
          recordsActive,
          placePresent: place !== null,
        });
      if (nativeMouse.code === "skip") return;
      if (!place) return;
      const zoom = contents.getZoomFactor() || 1;
      const viewed = tab.engine.viewPress();
      const current = viewed ? { ...viewed, inPage: true } : { x: input.x / zoom, y: input.y / zoom, inPage: false };
      press = current;
      setImmediate(() => {
        if (press === current) press = null;
        this.#recordClick(tab, place, current);
      });
    });
    contents.on("input-event", (_event, input) => {
      if (input.type === "mouseDown" && press) press.inPage = true;
    });
  }
  #recordClick(
    tab: n3.BrowserHostTab,
    place: { host: string; path: string },
    press: { x: number; y: number; inPage: boolean },
  ): void {
    if (tab.closing || tab.contents.isDestroyed()) return;
    const record = Effect.map(tab.engine.clickTargetAt(press.x, press.y, press.inPage), (target) => {
      if (target)
        this.#recordUserStep(tab, {
          kind: "click",
          ...place,
          ...target,
          ...(target.name === undefined ? {} : { name: tab.engine.scrubText(target.name) }),
        });
    });
    Effect.runFork(record.pipe(Effect.forkIn(tab.scope, { startImmediately: true })));
  }
  #noteSiteVisit(tab: n3.BrowserHostTab, url: string): void {
    const nativeVisit = browserHostOps.siteVisitDecisionNative({
        noListeners: this.#siteVisitListeners.size === 0,
        url,
        visitedHost: tab.visitedHost ?? null,
      });
    if (nativeVisit.proceed !== true) return;
    if (typeof nativeVisit.hostname !== "string" || !nativeVisit.hostname) return;
    const hostname = nativeVisit.hostname;
    tab.visitedHost = hostname;
    const driven = drivenByAgent(this.#controls.state(), tab);
    const visit: BrowserSiteVisit = {
      tabId: tab.id,
      hostname,
      actor: driven ? "agent" : "user",
      agentId: driven ? tab.ownerAgentId : null,
    };
    for (const listener of this.#siteVisitListeners)
      try {
        listener(visit);
      } catch {}
  }
  #emitChanged(): void {
    const tabs = this.listTabs();
    for (const listener of this.#listeners) listener(tabs, this.#activeTabId);
  }
  #emitPageChange(): void {
    if (this.#destroying) return;
    if (this.#pageChangeTimer) {
      this.#pageChangePending = true;
      return;
    }
    this.#emitChanged();
    this.#pageChangeTimer = setTimeout(() => this.#endPageChangeWindow(), PAGE_CHANGE_INTERVAL_MS);
    this.#pageChangeTimer.unref();
  }
  #endPageChangeWindow(): void {
    this.#pageChangeTimer = null;
    if (!this.#pageChangePending) return;
    this.#pageChangePending = false;
    this.#emitPageChange();
  }
  #stopPageChanges(): void {
    if (this.#pageChangeTimer) clearTimeout(this.#pageChangeTimer);
    this.#pageChangeTimer = null;
    this.#pageChangePending = false;
  }
  #schedulePersist(): void {
    if (this.#destroying) return;
    void runCauseEffect(
      Effect.forkIn(
        this.#persistState().pipe(
          Effect.catch((error) =>
            Effect.sync(() => {
              logger.error("Unable to persist browser tabs:", toLogValue(error.cause));
            }),
          ),
        ),
        this.#scope,
        { startImmediately: true, uninterruptible: true },
      ),
    );
  }
  readonly #persistState = Effect.fn("BrowserHost.persistState")(function* (this: BrowserHost) {
    const saved = [...this.#tabs.values()].filter(
      (tab) => !tab.closing && !tab.contents.isDestroyed() && !tab.privateSession,
    );
    const state: n11.StoredBrowserStateV2 = {
      version: 2,
      activeTabId: saved.some((tab) => tab.id === this.#activeTabId) ? this.#activeTabId : (saved[0]?.id ?? null),
      tabs: saved.map((tab) => ({
        id: tab.id,
        url: tab.secret?.origin ?? n11.persistentBrowserUrl(n3.currentTabUrl(tab), { popup: tab.popup }),
        ownerThreadId: tab.ownerThreadId,
        ownerAgentId: tab.ownerAgentId,
        environment: tab.environment,
        ...n11.storedSessionFields(tab.tabSession),
        ...(tab.sharedThreadIds?.size ? { sharedThreadIds: [...tab.sharedThreadIds] } : {}),
      })),
    };
    yield* this.#persistLock.withPermit(
      writeJsonFileAtomically(this.#stateWritePath, state).pipe(
        Effect.mapError((error) => browserFailure(error.cause)),
      ),
    );
  });
}
const currentPreviewPage = (tab: n3.BrowserHostTab): n3.BrowserPreviewPage => ({
  url: n3.currentTabUrl(tab),
  document: tab.documents,
  generation: tab.captureGeneration,
});
function showsCurrentPage(tab: n3.BrowserHostTab, page: n3.BrowserPreviewPage): boolean {
  const current = currentPreviewPage(tab);
  return page.url === current.url && page.document === current.document && page.generation === current.generation;
}
const CRASH_RELOAD_TIMEOUT_MS = 30_000;
const SILENT_PAGE_EXIT_WAIT_MS = 5_000;
const VIEW_START_CHECK_MS = 3_000;
const reloadCrashedPage = Effect.fn("BrowserHost.reloadCrashedPage")(function* (tab: n3.BrowserHostTab) {
  const url = n3.currentTabUrl(tab);
  yield* browserCall(() => tab.contents.loadURL(url && url !== "about:blank" ? url : tab.requestedUrl)).pipe(
    Effect.timeoutOption(CRASH_RELOAD_TIMEOUT_MS),
    Effect.ignore,
  );
  yield* tab.engine.setEnvironment(tab.environment);
});
const loadSavedPage = Effect.fn("BrowserHost.loadSavedPage")(function* (tab: n3.BrowserHostTab) {
  yield* browserCall(() => tab.contents.loadURL("about:blank"));
  yield* tab.engine.setEnvironment(tab.environment);
  yield* tab.engine.navigate(tab.requestedUrl);
  yield* browserSync(() => tab.contents.navigationHistory.clear());
});
const savedPreview = (tab: n3.BrowserHostTab): BrowserPreview | null =>
  tab.preview && showsCurrentPage(tab, tab.preview) ? tab.preview.frame : null;
function validateBounds({ x, y, width, height }: BrowserBounds): BrowserBounds {
  const { browserCoordinate: coordLimit, browserDimension: dimLimit } = INPUT_LIMITS;
  const checked = browserHostOps.validateBounds({ x, y, width, height, coordLimit, dimLimit });
  if (!checked.valid) throw new Error("Invalid browser bounds.");
  return checked.bounds;
}
function approximateSite(origin: string): string {
  const hostname = new URL(origin).hostname;
  return browserHostOps.approximateSiteNative(hostname, isIP(hostname.replace(/^\[|\]$/gu, "")) !== 0);
}
function diagnosticUrlField(value: string): { url?: string } {
  const url = n6.diagnosticUrl(value);
  return url === undefined ? {} : { url };
}
function boundedCaptureDataUrl(image: NativeImage): string {
  const size = image.getSize();
  const layout = hostPlan("captureLayoutPlan", { width: size.width, height: size.height });
  if (layout.empty) throw new Error(hostText("snapshotImageEmpty"));
  const fitted = layout.needsResize
    ? image.resize({ width: layout.fittedWidth, height: layout.fittedHeight, quality: "good" })
    : image;
  const fittedSize = fitted.getSize();
  if (fittedSize.width < layout.minSide || fittedSize.height < layout.minSide) return paddedCaptureDataUrl(fitted);
  return fitted.toDataURL();
}
function paddedCaptureDataUrl(image: NativeImage): string {
  const encoded = image.toDataURL();
  const source = nativeImage.createFromDataURL(encoded);
  const size = source.getSize();
  const layout = hostPlan("captureLayoutPlan", { width: size.width, height: size.height });
  if (layout.padUnchanged) return encoded;
  const width = layout.padWidth;
  const height = layout.padHeight;
  const pixels = source.toBitmap();
  const padded = Buffer.alloc(width * height * 4);
  padded.fill(pixels.subarray(0, 4));
  for (let row = 0; row < size.height; row++)
    pixels.copy(padded, row * width * 4, row * size.width * 4, (row + 1) * size.width * 4);
  return nativeImage.createFromBitmap(padded, { width, height }).toDataURL();
}
const signInEnded = (protection: NonNullable<n3.BrowserHostTab["secret"]>): boolean =>
  browserHostOps.signInEndedNative(protection.submitted, protection.running);
const reloadWithGet = (tab: n3.BrowserHostTab): Effect.Effect<void, BrowserOperationError> =>
  n5.navigateAndWait(tab.contents, () => tab.contents.loadURL(n3.currentTabUrl(tab), n6.browserLoadOptions()));
function untilStopped(
  tab: n3.BrowserHostTab,
  load: Effect.Effect<void, BrowserOperationError>,
): Effect.Effect<void, BrowserOperationError> {
  const generation = tab.loadGeneration;
  return load.pipe(Effect.catch((failure) => (tab.loadGeneration === generation ? Effect.fail(failure) : Effect.void)));
}
function navigateHistory(contents: WebContents, direction: BrowserNavigationDirection): boolean {
  const offset: -1 | 1 = browserHostOps.navigateHistoryOffsetNative(direction) === -1 ? -1 : 1;
  if (!n3.hasHistoryEntry(contents, offset)) return false;
  contents.navigationHistory.goToOffset(offset);
  return true;
}
const textResult = (value: unknown): DynamicToolResult => ({
  success: true,
  contentItems: [{ type: "inputText", text: JSON.stringify(value) }],
});
function valueTextResult(value: BrowserJsonValue): DynamicToolResult {
  const text = JSON.stringify(value);
  let shown = text;
  if (isString(value)) {
    const cut = n15.cutStringValue(value);
    if (cut) shown = `${JSON.stringify(cut.text)}\n${cut.note}`;
  } else {
    const cut = n15.cutModelText(text, n15.BROWSER_VALUE_TEXT_LIMIT, n15.BROWSER_VALUE_MORE);
    if (cut) shown = `${cut.text}\n${cut.note}`;
  }
  return { success: true, contentItems: [{ type: "inputText", text: shown }] };
}
function snapshotTextResult(
  deliver: SnapshotDeliver,
  value: SnapshotToolPayload,
): Effect.Effect<DynamicToolResult, never> {
  return Effect.gen(function* () {
    return { success: true, contentItems: [{ type: "inputText" as const, text: yield* snapshotJson(deliver, value) }] };
  });
}
function snapshotJson(deliver: SnapshotDeliver, value: SnapshotToolPayload): Effect.Effect<string, never> {
  if ("snapshot" in value)
    return Effect.gen(function* () {
      return JSON.stringify({ ...value, snapshot: yield* deliveredSnapshot(deliver, value.snapshot) });
    });
  if ("elements" in value) return Effect.map(deliver(value), (payload) => JSON.stringify(payload));
  return Effect.succeed(JSON.stringify(value));
}
const deliveredSnapshot = (
  deliver: SnapshotDeliver,
  snapshot: BrowserSnapshot | ClosedTabResult | n12.DialogTabResult | null | undefined,
): Effect.Effect<
  BrowserSnapshot | ClosedTabResult | n12.DialogTabResult | DeliveredSnapshotPayload | null | undefined,
  never
> => (snapshot && "elements" in snapshot ? deliver(snapshot) : Effect.succeed(snapshot));
function safeDecode(value: string): string {
  return browserHostOps.safeDecodeNative(value);
}
