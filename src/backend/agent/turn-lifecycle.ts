import {
  agentProviderName as ah,
  KEY_ONLY_PROVIDERS as aJ,
  type AgentProviderId as eF,
} from "@openbot/contracts/agent-providers";
import { INPUT_LIMITS as ba } from "@openbot/contracts/input-limits";
import * as aU from "@openbot/contracts/ipc";
import { isDynamicRecord as ac, isString as af, type DynamicRecord as ew } from "@openbot/contracts/runtime-values";
import { sourceText as ab } from "@openbot/i18n/source";
import { createOpenBotLogger as aF, redactText as aq } from "@openbot/logging";
import { classifyFailure as ap, isCauseCode as aQ, type CauseCode as fW } from "@openbot/telemetry";
import { classifyUserError as aM, userErrorMessage as av } from "@openbot/user-errors";
import {
  Effect as aa,
  Deferred as aI,
  Cause as bc,
  Scope as bh,
  Schema as bk,
  Schedule as bl,
  Result as bn,
  Exit as bs,
} from "effect";
import type { AgentClient as fF } from "../agent-client";
import type { AgentStore as fT } from "../agent-store";
import { newAssistantMessage as ak, normalizeCompletionStatus as am } from "../conversation-snapshots";
import { reportOriginalFailure as aj, causeHelpers as bb } from "../effect-boundary";
import * as bq from "../mailbox-store";
import type { ModelTextMask as fv } from "../mcp-redaction";
import { requireNative as ad } from "../native-request";
import { perfCount as bi } from "../perf-probe-hooks";
import * as ao from "../protocol";
import { providerInitialState as aA } from "../provider-catalog";
import * as ag from "./routine-quiet-runs";
import { bridgeValue as ai, type BridgeValue as fG } from "../rust-backend";
import { rustLogic } from "../rust-logic";
import type { TurnEndNotice, TurnRulesContract } from "../turns-rust-contract";
import { agentTerms as aG, agentPromptLines as aR } from "./agent-catalog";
import type { AgentMemories as fw } from "./agent-memories";
import { answerFilePaths as aV } from "./answer-file-paths";
import type { AttentionRegistry as e4, CodexSubagentParent as eY } from "./attention-registry";
import { compactsOnRequest as aN, type ContextCompaction as e5 } from "./context-compaction";
import type { ConversationRuntime as eZ } from "./conversation-runtime";
import type { DeltaBuffer as fH } from "./delta-buffer";
import { openBotStopNote as ay, type StopNote as eG, type OpenBotStop as eR } from "./developer-instructions";
import type { FailureContext as fk, FailureSignal as fx } from "./failure-signal";
import * as bp from "./finish-check";
import { readCapturedSteps as aO } from "./handoff-tool-steps";
import type { ImageGenRuntime as ff } from "./image-gen-runtime";
import { markIncompleteMediaGeneration as al } from "./image-generation";
import {
  instructionsChangeMessage as au,
  writesInstructionFile as az,
  type InstructionsChanges as e_,
} from "./instructions-changes";
import type { MailboxSync as fI } from "./mailbox-sync";
import { memoryChangesMessage as aB } from "./memory-changes-message";
import * as br from "./plan-continuation";
import { planFromNotification as aC, PLAN_UPDATED_METHOD as aH } from "./plan-updates";
import { codexAppNeedsAutoReview as ax } from "./prompts";
import * as bt from "./provider-diagnostics";
import type { ProviderRuntime as fg } from "./provider-runtime";
import { ReplyMask as bj, type FinishedReply as fy } from "./reply-mask";
import * as bm from "./routine-quiet-runs";
import { skillLoadTokens as aW, skillLoads as be, type SkillLoad as fX } from "./skill-loads";
import * as bo from "./subagent-updates";
import {
  ThreadFileHistory as aP,
  shellWorkFolders as aS,
  fileChangePaths as aX,
  shellReadPaths as aY,
} from "./thread-file-history";
import * as aZ from "./thread-items";
import { threadParamsDecision } from "./thread-lifecycle-params-native";
import type { TurnMessageFields as eB } from "./turn-lifecycle-native-types";
import * as ae from "./turn-lifecycle-native";
import { turnStateDecision, TurnRuntime as bd } from "./turn-lifecycle-state-native";
import type {
  HeldProviderError as ei,
  BlockedBackups as eJ,
  HeldQuietAnswer as em,
  RunningTurn as eS,
  TurnLifecycleOptions as eW,
  HeldNoAnswerNotice as ez,
  AgentBrowserHost as fa,
  ImageLimitChat as fl,
  TurnTiming as fU,
  DeliveryStart as fz,
} from "./turn-lifecycle-types";
import { traceMessage as aL, TurnTraces as bf, type ToolOutcome as fJ } from "./turn-traces";
import { collectProviderUsage as aE } from "./usage-collection";
import { USAGE_LIMIT_METHOD as aK, type UsageLimitGate as fp } from "./usage-limit-gate";
import { codexSandboxMode as aT } from "./workspace-sandbox";

const bB = "Native operation is unavailable.",
  bC = "A finish check asked for a routine-only tool in a user's request, so the request ends.",
  bF = "heldQuietAnswers",
  bG = "agent_error",
  bH = "reportedFailures",
  bJ = "compactionFailures",
  bL = "completed",
  bP = "failoverTurns",
  bQ = "quietChannelTurns",
  bT = "delivery_turn_association_failed",
  bU = "completingTurns",
  bV = "itemTurns",
  bW = "error.provider.codexAccountSettingsUnreadable",
  bX = "failedTurns",
  bZ = "interrupted",
  ca = "turn_completion_failed",
  cd = "stoppedTaskDeliveries",
  ce = "noUpdateTurns",
  cg = "lastResults",
  cj = "observedCompactions",
  ck = "heldNoAnswerNotices",
  cl = "turnMessagingLogic.legacy",
  cq = "error.backend.providerModelAtCapacity",
  cs = "turnErrors",
  cx = "turnId",
  cA = "delivery_reconciliation_pending",
  cD = "openBotStops",
  cE = "skippedWelcomes",
  cF = "system",
  cG = "Usage data could not be saved.",
  cL = "turnPlanMarks",
  cM = "agent_warning",
  cO = "archivableRoutineSessions",
  fc = "limitedTurns",
  fP = "usage_collection_failed",
  gv = "turnLifecycleFlow.drop",
  jn = "turn.completed",
  jo = "turn-completed",
  jp = "quietStops",
  jr = "noUpdateSteps",
  jA = "quietRepeats",
  jX = "clearRetry",
  jY = "turnCauses",
  j9 = "turn/interrupt",
  kb = "warning",
  kc = "unknown",
  kg = "streaming",
  kj = "unreadReports",
  kn = "error",
  kr = "recovery",
  kt = "unreadSteers",
  kF = "agent",
  kG = "compaction",
  kK = "filePaths",
  kL = "status",
  kM = "failed",
  kO = "arguments",
  kT = "item";
type bu = string;
type bv = boolean;
type bw = null;
type bx = number;
type by = bq.DeliveryContext;
type bz = undefined;
type bA = TurnLifecycle;
type bD = aU.ConversationMessage;
type bE = aU.ConversationSnapshot;
type bI = aU.QueueDelivery;
type bK = TurnOperationFailed;
type bM = TurnLifecycleStatePayload;
type bN = br.FinishCheckMode;
type bO = bq.UsageLimitContinuation;
type bR = ao.AppServerNotification;
type bS = aU.ConversationSubagent;
type bY = bp.FinishCheckInput;
type cb = aU.ConversationPlan;

export type { AgentBrowserHost, BlockedBackups, DeliveryStart, TurnTiming } from "./turn-lifecycle-types";

const turnRules = rustLogic<TurnRulesContract>("turnRules");
const END_NOTICE_KEYS = {
  compaction: "status.agent.compactionContinues",
  providerExit: "status.agent.providerExitContinues",
  plan: "status.agent.planContinues",
  nextStep: "status.agent.nextStepContinues",
  planStopped: "status.agent.planStopped",
  limitReached: "status.agent.continuationLimitReached",
  stopped: "status.agent.turnStopped",
} as const satisfies Record<TurnEndNotice, bu>;
const eE = aF("turn-lifecycle"),
  hE = 3,
  hF = 64,
  gh: fW = "provider_unavailable",
  hG = 256,
  hH = 3,
  hI = 3,
  hJ = {
    "at-limit": "error.agent.backupModelsAtLimit",
    "workspace-only": "error.agent.backupModelsWorkspaceOnly",
  } as const satisfies Record<eJ, bu>,
  gt = 30_000,
  hK = 2 * 60_000,
  hL = 1_000,
  hM = 60 * 60 * 1_000;
export const FAILOVER_CAUSES: ReadonlySet<fW> = new Set(aG("failoverCauses"));
const hN = 10_000,
  gU = new FinalizationRegistry<bx>((a) => {
    try {
      ai({
        op: gv,
        instance: a,
      });
    } catch {
      return;
    }
  });
function gV(a: bA): bx {
  const b = ai({
    op: "turnLifecycleFlow.create",
  });
  if (!ac(b) || typeof b.instance !== "number") throw new Error(bB);
  gU.register(a, b.instance, a);
  return b.instance;
}
function hO(a: bA, b: bx): void {
  gU.unregister(a);
  try {
    ai({
      op: gv,
      instance: b,
    });
  } catch {
    return;
  }
}
const hP = new FinalizationRegistry<bx>((a) => {
  try {
    ai({
      op: "turnLifecycleState.drop",
      instance: a,
    });
  } catch {
    return;
  }
});
type TurnLifecycleStatePayload = {
  [key: bu]: unknown;
  instance?: bx;
  bucket?: bu;
  key?: bu;
  outer?: bu;
  inner?: bu;
  value?: unknown;
  limit?: bx;
  keys?: bu[];
  threadId?: bu;
  note?: eG & {
    agentId: bu;
  };
  expectedId?: bx;
  agentId?: bu;
};
function ey<T>(a: bu, b: bM): T {
  const c = JSON.parse(
    JSON.stringify({
      op: cl,
      m: "s",
      k: a,
      p: b,
    }),
  );
  if (!ac(c)) throw new Error(bB);
  return JSON.parse(JSON.stringify(ai(c)));
}
function hQ(a: bA): bx {
  const b = ai({
    op: "turnLifecycleState.create",
  });
  if (!ac(b) || typeof b.instance !== "number") throw new Error(bB);
  hP.register(a, b.instance);
  return b.instance;
}
function f6(a: bu, b: ew = {}): fG {
  return ai({
    op: cl,
    m: "t",
    k: a,
    p: b,
  });
}
function eX(a: bu, c: ew = {}): ew {
  const b = f6(a, c);
  if (!ac(b)) throw new Error(bB);
  return b;
}
function gu(a: bu, b: ew = {}): bv {
  return f6(a, b) === true;
}
function eO<T>(a: bu, c: ew = {}): T {
  const b = JSON.parse(
    JSON.stringify({
      op: cl,
      m: "w",
      k: a,
      p: c,
    }),
  );
  if (!ac(b)) throw new Error(bB);
  return JSON.parse(JSON.stringify(ai(b)));
}
function fK(a: unknown): bu[] {
  if (!Array.isArray(a) || !a.every(af)) return [];
  return a;
}
function gW(a: unknown): bx[] {
  if (!Array.isArray(a)) return [];
  const b: bx[] = [];
  for (const c of a) {
    if (typeof c === "number") b.push(c);
  }
  return b;
}
function ci(a: bx, b: bu): bv {
  const c = ai({
    op: "turnMessagingLogic.failoverClear",
    a: [a, b],
  });
  if (typeof c !== "boolean") throw new Error(bB);
  return c;
}
type Tp = {
  a: bv;
  b: bv;
  c: bv;
  d: bv;
  e: bv;
  f: bv;
  g: bv;
  h: bv;
  i: bv;
  j: bv;
  k: bv;
  l: bv;
  m: bv;
  n: bv;
  o: bv;
  p: bv;
  q: bv;
  r: bv;
  s: bv;
  t: bv;
  u: bv;
  v: bv;
  w: bv;
  x: bv;
  y: bv;
  z: bv;
  A: bu | bw;
  B: bu | bw;
  C: bu | bw;
  D: eF | bw;
  E: bu | bw;
  F: bu | bw;
  G: bu | bw;
  H: bu | bw;
  I: bu | bw;
  J: bu | bw;
  n1: bx | bw;
  n2: bx | bw;
  n3: bx | bw;
  n4: bx | bw;
  l1: bu[];
  l2: bu[];
  l3: bu[];
  r1: ew | bw;
  r2: ew | bw;
  r3: ew | bw;
  r4: ew | bw;
  e1: ei | bw;
  e2:
    | (ei & {
        loop?: true;
        stalled?: true;
        exited?: true;
      })
    | bw;
  i1: fl | bw;
  m1: br.TurnPlanMark | bw;
  t1:
    | {
        waitMs: bx | bw;
        firstOutputMs: bx | bw;
        durationMs: bx | bw;
      }
    | bw;
  q1: by[];
};
const hR: Tp = {
  a: false,
  b: false,
  c: false,
  d: false,
  e: false,
  f: false,
  g: false,
  h: false,
  i: false,
  j: false,
  k: false,
  l: false,
  m: false,
  n: false,
  o: false,
  p: false,
  q: false,
  r: false,
  s: false,
  t: false,
  u: false,
  v: false,
  w: false,
  x: false,
  y: false,
  z: false,
  A: null,
  B: null,
  C: null,
  D: null,
  E: null,
  F: null,
  G: null,
  H: null,
  I: null,
  J: null,
  n1: null,
  n2: null,
  n3: null,
  n4: null,
  l1: [],
  l2: [],
  l3: [],
  r1: null,
  r2: null,
  r3: null,
  r4: null,
  e1: null,
  e2: null,
  i1: null,
  m1: null,
  t1: null,
  q1: [],
};
function gX(a: bu, ...b: unknown[]): Tp {
  const c = JSON.parse(
    JSON.stringify({
      op: `turnMessagingLogic.${a}`,
      a: b,
    }),
  );
  if (!ac(c)) throw new Error(bB);
  return Object.assign(
    {
      ...hR,
    },
    JSON.parse(JSON.stringify(ai(c))),
  );
}
function hS(a: unknown): "quiet" | "shown" | "unanswered" | bw {
  if (a === "quiet" || a === "shown" || a === "unanswered") return a;
  return null;
}
function hT(a: unknown): "tool" | "reasoning" | "message" | bw {
  if (a === "tool" || a === "reasoning" || a === "message") return a;
  return null;
}
export function failedTurnImages(a: readonly by[]): bu[] {
  return eO<bu[]>("9", {
    $1O: a,
  });
}
function gY(a: eF, b: bu, c: bv): bu {
  const d = ah(a);
  return eO<bu>("c", {
    $1P: a,
    $2Z: c,
    $3D: {
      claudeDropped: ab("error.provider.claudeSafetyBlocked", {
        provider: d,
      }),
      claudeKept: ab("error.provider.claudeSafetyBlockedKept", {
        provider: d,
      }),
      codexDropped: ab("error.provider.codexSafetyBlocked", {
        provider: d,
        reason: b,
      }),
      codexKept: ab("error.provider.codexSafetyBlockedKept", {
        provider: d,
        reason: b,
      }),
    },
  });
}
export function isRefusedGeminiToken(a: bu | bz, b: bu): bv {
  return eO<bv>("1", {
    $f: a ?? null,
    $a: b,
  });
}
const hU: ReadonlySet<fW> = new Set(aG("continueCauses")),
  hV = 10,
  hX: ReadonlySet<fW> = new Set(aG("temporaryRequestCauses"));
function hY(a: unknown): bu | bz {
  const b = ao.getString(a, "link"); return threadParamsDecision<bu | bw>("accountLink", { link: b }) ?? undefined;
}
export interface TurnHooks {
  emitFailure?(failure: fx): void;
  emit(event: aU.AgentEvent): void;
  emitError(code: bu, error: unknown, agentId?: bu, context?: fk, link?: bu): void;
  emitRuntimeSnapshot(): void;
  scheduleDrain(agentId: bu): void;
  steerAgentMessage(recipientAgentId: bu, deliveryId: bu): aa.Effect<void>;
  dropRefusedSession(agentId: bu, externalThreadId: bu, failedTurnImages?: readonly bu[]): aa.Effect<void, bK>;
  listAgents(): aU.AgentSummary[];
  redactMcp(text: bu): bu;
  modelTextMask(): fv;
  checkFinish?(agentId: bu, input: bY): aa.Effect<bp.FinishCheckResult | bw>;
  awaitsChannelResult(agentId: bu, taskId: bu | bw): bv;
  routineRunEndedQuiet?(turnId: bu): void;
  emitToolUsage(usage: aZ.ToolUsageSignal): void;
  turnModel(agentId: bu, turnId: bu): bu | bw;
  mayFailOver(agentId: bu): bv;
  backupReadyAt(agentId: bu): bx | bw;
  blockedBackups(agentId: bu): eJ | bw;
  poolHasOtherAccount(agentId: bu): bv;
  poolMovesOffAccount(agentId: bu): bv;
  mayContinueOnBackup(agentId: bu): bv;
  requeueChannelDelivery(deliveryId: bu, continueWork?: bv): aa.Effect<bv>;
  keepChannelDelivery(deliveryId: bu): aa.Effect<bv>;
  quietRoutineDelivery(deliveryId: bu): bv;
  taskForThread(threadId: bu): bu | bw;
  inMessagingLane(agentId: bu, threadId: bu): bv;
  isRoutineThread(threadId: bu): bv;
  taskOpen(taskId: bu): bv;
  taskBackgroundLost(taskId: bu): void;
  taskReporting(taskId: bu): bv;
  taskFailed(taskId: bu, message: bu): void;
  conversationTurnEnded(agentId: bu, sideThreadId: bu | bw, counts: bv, memoryCommitted: bv): aa.Effect<void>;
  turnStopped(agentId: bu, taskId: bu | bw, turnId: bu): bv;
  hasOpenWait(agentId: bu, deliveryIds: readonly bu[]): bv;
  closeRoutineSession(externalThreadId: bu, archive?: bv): aa.Effect<void>;
  routineAnswered(agentId: bu, deliveryId: bu, answer: bu): aa.Effect<void>;
  attachAnswerFiles(agentId: bu, snapshot: bE, answer: bE["messages"][bx], paths: bu[]): aa.Effect<void>;
}
const gw = 64;
export function isStreamingDelta(a: bu): bv {
  return eO<bv>("a", {
    $U: a,
  });
}
function hZ(a: readonly by[], b: bu): bu[] {
  const c = new Set<bu>();
  for (const { planContinuation: d } of a) {
    for (const e of d?.turnIds ?? []) if (e !== b) c.add(e);
  }
  return [...c];
}

export class TurnLifecycle {
  readonly #a: fT;
  readonly #b: bq.MailboxStore;
  readonly #c: fI;
  readonly #d: eZ;
  readonly #e: fg;
  readonly #f: fw;
  readonly #g: e_;
  readonly #h: e4;
  readonly #i: fa;
  readonly #j: e5;
  readonly #k: ff;
  readonly #l: fH;
  readonly #m: fp;
  readonly #n: br.PlanContinuation;
  readonly #o: TurnHooks;
  readonly fileHistory = new aP();
  readonly #p = new bd();
  #q: bx;
  readonly #r = hQ(this);
  readonly #s = new WeakMap<eG, bx>();
  readonly #t = new bf();
  readonly #u = new bj(() => this.#o.modelTextMask());
  #v = bh.makeUnsafe();
  readonly #w = new Map<bu, aI.Deferred<void, bK>>();
  readonly #x = new Map<bu, eS>();
  readonly #y = new Map<bu, NodeJS.Timeout>();
  readonly #z = new Map<bu, NodeJS.Timeout>();
  readonly #A = new Map<
    bu,
    {
      turnId: bu;
      client: fF;
    }
  >();
  readonly #B = new Map<
    bu,
    {
      agentId: bu;
      client: fF;
      since: bx;
    }
  >();
  constructor(a: eW) {
    this.#a = a.store;
    this.#b = a.mailbox;
    this.#c = a.mailboxSync;
    this.#d = a.conversation;
    this.#e = a.providers;
    this.#f = a.memories;
    this.#g = a.instructions;
    this.#h = a.attention;
    this.#i = a.browser;
    this.#j = a.compaction;
    this.#k = a.images;
    this.#l = a.deltas;
    this.#m = a.usageLimits;
    this.#n = a.planContinuation;
    this.#o = a.hooks;
    this.#q = gV(this);
    this.#b.useTaskRunsInProvider((b, c) => this.#C(b, c));
  }
  #D(a: bu, b: ew = {}): fG {
    return f6(a, {
      $0: this.#q,
      ...b,
    });
  }
  #E(a: bu, b: ew = {}): bv {
    return this.#D(a, b) === true;
  }
  #F(a: bu, c: ew = {}): ew {
    const b = this.#D(a, c);
    if (!ac(b)) throw new Error(bB);
    return b;
  }
  #G<T>(a: bu, b: bu): T | bz {
    const c = ey<T | bw>("p", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
    return c ?? undefined;
  }
  #H(a: bu, b: bu): bv {
    return ey<bv>("q", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #I(a: bu, b: bu, c: bM["value"]): void {
    ey<bw>("r", {
      $0: this.#r,
      $2: a,
      $k: b,
      $7: c,
    });
  }
  #J(a: bu, b: bu, c: bM["value"]): void {
    ey<bw>("b", {
      $0: this.#r,
      $2: a,
      $k: b,
      $7: c,
      $2A: gw,
    });
  }
  #K(a: bu, b: bu): bv {
    return ey<bv>("k", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #L<T>(
    a: bu,
    b: bu,
  ): {
    found: bv;
    value: T | bw;
  } {
    return ey<{
      found: bv;
      value: T | bw;
    }>("n", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #M<T>(a: bu): [bu, T][] {
    return ey<[bu, T][]>("j", {
      $0: this.#r,
      $2: a,
    });
  }
  #N(a: bu): bu[] {
    return ey<bu[]>("o", {
      $0: this.#r,
      $2: a,
    });
  }
  #O(a: bu, b: bu[]): void {
    if (b.length === 0) return;
    ey<bw>("c", {
      $0: this.#r,
      $2: a,
      $3m: b,
    });
  }
  #P(a: bu, b: bu): void {
    ey<bx>("6", {
      $0: this.#r,
      $2: a,
      $7: b,
    });
  }
  #Q(a: bu, b: bu): bv {
    return ey<bv>("s", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #R(a: bu, b: bu): bv {
    return ey<bv>("t", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #S(a: bu, b: bu): bv {
    return ey<bv>("l", {
      $0: this.#r,
      $2: a,
      $k: b,
    });
  }
  #T<T>(a: bu, b: bu, c: bu): T | bz {
    return (
      ey<T | bw>("d", {
        $0: this.#r,
        $2: a,
        $g: b,
        $02: c,
      }) ?? undefined
    );
  }
  #U(a: bu, b: bu, c: bu): bv {
    return ey<bv>("e", {
      $0: this.#r,
      $2: a,
      $g: b,
      $02: c,
    });
  }
  #V(a: bu, b: bu, c: bu, d: bM["value"]): void {
    ey<bw>("f", {
      $0: this.#r,
      $2: a,
      $g: b,
      $02: c,
      $7: d,
    });
  }
  #W(a: bu, b: bu, c: bu): void {
    ey<bv>("7", {
      $0: this.#r,
      $2: a,
      $g: b,
      $02: c,
    });
  }
  #X(a: bu, b: bu): void {
    ey<bv>("1", {
      $0: this.#r,
      $2: a,
      $g: b,
    });
  }
  #Y<T>(a: bu, b: bu): Map<bu, T> | bz {
    const c = ey<[bu, T][] | bw>("4", {
      $0: this.#r,
      $2: a,
      $g: b,
    });
    return c === null ? undefined : new Map(c);
  }
  #Z<T>(a: bu, b: bu): T[] {
    return ey<T[]>("8", {
      $0: this.#r,
      $2: a,
      $g: b,
    });
  }
  #_(a: bu, b: bu, c: bu[]): void {
    if (c.length === 0) return;
    ey<bw>("3", {
      $0: this.#r,
      $2: a,
      $g: b,
      $3m: c,
    });
  }
  #$(a: bu, b: bu, c: bu): void {
    ey<bw>("g", {
      $0: this.#r,
      $2: a,
      $g: b,
      $02: c,
    });
  }
  #a_(a: bu, b: bu): void {
    ey<bv>("2", {
      $0: this.#r,
      $2: a,
      $g: b,
    });
  }
  failedTurns(): ReadonlyMap<bu, bu> {
    return new Map(this.#M<bu>(bX));
  }
  subagentTurns(a: ReadonlySet<bu>): Array<{
    agentId: bu;
    turnId: bu;
  }> {
    return this.#p.latest(a);
  }
  backgroundWork(a: ReadonlySet<bu>): Array<{
    agentId: bu;
    taskId: bu | bw;
    since: bx;
  }> {
    const b: Array<{
      agentId: bu;
      taskId: bu | bw;
      since: bx;
    }> = [];
    for (const [c, { agentId: d, since: e }] of this.#B) {
      if (!a.has(d)) continue;
      const f = this.#a$(d, c),
        g = !this.#d.isRoutineSession(c) && this.#d.publicThreadId(d, c) === this.#a.get(d)?.threadId;
      if (f !== null || g)
        b.push({
          agentId: d,
          taskId: f,
          since: e,
        });
    }
    return b.slice(-ba.agents);
  }
  forgetAgent(m: bu): void {
    this.fileHistory.forgetAgent(m);
    this.#K(bX, m);
    const a = ey<
        [
          bu,
          eG & {
            agentId: bu;
          },
        ][]
      >("9", {
        $0: this.#r,
      }),
      b = this.#M<{
        agentId: bu;
        threadId: bu;
      }>(cd),
      c = ae.operations.forgetAgentPlanNative({
          agentId: m,
          subagentTurnIds: [],
          waitingThreads: [...this.#B.entries()].map(([d, e]) => ({
            threadId: d,
            agentId: e.agentId,
          })),
          lastResultsKeys: this.#N(cg),
          imageLimitedKeys: [],
          codexChildren: [],
          stopNotes: a.map(([f, g]) => ({
            threadId: f,
            agentId: g.agentId,
          })),
          stoppedTaskDeliveries: b.map(([h, i]) => ({
            deliveryId: h,
            agentId: i.agentId,
          })),
        });
    this.#p.send({
      action: "forgetAgent",
      agentId: m,
    });
    for (const j of fK(c.waitingThreadIds)) this.#B.delete(j);
    this.#D("8", {
      $5: m,
    });
    this.#O(cg, fK(c.lastResultKeys));
    for (const k of fK(
      this.#D("9", {
        $5: m,
      }),
    ))
      this.#D("a", {
        $k: k,
      });
    for (const l of fK(c.stopNoteThreadIds))
      ey<bv>("a", {
        $0: this.#r,
        $6: l,
      });
    this.#O(cd, fK(c.stoppedDeliveryIds));
  }
  takeStoppedTaskThreads(a: bu, b: (deliveryId: bu) => bv): bu[] {
    const c = new Set<bu>(),
      d = ey<[bu, bu][]>("0", {
        $0: this.#r,
        $5: a,
      });
    for (const [e, f] of d) {
      if (b(e)) c.add(f);
    }
    return [...c];
  }
  markAgentStop(a: bu): void {
    this.#I(cD, a, kF);
  }
  forgetOpenBotStop(a: bu): void {
    this.#K(cD, a);
  }
  skipWelcomeReply(a: bu): void {
    if (!this.hasEnded(a) && !this.#Q(bU, a)) this.#R(cE, a);
  }
  keepWelcomeReply(a: bu): void {
    this.#S(cE, a);
  }
  #a0(a: bD[], b: bu): bu[] {
    const c = eO<bu[]>("3", {
        $h: this.#r,
        $16: this.#q,
        $i: b,
        $F: a.map(({ id: e, author: f, turnId: g }) => ({
          id: e,
          author: f,
          turnId: g ?? null,
        })),
      }),
      d = new Set(c);
    for (let h = a.length - 1; h >= 0; h--) {
      const i = a[h];
      if (i && d.has(i.id)) a.splice(h, 1);
    }
    return c;
  }
  gaveUpRetries(a: bu): bx | bz {
    return this.#p.send<{ attempts: bx | bw }>({ action: "exhausted", turnId: a, }).attempts ?? undefined;
  }
  #a1(a: bu, b: bx): void {
    this.#p.send({
      action: "giveUp",
      turnId: a,
      attempts: b,
      limit: hF,
    });
  }
  stopNote(a: bu): eG | bz {
    const b = ey<
        [
          bu,
          eG & {
            agentId: bu;
          },
        ][]
      >("9", {
        $0: this.#r,
      }),
      c = turnStateDecision<eG | bw>("stopNote", {
        entries: b,
        threadId: a,
      }),
      d = ey<
        | {
            id: bx;
            note: eG & {
              agentId: bu;
            };
          }
        | bw
      >("h", {
        $0: this.#r,
        $6: a,
      });
    if (c) {
            if (d)
                this.#s.set(c, d.id);
            return c;
        }
    if (!d) return undefined;
    this.#s.set(d.note, d.id);
    return d.note;
  }
  runsAgainAfterEmptyAnswer(a: bu): bv {
    return this.#E("3", {
      $n: a,
    });
  }
  clearStopNote(a: bu, b: eG | bz): void {
    const c = b === undefined ? undefined : this.#s.get(b),
      d = ey<
        | {
            id: bx;
            note: eG & {
              agentId: bu;
            };
          }
        | bw
      >("h", {
        $0: this.#r,
        $6: a,
      }); if (c !== undefined && d?.id === c)
      ey<bv>("5", {
        $0: this.#r,
        $6: a,
        $1Q: c,
      });
  }
  #a2(a: bu, b: bu, c: bu, d: bu): void {
    const e = this.#L<eR>(cD, c),
      f = e.found && e.value !== null ? e.value : undefined,
      { action: i } = turnStateDecision<{ action: bu }>("keepStopNote", {
            stop: f ?? null,
            turnStopped: this.#o.turnStopped(a, this.#a$(a, b), c),
            status: d,
            isRoutineSession: this.#d.isRoutineSession(b),
        });
        if (i === "delete") {
      ey<bv>("a", {
        $0: this.#r,
        $6: b,
      });
      return;
    }
    if (i === "set" && f !== undefined) {
      ey<bx>("i", {
        $0: this.#r,
        $6: b,
        $2B: {
          agentId: a,
          text: ay(f),
        },
      });
      }
  }
  deliveriesStarting(a: readonly bu[], b: fz): void {
    this.#p.send({
      action: "starting",
      ids: a,
      start: b,
      limit: gw,
    });
    this.#O(cd, [...a]);
  }
  takeTurnTiming(a: bu): fU | bw {
    return this.#p.takeTiming(a);
  }
  #a3(a: bu, b: Pick<eS, "threadId" | "startedAt" | "sentAt" | "start" | "firstOutputAt" | "compacted">): void {
    const { start: c } = b,
      d = this.#j.contextUsage(b.threadId);
    this.#p.send({
      action: "keepTiming",
      turnId: a,
      limit: gw,
      timing: {
        contextTokens: d?.contextTokens ?? null,
        contextWindowTokens: d?.contextWindowTokens ?? null,
        compacted: b.compacted,
        pickedAt: c === null ? null : c.pickedAt,
        sentAt: b.sentAt,
        startedAt: b.startedAt,
        providerStartMs: c?.providerStartMs ?? null,
        firstOutputAt: b.firstOutputAt,
      },
    });
  }
  turnStartedAt(a: bu): bx | bw {
    return this.#x.get(a)?.startedAt ?? null;
  }
  turnSession(a: bu): bu | bz {
    return this.#x.get(a)?.threadId;
  }
  startedTask(a: bu): void {
    if (this.#x.has(a)) this.#R("taskStartTurns", a);
  }
  earliestRunningTurnStartedAt(): bx | bw {
    return turnStateDecision("earliestStarted", {
            startedAts: [...this.#x.values()].map((c) => c.startedAt),
        });
  }
  lastEventAt(a: bu): bx | bw {
    const b = this.#D("b", {
      $5: a,
    });
    return typeof b === "number" ? b : null;
  }
  trackItem(a: bu, b: bu): void {
    this.#I(bV, a, b);
  }
  continuesAfterProviderExit(a: bu, b: bu, c: readonly bu[]): bv {
    const d = c.flatMap((e) => this.#b.getDelivery(e) ?? []);
    return d.length === c.length && this.#a4(a, null, b, d, undefined) === "allowed";
  }
  markFailedTurn(a: bu, b: bu): void {
    this.#I(bX, a, b);
    this.#o.emitRuntimeSnapshot();
  }
  acknowledgeFailedTurn(a: bu, b: bu): void {
    if (this.#G<bu>(bX, a) !== b) return;
    this.#K(bX, a);
    this.#o.emitRuntimeSnapshot();
  }
  readonly requeueFailedTurn = aa.fn("TurnLifecycle.requeueFailedTurn")(function* (this: bA, a: bu, b: bu | bw, c: bu) {
    const d = this.#b.failedDeliveriesOfTurn(a, c);
    if (d.length === 0) return false;
    for (const { delivery: f } of d) yield* this.#b.requeueFailed(f.id).pipe(ee);
    this.#p.send({
      action: "requeue",
      turnId: c,
    });
    this.acknowledgeFailedTurn(a, c);
    const e = this.#d.ensureSnapshot(a, b);
    for (const { delivery: g } of d) this.#c.syncDeliveryMessage(e, g.id);
    this.#d.emitConversation(e);
    this.#c.emitQueue(a);
    this.#o.scheduleDrain(a);
    return true;
  });
  readonly dispose = aa
    .fn("TurnLifecycle.dispose")(function* (this: bA) {
      yield* bh.close(this.#v, bs.void);
      this.#v = bh.makeUnsafe();
      this.#p.send({
        action: "dispose",
      });
      hO(this, this.#q);
      this.#q = gV(this);
      this.fileHistory.clear();
      ey<bw>("m", {
        $0: this.#r,
      });
      this.#w.clear();
      this.#x.clear();
      for (const a of this.#z.values()) clearTimeout(a);
      this.#z.clear();
      this.#A.clear();
      this.#B.clear();
      this.#t.clear();
      this.#u.clear();
      for (const b of this.#y.values()) clearTimeout(b);
      this.#y.clear();
    })
    .bind(this);
  readonly interruptTurnsOf = aa
    .fn("TurnLifecycle.interruptTurnsOf")(function* (
      this: bA,
      a: fF,
      v: {
        keepRecoverable?: bv;
      } = {},
    ) {
      const b: bu[] = [];
      for (const [d, e] of this.#A) {
        if (e.client === a) {
          this.#A.delete(d);
          b.push(d);
        }
      }
      const c = [...this.#B].filter(([, f]) => f.client === a);
      for (const [g, h] of c) this.#a5(g, h.agentId);
      if (c.length > 0) this.#o.emitRuntimeSnapshot();
      for (const [i, j] of this.#x) {
        if (j.client !== a) continue;
        this.#x.delete(i);
        this.#p.send({
          action: jX,
          turnId: i,
        });
        const k = this.#L<
            ei & {
              stalled?: true;
              loop?: true;
              exited?: true;
            }
          >(bJ, i),
          l = k.found ? (k.value ?? undefined) : undefined,
          m = this.#Q(jp, i) && !this.#H(cs, i);
        this.#a6(i);
        const n = eX("c", {
          $0o: Boolean(v.keepRecoverable),
          $o: this.#d.isRoutineSession(j.threadId),
          $E: this.#b
            .findDeliveriesByTurn(j.agentId, i)
            .some(({ delivery: o }) => o.status === "starting" || o.status === "running"),
          $2h: m,
          $d: this.#G<bu>(cj, j.threadId) === i,
        });
        if (n.recoverable === true) {
          this.#t.drop(i);
          this.#a7(this.#u.finishTurn(i));
          this.#a_(jr, i);
          this.#X(bF, i);
          this.#g.dropTurn(j.agentId, i);
          this.#i.endControl(this.#d.publicThreadId(j.agentId, j.threadId), i);
          const p = this.#L<ei>(bP, i),
            q = p.found ? (p.value ?? undefined) : undefined;
          if (q) this.#a8(j.agentId, j.threadId, q);
          else if (l) this.#a8(j.agentId, j.threadId, l);
          this.#a9(j.agentId, i);
          continue;
        }
        this.#h.clearForTurn(j.threadId, i, false);
        if (n.clearCompactionDeadline === true) {
          this.#K(cj, j.threadId);
          this.#b_(j.threadId);
        }
        this.#j.abandonCompaction(j.threadId);
        this.#a3(i, j);
        yield* this.#b$(j.agentId, j.threadId, i, n.terminal === "completed" ? bL : bZ, j).pipe(
          aa.catchCause((r) => aj(r, (s) => this.#o.emitError(ca, s, j.agentId))),
        );
      }
      for (const t of b) this.#b0(t, bZ);
    })
    .bind(this);
  hasEnded(a: bu): bv {
    return this.#p.value({
      action: "ended",
      turnId: a,
    });
  }
  forgetEnded(a: bu): void {
    this.#p.send({
      action: "reopen",
      turnId: a,
    });
  }
  isCompleting(a: bu): bv {
    return this.#Q(bU, a);
  }
  #b1(a: bu, b: bv): aa.Effect<void> {
    const c = this.#d.isRoutineSession(a);
    return this.#o.closeRoutineSession(a, b).pipe(
      aa.ensuring(
        aa.sync(() => {
          if (c) this.forgetBackgroundWork(a);
        }),
      ),
    );
  }
  forgetBackgroundWork(a: bu): void {
    if (this.#B.delete(a)) this.#o.emitRuntimeSnapshot();
  }
  forgetDeletedThreadWork(a: bu): void {
    if (
      this.#p.value({
        action: "forgetThread",
        threadId: a,
      })
    )
      this.#o.emitRuntimeSnapshot();
    this.forgetBackgroundWork(a);
  }
  endThreadWork(a: bu): void {
    const b = this.#d.agentForThread(a);
    if (b) this.#b2(b, a);
    this.forgetBackgroundWork(a);
  }
  #b2(a: bu, b: bu): void {
    const c = new Date().toISOString();
    for (const d of this.#p.ids({
      action: "threadTurns",
      agentId: a,
      threadId: b,
    })) {
      const e = `${d}:subagents`,
        f = this.#d.ensureSnapshot(a, b),
        g = f.messages.find((i) => i.id === e) ?? this.#a.database.readConversationMessages(a, f.threadId, [e])[0],
        h = structuredClone(g?.subagents);
      if (
        h &&
        bo.stopRunningSubagents(h, c, {
          background: true,
        })
      )
        this.#b3(a, b, d, h);
      else if (this.#b4(a, d, h)) this.#o.emitRuntimeSnapshot();
    }
  }
  #a$(a: bu, b: bu): bu | bw {
    const c = this.#d.publicThreadId(a, b);
    return this.#d.isTaskThread(c) ? this.#o.taskForThread(c) : null;
  }
  #b5(a: bu, b: bu | bw): bv {
    const c = [...this.#B].map(([d, e]) => ({
      agentId: e.agentId,
      publicThreadId: this.#d.publicThreadId(e.agentId, d),
    }));
    return eO<bv>("0", {
      $h: this.#r,
      $5: a,
      $1R: b,
      $30: c,
    });
  }
  #a5(a: bu, b: bu, e: fF | bw = null): void {
    this.#B.delete(a);
    const c = this.#a$(b, a);
    if (c !== null && this.#o.taskOpen(c)) this.#o.taskBackgroundLost(c);
    else if (c === null && e?.wakeAfterLostWork)
      aa.runFork(
        e.wakeAfterLostWork(a).pipe(
          aa.catchCause((d) =>
            aa.sync(() =>
              eE.warn("The agent got no turn after its provider process stopped its background work.", {
                provider: e.provider,
                error: bc.squash(d),
              }),
            ),
          ),
          aa.forkIn(this.#v, {
            startImmediately: true,
          }),
        ),
      );
  }
  #C(a: bu, b: bu): bv {
    const c = this.#o.taskOpen(b),
      d = c ? this.#o.taskReporting(b) : false,
      e = [
        ...[...this.#B].flatMap(([g, h]) => (h.agentId === a ? [g] : [])),
        ...[...this.#x.values()].flatMap((i) => (i.agentId === a ? [i.threadId] : [])),
      ]; return turnStateDecision("taskRuns", {
        taskOpen: c,
        taskReporting: d,
        threadTaskMatches: e.map((j) => this.#a$(a, j) === b),
      });
  }
  #b6(a: bu, b: bu): bu | bw {
    const c = this.#a$(a, b),
      d = this.#d.publicThreadId(a, b),
      e = this.#d.channelForThread(d); return turnStateDecision("laneFor", {
        taskId: c,
        channelLaneValue: e === null ? null : bq.channelLane(e),
        inMessagingLane: this.#o.inMessagingLane(a, d),
        messagingLane: bq.MESSAGING_LANE,
      });
  }
  #a4(a: bu, b: bu | bw, c: bu, d: readonly by[], e: bu | bz): bN {
    return turnStateDecision("planContinues", {
      deliveriesCount: d.length,
      limitPositive: this.#n.limit > 0,
      allEligible: d.every(
        ({ delivery: g, channelId: h }) =>
          h === undefined &&
          (g.sender.kind === "user" ||
            (g.sender.kind === "agent" && (g.sender.agentId === a || this.#b.answersRequestOf(a, g.messageId)))),
      ),
      mayContinue: this.#b7(a, b, c, d),
      waitsForUser: br.waitsForUser(e),
    });
  }
  #b8(a: bu, b: readonly by[]): by | bw {
    const c = b.map(({ delivery: f }) =>
        f.sender.kind === "agent" && f.sender.agentId !== a ? this.#b.userRequestOfReply(a, f.messageId) : null,
      ), d = turnStateDecision<bu | bw>("userRequestCommon", {
        originDeliveryIds: c.map((g) => g?.delivery.id ?? null),
      });
    return c.find((i) => i?.delivery.id === d) ?? null;
  }
  #b9(a: bu, b: bu, c: readonly by[]): bv {
    return turnStateDecision("answersUser", {
      outcome: b,
      firstSenderAgent: c[0]?.delivery.sender.kind === "agent",
      awaitsTeammate: this.#b.awaitsTeammate(a, null, null),
      hasUserRequest: this.#b8(a, c) !== null,
    });
  }
  #b7(a: bu, b: bu | bw, c: bu, d: readonly by[]): bv {
    return turnStateDecision("mayContinue", {
      turnStopped: this.#o.turnStopped(a, b, c),
      hasOpenWait: this.#o.hasOpenWait(
        a,
        d.map(({ delivery: f }) => f.id),
      ),
      hasAttention: this.#h.hasAttentionFor(a),
      laneQueuedCount: this.#b.laneQueuedIds(a, b).length,
    });
  }
  #cC(a: unknown): unknown {
    if (ac(a) && Object.keys(a).length === 1) {
      const b = a["@r"];
      if (typeof b === "string") return aq(this.#o.redactMcp(b));
    }
    if (Array.isArray(a)) return a.map((b) => this.#cC(b));
    if (ac(a)) return Object.fromEntries(Object.entries(a).map(([d, e]) => [d, this.#cC(e)]));
    return a;
  }
  #cQ(
    a: bu,
    b: bu | bw,
    c: bu,
    d: bE,
    e: readonly by[],
    f: readonly aU.ConversationTraceStep[],
    g: ReadonlyMap<bu, fJ>,
    h: cb | bw,
    i: bu,
    j: bx,
    k: readonly bu[],
    l: bv,
    m: by | bw,
  ): aa.Effect<bu | bw> {
    const n = this.#o.checkFinish;
    if (!n) return aa.succeed(null);
    const o = new Set([...hZ(e, c), c]),
      p = (m ? [m] : e).every(({ delivery: w }) => w.sender.kind === "user"),
      q = p && e.length > 0 && e.every(({ delivery: x }) => x.sender.kind === "user"),
      r = this.#cC(
        eO<ew>("2", {
          t: c,
          o: m,
          d: e,
          m: d.messages,
          s: f,
          oc: [...g].map(([y, z]) => ({
            id: y,
            tool: z?.tool ?? null,
            result: z?.result ?? null,
          })),
          p: h,
          a: i,
          g: k,
          c: j,
          aw: l,
          r: d.messages.flatMap((A) =>
            A.delivery && this.#b.getDelivery(A.delivery.id)?.delivery.sender.kind === "routine" ? [A.delivery.id] : [],
          ),
          cf: d.messages.map((B) => (B.turnId !== undefined && o.has(B.turnId) ? bp.completedFormLine(B) : null)),
          l: bp.FINISH_CHECK_CONTEXT_MESSAGES,
        }),
      ),
      s = eO<bY | bw>("b", {
        s: r,
      });
    if (s === null) return aa.succeed(null);
    const t = s,
      u = () => this.#n.waitsForCheck(a, b) && this.#b7(a, b, c, e),
      v = aa
        .sync(() => !u())
        .pipe(
          aa.repeat({
            until: (C) => C,
            schedule: bl.spaced(bp.FINISH_CHECK_ABORT_POLL),
          }),
          aa.as(null),
        );
    return aa
      .raceFirst(
        aa
          .suspend(() => n(a, t))
          .pipe(
            aa.timeoutOption(bp.FINISH_CHECK_DEADLINE_MS),
            aa.map((D) => (D._tag === "None" ? null : D.value)),
          ),
        v,
      )
      .pipe(
        aa.map((E) => {
          if (E === null) return null;
          const F = bp.finishCheckGap(E),
            G = turnStateDecision("finishResult", {
              resultPresent: true,
              mayContinue: u(),
              userTurn: q,
              gapText: F,
              gapIsRoutineOnlyTool: F !== null && bp.namesRoutineOnlyTool(F),
            }),
            H = ac(G) ? G : undefined,
            I = typeof H?.action === "string" ? H.action : undefined;
          if (I === "gap") return typeof H?.gap === "string" ? H.gap : F;
          if (I === "null") {
            if (H?.logRoutineOnly === true)
              eE.info(bC, {
                agentId: a,
                turnId: c,
              });
            return null;
          }
          if (!u()) return null;
          if (F === null || !q || !bp.namesRoutineOnlyTool(F)) return F;
          eE.info(bC, {
            agentId: a,
            turnId: c,
          });
          return null;
        }),
        aa.catchCause((J) =>
          aa.sync(() => {
            eE.warn("The finish check of a turn failed.", {
              error: bc.squash(J),
            });
            return null;
          }),
        ),
      );
  }
  #cR(a: bu, b: bu, c: bu, d: fF): void {
    this.#b_(b);
    const e = this.#j.runTimeoutMs,
      f = setTimeout(() => {
        this.#y.delete(b);
        const g = ae.operations.compactionDeadlineGuardNative.from(this.#G<bu>(cj, b) === c, this.#x.has(c));
        if (g.fire !== true) return;
        eE.warn("A provider compaction did not end; OpenBot stops its turn.", {
          provider: d.provider,
          runMs: e,
        });
        this.#cS(
          c,
          {
            causeCode: "timeout",
            provider: d.provider,
            model: this.#o.turnModel(a, c),
            turnId: c,
            severity: kn,
          },
          true,
          d,
        );
        this.#cT(d, b, c, kG);
      }, e);
    f.unref?.();
    this.#y.set(b, f);
  }
  #cU(a: bu, b: bu, c: fF): void {
    const { actions: d } = ad(ae.callNative<{ value: { actions: ({ newCount: bx; stopLoop: bv } | bw)[] } }>({ op: "handoffCounts",
        turns: [...this.#x.entries()].map(([g, h]) => ({
          turnId: g,
          threadMatches: h.threadId === b,
          clientMatches: h.client === c,
          isCompactionTurn: h.threadId === b && h.client === c ? this.#j.isCompactionTurn(b, g) : false,
          toolsSinceSize: h.toolsSinceCompaction.size,
          handoffCompactions: h.handoffCompactions,
        })),
        progressThreshold: hI,
        compactionLimit: hH, })).value;
        for (const [f, [i, j]] of [...this.#x].entries()) {
            const e = d[f];
            if (!e)
                continue;
            j.handoffCompactions = e.newCount;
            j.toolsSinceCompaction = new Set();
            if (!e.stopLoop)
                continue;
      this.#cV(
        a,
        b,
        i,
        c,
        ab("error.agent.compactionRepeatStopped", {
          provider: ah(c.provider),
        }),
      );
    }
  }
  #cW(a: bu, b: bu, c: bu, d: fF): bu {
    const e = this.#p.recovery({
        kind: "loop",
        agentId: a,
        turnId: c,
        chat: this.#d.publicThreadId(a, b),
        now: Date.now(),
        providerIsCodex: d.provider === "codex",
        agentIsCodex: this.#o.listAgents().find((g) => g.id === a)?.provider === "codex",
        isRoutineSession: this.#d.isRoutineSession(b),
        loopFailure:
          this.#G<
            ei & {
              stalled?: true;
              loop?: true;
              exited?: true;
            }
          >(bJ, c)?.loop === true,
      }),
      f = ah(d.provider);
    return e
      ? ab("error.agent.compactionLoopFreshSession", {
          provider: f,
        })
      : ab("error.agent.compactionLoopStopped", {
          provider: f,
        });
  }
  #cX(a: bu, b: bu): void {
    this.#p.send({
      action: kr,
      event: {
        kind: "restart",
        agentId: a,
        chat: b,
        now: Date.now(),
      },
    });
  }
  #cV(a: bu, b: bu, c: bu, d: fF, e: bu): void {
    this.#b_(b);
    if (this.#G<ei & { stalled?: true; loop?: true; exited?: true }>(bJ, c)?.loop) return;
    eE.warn("A provider compacted again and again; OpenBot stops its turn.", {
      provider: d.provider,
    });
    this.#cS(
      c,
      {
        causeCode: "context_too_long",
        provider: d.provider,
        model: this.#o.turnModel(a, c),
        turnId: c,
        severity: kn,
      },
      false,
      d,
      e,
    );
    this.#cT(d, b, c, kG);
  }
  #cT(a: fF, b: bu, c: bu, d: eR): void {
    this.#I(cD, c, d);
    aa.runFork(
      a
        .request(
          j9,
          {
            threadId: b,
            turnId: c,
          },
          ao.decodeRecordResponse,
        )
        .pipe(
          aa.tapError(() => aa.sync(() => this.forgetOpenBotStop(c))),
          aa.ignore,
        ),
    );
  }
  #b_(a: bu): void {
    const b = this.#y.get(a);
    if (b) clearTimeout(b);
    this.#y.delete(a);
  }
  #cS(
    a: bu,
    b: fk & {
      causeCode: fW;
    },
    i: bv,
    c: fF,
    d?: bu,
  ): void {
    const e = this.#G<
        ei & {
          stalled?: true;
          loop?: true;
          exited?: true;
        }
      >(bJ, a),
      f = eX("d", {
        $2C: Boolean(e?.loop),
        $1x: e?.stalled === true,
        $31: i,
        $1y: d !== undefined,
        $0R: c.modelAddressVariable ?? null,
        $f: c.provider,
      });
    if (f.ignore === true) return;
    const g = c.modelAddressVariable,
      h =
        f.key === "loop"
          ? (d ?? "")
          : f.key === "connectionLostAddress" && g
            ? ab("error.agent.compactionConnectionLostAddress", {
                provider: ah(c.provider),
                variable: g,
              })
            : ab("error.agent.compactionConnectionLost");
    this.#I(bJ, a, {
      message: h,
      context: b,
      ...(f.stopped === true
        ? {
            stalled: true as const,
          }
        : {}),
      ...(f.loop === true
        ? {
            loop: true as const,
          }
        : {}),
    });
    this.#I(cs, a, h);
    this.#I(jY, a, b.causeCode);
  }
  #a8(a: bu, b: bu, c: ei, e = false): void {
    const d = this.#a$(a, b);
    if (d === null && (!c.quiet || e)) {
      this.#o.emitError(bG, c.message, a, c.context, c.link);
      return;
    }
    this.#o.emitFailure?.({
      code: bG,
      agentId: a,
      ...c.context,
    });
    if (d !== null) this.#o.taskFailed(d, c.message);
  }
  #cY(a: bu, b: bu, c: ei): bv {
    return c.context.causeCode === "authentication" && !c.quiet && this.#a$(a, b) === null;
  }
  #cZ(a: bu, b: bu, c: bu, d: fF): bv {
    const e = this.#x.get(c),
      f = eX("e", {
        r: e !== undefined,
        bg: Boolean(e?.startedBackgroundWork && this.#B.has(b)),
        cp: Boolean(e?.compacted),
        te: this.#H(cs, c),
        fo: this.#H(bP, c),
        li: this.#H(fc, c),
        ct: this.#j.isCompactionTurn(b, c),
        ts: this.#o.turnStopped(a, this.#a$(a, b), c),
      });
    if (f.proceed !== true || e === undefined) return false;
    const g = this.#b.findDeliveriesByTurn(a, c);
    if (g.length === 0) {
      this.#c_(a, b, c, d, e);
      return false;
    }
    const h = eX("f", {
      d: g.map(({ delivery: t, planContinuation: u }) => ({
        p: u !== undefined,
        q: this.#c$(t),
      })),
      nu: this.#Q(ce, c),
      qr: this.#c0(a, b, g, true),
    });
    if (h.skip === true) return false;
    const i = this.#d.ensureSnapshot(a, this.#d.publicThreadId(a, b)),
      { messages: j } = i,
      k = j.some((v) => v.turnId === c && (v.id === `${c}:plan` || aU.isAgentAnswer(v)));
    if (k) return false;
    const l = this.#d.channelForThread(i.threadId) === null,
      m = g.every(({ channelId: w }) => w === undefined),
      n = this.#c1(i.threadId, g),
      o = ((l && m) || n) && this.#c2(j, c, e.narration),
      p = this.#Q(ce, c),
      q = eX("g", {
        d: g.map((x) => ({
          sender: x.delivery.sender,
          replyToMessageId: x.delivery.replyToMessageId,
          expectsReply: x.delivery.expectsReply !== false,
          h: this.#b.answersHandledRequest(x.delivery.id),
          rs: x.restartedResult === true,
          ri: x.restartedTurnId !== undefined,
          e: this.#c3(a, x),
          u: this.#b.isAgentSetupDelivery(x.delivery.id),
          ch: x.channelId !== undefined,
        })),
        pa: false,
        no: o,
        nu: p,
        ra: p && this.#c4(i, c, g),
        ow: this.#o.hasOpenWait(
          a,
          g.map(({ delivery: y }) => y.id),
        ),
        at: this.#c5(a, b, i.threadId),
        pc: gZ.has(d.provider),
        act: e.acted,
        ot: this.#c6(g),
        cn: l,
        ct: n,
      }),
      r = af(q.action) ? q.action : "returnFalse",
      s = af(q.log) ? q.log : null;
    if (r === "narrationReturn") {
      this.#c7(j, c, e.narration);
      if (s)
        eE.info(s, {
          agentId: a,
          turnId: c,
          provider: d.provider,
        });
      return false;
    }
    if (r === "stepsReturn") {
      this.#c8(a, b, c, d, g, j, e.workedBesidesReaction);
      return false;
    }
    if (r === "dropReturn") {
      if (s)
        eE.info(s, {
          agentId: a,
          turnId: c,
          provider: d.provider,
        });
      dropEmptyAttempts(j, c);
      return false;
    }
    if (r === "emptyAnswer") {
      const z = q.kind,
        A = ab(
          z === "channel"
            ? "error.provider.channelNoAnswer"
            : z === "teammate"
              ? "error.provider.teammateResultsNoAnswer"
              : "error.provider.acpNoAnswer",
          {
            provider: aU.agentProviderDescriptor(d.provider).displayName,
          },
        ),
        B = {
          causeCode: "empty_answer" as const,
          provider: d.provider,
          model: this.#o.turnModel(a, c),
          turnId: c,
          severity: "error" as const,
        };
      eE.info(s ?? "A turn ended with no answer.", {
        agentId: a,
        turnId: c,
        provider: d.provider,
      });
      this.#I(cs, c, A);
      this.#I(jY, c, B.causeCode);
      this.#I(bP, c, {
        message: A,
        context: B,
      });
      return true;
    }
    if (s)
      eE.info(s, {
        agentId: a,
        turnId: c,
        provider: d.provider,
      });
    return false;
  }
  #c5(a: bu, b: bu, c: bu | bw): bv {
    const d = this.#a$(a, b);
    if (d === null && this.#d.isExecutionThread(c)) return false;
    return this.#b.teammateStillWorks(a, d);
  }
  #c6(a: readonly by[]): bv {
    return ae.operations.ownTaskReportsNative(
        a.map(({ delivery: b, senderTaskId: c, channelId: d }) => ({
          senderTaskPresent: c !== undefined,
          channelPresent: d !== undefined,
          senderIsAgent: b.sender.kind === "agent",
          senderEqRecipient: b.sender.kind === "agent" && b.sender.agentId === b.recipientAgentId,
          heldCount: this.#b.heldRequestIdsOf(b.messageId).length,
          requesterCount: this.#b.requesterIds(b.messageId).length,
        })),
      );
  }
  #c9(a: bu, b: bu): bv {
    const c = this.#x.get(b);
    return (
      c?.acted === false && c.narration === null && !this.#H(bH, b) && this.#c6(this.#b.findDeliveriesByTurn(a, b))
    );
  }
  #c1(a: bu | bw, b: readonly by[]): bv {
    return this.#d.channelForThread(a) !== null || b.some(({ channelId: c }) => c !== undefined);
  }
  #c8(a: bu, b: bu, c: bu, d: fF, e: readonly by[], f: bD[], g: bv): void {
    const h = this.#d.isTaskThread(this.#d.publicThreadId(a, b)),
      i = eX("h", {
        $3W: h,
        $3n: this.#da(a, b),
        $2D: e.every(
          ({ delivery: j, channelId: k }) =>
            k === undefined && (j.sender.kind === "user" || (h && j.sender.kind === "agent" && j.sender.agentId === a)),
        ),
        $3E: f.some((l) => l.turnId === c && showsOutput(l)),
        $3o: g,
        $32: e.some(
          ({ delivery: m }) =>
            this.#b.reactionFor(a, m.id, {
              kind: kF,
              agentId: a,
            }) !== null,
        ),
      });
    if (i.action === "return") return;
    eE.info("A turn ended with no answer after its steps.", {
      agentId: a,
      turnId: c,
      provider: d.provider,
    });
    if (i.action === "notice") {
      this.#db(c, d.provider, f);
      return;
    }
    this.#J(ck, c, {
      provider: d.provider,
      model: this.#o.turnModel(a, c),
    });
  }
  #c_(a: bu, b: bu, c: bu, d: fF, e: eS): void {
    const f = this.#d.publicThreadId(a, b),
      { messages: g } = this.#d.ensureSnapshot(a, f),
      h = eX("i", {
        $V: e.unprompted,
        $3F: e.acted,
        $0p: gZ.has(d.provider),
        $G: this.#Q(ce, c),
        $w: this.#dc(e.continues, []),
        $33: this.#d.isRoutineSession(b),
        $17: this.#da(a, b),
        $0S: g.some((j) => j.turnId === c && (j.id === `${c}:plan` || showsOutput(j))),
        $0A: this.#c5(a, b, f),
        $2i: this.#c2(g, c, e.narration),
      });
    if (h.action === "return") return;
    if (h.action === "narration") {
      this.#c7(g, c, e.narration);
      eE.info("A turn's last narration became its answer.", {
        agentId: a,
        turnId: c,
        provider: d.provider,
      });
      return;
    }
    eE.info("A turn that the agent started ended with no answer after its steps.", {
      agentId: a,
      turnId: c,
      provider: d.provider,
    });
    const i = eX("j", {
      $1S: this.#d.isTaskThread(f),
    });
    if (i.action === "notice") {
      this.#db(c, d.provider, g);
      return;
    }
    this.#dd(
      a,
      c,
      {
        provider: d.provider,
        model: this.#o.turnModel(a, c),
      },
      g,
    );
  }
  #da(a: bu, b: bu): bv {
    const c = this.#d.publicThreadId(a, b);
    return this.#d.channelForThread(c) === null && (!this.#d.isExecutionThread(c) || this.#d.isTaskThread(c));
  }
  #db(a: bu, b: eF, c: bD[]): bu {
    const d = ab("error.provider.stepsWithoutAnswer", {
        provider: aU.agentProviderDescriptor(b).displayName,
      }); c.push(ad(ae.callNative<{ value: { message: bD } }>({
      op: "noAnswerNotice",
      turnId: a,
      createdAt: new Date().toISOString(),
      itemType: aU.NO_ANSWER_NOTICE_ITEM_TYPE,
      text: d, })).value.message);
    return d;
  }
  #de(a: readonly bu[]): ez | bz {
    return a.map((b) => this.#G<ez>(ck, b)).find((c) => c !== undefined);
  }
  #dd(a: bu, b: bu, { provider: c, model: d }: ez, e: bD[]): void {
    const f = this.#db(b, c, e);
    this.#o.emitError(bG, f, a, {
      causeCode: "empty_answer",
      provider: c ?? "",
      model: d,
      turnId: b,
      severity: kb,
    });
  }
  #c2(a: bD[], b: bu, c: bu | bw): bv {
    const d = a.find((e) => e.id === c && e.turnId === b);
    return d?.itemType === "commentary" && d.text.trim().length > 0;
  }
  #c7(a: bD[], b: bu, c: bu | bw): bv {
    const d = a.find((e) => e.id === c && e.turnId === b);
    if (d?.itemType !== "commentary" || !d.text.trim()) return false;
    d.itemType = "final_answer";
    dropEmptyAttempts(a, b);
    return true;
  }
  #df(a: bu, b: bu, c: fW): bv {
    return (
      this.#o.mayFailOver(a) ||
      (c === "usage_limit" && this.#dg(a, b, this.#x.get(b)) && this.#o.mayContinueOnBackup(a))
    );
  }
  #dh(a: readonly by[]): aa.Effect<bv> {
    return aa.gen(
      {
        self: this,
      },
      function* () {
        for (const { delivery: b, channelId: c } of a) {
          if (c && !(yield* this.#o.requeueChannelDelivery(b.id, true))) return false;
        }
        return true;
      },
    );
  }
  #di(a: bu, b: bu, c: bI): bv {
    return c.sender.kind === "agent" && this.#b.hasReplyFromTurn(a, b, c.messageId, c.sender.agentId);
  }
  #dj(
    a: readonly {
      recipientAgentIds: bu[];
      text: bu;
    }[],
  ) {
    return a.slice(-hV).map(({ recipientAgentIds: b, text: c }) => ({
      recipients: b.map((d) => ({ id: d, name: this.#a.get(d)?.name ?? kF })),
      text: aq(c),
    }));
  }
  #dg(
    a: bu,
    b: bu,
    c:
      | {
          acted: bv;
        }
      | bz,
  ): bv {
    return (
      c !== undefined &&
      (c.acted || this.#b.findDeliveriesByTurn(a, b).some((d) => d.resumeAfterUsageLimit !== undefined))
    );
  }
  #dk(
    a: bu,
    b: bu,
    c: bE,
    d: Pick<eS, "reports" | "continues" | "taskReports">,
  ):
    | {
        deliveries: by[];
        continuations: Map<bu, bO>;
      }
    | bw {
    return ae.backgroundRecoveryNative(b, ae.recoveryReportsNative(c.messages, d).map(({ origin: f, lines: g }) => ({
          origin: f,
          lines: g.map((h) => this.#o.redactMcp(h)),
          ...this.#dl(a, f),
        })));
  }
  #dl(
    a: bu,
    b: bu,
  ): {
    requests: by[];
    turns: bu[];
  } {
    const c: by[] = [],
      d = new Set<bu>();
    let e = [b];
    while (e.length > 0 && d.size < 64) {
      const f: bu[] = [];
      for (const g of e) {
        if (d.has(g)) continue;
        d.add(g);
        const h = this.#b.completedDeliveriesOfTurn(a, g);
        if (h.length > 0) c.push(...h);
        else
          f.push(
            ...fK(
              this.#D("k", {
                $i: g,
              }),
            ),
          );
      }
      e = f;
    }
    return {
      requests: c,
      turns: [...d],
    };
  }
  #dm(a: ei): {
    resetDelayMs: bx | bw;
    spent: bv;
    refused: bv;
    notOffered: bv;
    unlicensed: bv;
    usageLimit: bv;
  } {
    const b = bt.providerResetDelayMs(a.message),
      { causeCode: c, provider: d } = a.context,
      e = eX("ff", {
        $18: b,
        $0B: a.quiet === true,
        $2j: bt.isBalanceDiagnostic(a.message),
        $x: c,
        $f: d ?? "",
        $0q: bt.isGeminiLicenseRefusal(d, a.message),
      });
    return {
      resetDelayMs: typeof e.resetDelayMs === "number" ? e.resetDelayMs : null,
      spent: e.spent === true,
      refused: e.refused === true,
      notOffered: e.notOffered === true,
      unlicensed: e.unlicensed === true,
      usageLimit: e.usageLimit === true,
    };
  }
  #dn(a: bu, b: bu | bw, c: ei): aa.Effect<bx | bw> {
    const { spent: d, refused: e, notOffered: f } = this.#dm(c);
    return d && !e && !f ? this.#m.spentWindowReset(a, b) : aa.succeed(null);
  }
  readonly #dp = aa.fn("TurnLifecycle.markFailed")(function* (this: bA, a: bu, b: bu | bw, c: ei, d: bx | bw) {
    if (d !== null) return yield* this.#m.reached(a, d, b);
    const { resetDelayMs: e, spent: f, refused: g, notOffered: h, unlicensed: i, usageLimit: j } = this.#dm(c);
    this.#m.failed(a, b, e, f, g, h, c.message, i, j);
  });
  #dq(a: unknown): {
    threadId: bu | bw;
    agentId: bu | bz;
  } {
    const b = ao.getString(a, "threadId"),
      c = b ? this.#d.agentForThread(b) : undefined;
    if (c)
      this.#D("l", {
        $5: c,
        now: Date.now(),
      });
    const d = this.#x.get(ao.getString(a, cx) ?? "");
    if (d) d.lastEventAt = Date.now();
    return {
      threadId: b,
      agentId: c,
    };
  }
  handleStreamingDelta(a: bR): void {
    bi("turn.streamingDelta");
    const b = a.params,
      { threadId: c, agentId: d } = this.#dq(b);
    if (!c || !d) return;
    const e = ao.getString(b, cx),
      f = ao.getString(b, "itemId"),
      g = a.method === "item/reasoning/summaryPartAdded" ? "\n\n" : ao.getString(b, "delta");
    if (!e || !f || g === null || this.#j.isCompactionTurn(c, e)) return;
    this.#I(bV, f, e);
    const h = this.#d.publicThreadId(d, c),
      i = this.#d.ensureSnapshot(d, h),
      j = this.#T<em>(bF, e, f)?.message;
    let k = j ?? i.messages.find((q) => q.id === f);
    const l = k === undefined;
    if (!k) {
      k = ak(f, e);
      i.messages.push(k);
    }
    const m = this.#p.progress(e, {
      method: a.method,
      deltaNonBlank: g.trim() !== "",
      itemTypeCommentary: k.itemType === "commentary",
      messageTextEmpty: !k.text,
    });
    this.#dr(e, m.markAgent, m.markAny);
    this.#t.observe(e, f, m.traceKind, {
      completed: false,
    });
    if (a.method.startsWith("item/reasoning/")) {
      if (k.itemType !== "commentary") {
        k.itemType = "commentary";
        this.#d.emitConversation(i);
      }
      if (m.skipEmptySummaryPart) return;
    }
    const n = this.#u.append(
        {
          agentId: d,
          threadId: c,
          turnId: e,
        },
        f,
        k.text,
        g,
      ),
      o = !n.startsWith(k.text);
    if (o) this.#l.flush(`${c}:${e}:${f}`);
    const p = o ? "" : n.slice(k.text.length);
    k.text = n;
    k.status = kg;
    if ((j !== undefined || a.method === "item/agentMessage/delta") && this.#ds(d, c, h, e, i, k, l)) return;
    if (j !== undefined || o) {
      this.#d.emitConversation(i);
      return;
    }
    this.#l.buffer({
      agentId: d,
      externalThreadId: c,
      publicThreadId: h,
      turnId: e,
      messageId: f,
      text: p,
      createdAt: k.createdAt,
    });
  }
  #a7(a: readonly fy[]): void {
    for (const b of a) this.#dt(b);
  }
  #dt(a: fy): void {
    const b = this.#d.publicThreadId(a.agentId, a.threadId),
      c = this.#d.ensureSnapshot(a.agentId, b),
      d = c.messages.find((e) => e.id === a.messageId);
    if (!d || d.text === a.text) return;
    this.#l.flush(`${a.threadId}:${a.turnId}:${a.messageId}`);
    d.text = a.text;
    this.#d.emitConversation(c);
  }
  #ds(a: bu, b: bu, c: bu, d: bu, e: bE, f: bD, g: bv): bv {
    const h = this.#U(bF, d, f.id),
      i =
        (h || g) &&
        this.#x.has(d) &&
        ag.mayBecomeNoUpdateAnswer(f.text) &&
        this.#c0(a, b, this.#b.findDeliveriesByTurn(a, d), this.#Q(ce, d));
    if (i && !h) {
      const j = e.messages.indexOf(f);
      if (j >= 0) e.messages.splice(j, 1);
      this.#V(bF, d, f.id, {
        agentId: a,
        snapshotThreadId: c,
        message: f,
      });
    } else if (!i && h) {
      this.#W(bF, d, f.id);
      e.messages.push(f);
    }
    return i;
  }
  #du(a: bu): void {
    const b = this.#Y<em>(bF, a);
    if (!b) return;
    for (const { agentId: c, snapshotThreadId: d, message: e } of b.values()) {
      const f = this.#d.ensureSnapshot(c, d);
      if (!f.messages.some((g) => g.id === e.id)) f.messages.push(e);
    }
  }
  readonly handleNotification = aa
    .fn("TurnLifecycle.handleNotification")(function* (this: bA, a: bR, b: fF) {
      if (isStreamingDelta(a.method)) {
        this.handleStreamingDelta(a);
        return;
      }
      const e = a.params,
        { threadId: f, agentId: g } = this.#dq(e);
      if (
        f &&
        g &&
        ["turn/started", "thread/tokenUsage/updated", "openbot/usage", "model/rerouted"].includes(a.method)
      ) {
        const i = this.#dv(g, f, b);
        if (i) {
          try {
            aE(this.#a.database.usage, i.agent, i.session, a.method, e);
          } catch {
            this.#o.emitError(fP, new Error(cG), g);
          }
        }
      }
      switch (a.method) {
        case "account/login/completed": {
          yield* this.#e.completeCodexLogin(e, b, ao.decodeAccountLoginCompletedResult);
          return;
        }
        case "turn/started": {
          const s = eO<{
            cm: bv;
            cid: bu | bw;
            turnId: bu | bw;
            unprompted: bv;
            continues: bu[];
            reports: [bu, bu[]][];
          }>("j", {
            $16: this.#q,
            $f: b.provider,
            $0C: e,
            $6: f ?? null,
            $5: g ?? null,
          });
          if (s.cm) {
            if (s.cid && f)
              this.#A.set(f, {
                turnId: s.cid,
                client: b,
              });
            return;
          }
          if (!f || !g || !s.turnId) return;
          const h = s.turnId;
          if (this.#j.claimTurn(g, f, h)) return;
          this.#j.beginTurn(f);
          const i = s.unprompted === true,
            k = this.#b6(g, f),
            l = i
              ? undefined
              : (this.#b.findDeliveriesByTurn(g, h)[0] ?? this.#b.startingDeliveryForAgent(g, k))?.delivery,
            m = l ? Date.parse(l.createdAt) : Number.NaN,
            n = l ? this.#p.takeStart(l.id) : null;
          this.#x.set(h, {
            client: b,
            agentId: g,
            threadId: f,
            startedAt: Date.now(),
            sentAt: Number.isFinite(m) ? m : null,
            start: n,
            ...aA("runningTurn"),
            lastEventAt: Date.now(),
            unprompted: i,
            continues: s.continues,
            taskReports: new Map(s.reports),
          });
          this.#t.begin(h, new Date().toISOString());
          const o = this.#d.publicThreadId(g, f),
            r = this.#Y<bu>(kj, `${g}\u0000${o}`),
            q = this.#x.get(h);
          if (q && r && i) q.reports = r;
          const t = this.#d.ensureSnapshot(g, o);
          t.activeTurnId = h;
          if (k === null || k === bq.MESSAGING_LANE) this.#K(bX, g);
          const u = l?.sender.kind ?? kc;
          if (!i) {
            const w = aI.makeUnsafe<void, bK>();
            this.#w.set(h, w);
            yield* aa
              .gen(
                {
                  self: this,
                },
                function* () {
                  const x = yield* aa.exit(this.#dw(g, k, h, t));
                  yield* aI.done(w, x);
                  if (this.#w.get(h) === w) this.#w.delete(h);
                },
              )
              .pipe(
                aa.forkIn(this.#v, {
                  startImmediately: true,
                }),
              );
          } else {
            const y = yield* this.#b.moveSteerToTurn(g, h).pipe(
              aa.catch((z) =>
                aa.sync(() => {
                  this.#o.emitError(bT, z.cause, g);
                  return false;
                }),
              ),
            );
            if (y) {
              this.#c.syncDeliveryMessage(t, h);
              this.#c.syncMailboxMessages(t);
            }
          }
          const v = this.#a.get(g)?.workspacePath;
          if (v) yield* this.#g.startTurn(g, h, v);
          this.#o.emit({
            type: "turn-started",
            agentId: g,
            threadId: o,
            turnId: h,
            origin: u,
          });
          this.#d.emitConversation(t, "turn.started", {
            turnId: h,
          });
          return;
        }
        case "item/started":
        case "item/completed": {
          if (f && !g) {
            this.#dx(f, ao.getRecord(e, kT));
            return;
          }
          if (!f || !g) return;
          const A = ao.getString(e, cx),
            B = ao.getRecord(e, kT);
          if (!A || !B) return;
          const C = this.#x.get(A),
            w = a.method === "item/completed",
            y = this.#a.get(g),
            E = y?.workspacePath,
            p = gX(
              "itemPlan",
              this.#r,
              this.#q,
              a.method,
              b.provider,
              e,
              g,
              f,
              A,
              B,
              C
                ? {
                    narration: C.narration,
                    narrationStepKnown: C.narrationStepKnown,
                    narrationOpenTools: [...C.narrationOpenTools],
                    openTools: [...C.openTools],
                  }
                : null,
              this.#j.isCompactionTurn(f, A),
              this.#d.openClientFor(f) === b,
              b.contextCompaction === "events",
              E !== undefined,
              aX(B),
              aY(B),
              aS(B),
              ao.getArray(e, kK),
              ao.getArray(e, "folderPaths"),
              channelNoteStep(B),
              isUserReactionCall(B),
              keepsNarration(B, w),
              ax(B),
              y !== undefined && E !== undefined && aT(y) === "danger-full-access",
            );
          if (w && B.status === "completed" && E) {
            if (p.l1.length > 0) yield* this.#g.agentWrote(g, E, p.l1);
            else if (p.a && p.A !== null && az(p.A, E)) yield* this.#g.agentRanCommand(g, E);
          }
          this.fileHistory.record(g, this.#d.publicThreadId(g, f), p.l2, p.l3);
          if (p.b) this.#o.emitError("mcp_app_auto_review", ab("error.backend.mcpAppAutoReview"), g);
          const F = p.C;
          if (F && p.c) C?.failureReports.add(F);
          if (C && p.d) C.carriedHistory = true;
          if (p.e) this.#dr(A, p.f, p.f, p.f && p.g);
          if (C && p.h) {
            if (p.i) this.#dy(A, C.narration ?? "");
            if (p.j) C.narrationStepKnown = true;
          }
          if (C && p.k) {
            if (p.l && F !== null) {
              C.narration = F;
              C.narrationStepKnown = false;
              C.narrationOpenTools = new Set(C.openTools);
            }
          } else if (C && p.m) C.narration = null;
          if (p.n) {
            if (C && p.o) C.compacted = true;
            if (p.p) return;
            if (p.q) {
              if (this.#j.repeatsCompaction(f)) this.#cV(g, f, A, b, this.#cW(g, f, A, b));
              else this.#cR(g, f, A, b);
            } else if (p.r) this.#b_(f);
            if (p.B === "running" || p.B === "completed") this.#j.observeCompaction(f, p.B);
            if (p.s) this.#j.markCompacted(f);
            return;
          }
          if (p.t) return;
          if (w && F) {
            yield* this.#l.flushAsync(`${f}:${A}:${F}`);
            const L = be(B, ao.getArray(e, kK));
            if (L.length > 0)
              yield* this.#dz(g, f, A, F, ao.getString(B, "cwd"), L, b).pipe(
                aa.forkIn(this.#v, {
                  startImmediately: true,
                }),
              );
          }
          if (p.u) this.#dA(g, f, A, B);
          if (p.v) this.#dB(g, f, A, B);
          const G = aZ.toThreadItem(B);
          if (!G) return;
          yield* this.#dC(g, f, A, G, w);
          return;
        }
        case aH: {
          if (!f || !g) return;
          const M = ao.getString(e, cx),
            N = aC(e);
          if (!M || !this.#x.has(M)) return;
          if (N) {
            this.#K(cL, M);
            this.#dD(g, f, M, N);
          } else if (ao.isRecord(e) && Array.isArray(e.plan)) {
            this.#I(cL, M, "cleared");
            this.#dE(g, f, M);
          } else if (ao.isRecord(e) && e.untracked === true) this.#I(cL, M, "untracked");
          return;
        }
        case bo.SUBAGENTS_UPDATED_METHOD: {
          if (!f || !g) return;
          const O = ao.getString(e, cx),
            P = bo.subagentsFromNotification(e);
          if (!O || !P) return;
          this.#b3(g, f, O, P);
          this.#p.send({
            action: "bindThread",
            parent: {
              agentId: g,
              threadId: f,
              turnId: O,
            },
          });
          return;
        }
        case "turn/completed": {
          if (f && !g) {
            const W = ao.getRecord(e, "turn");
            if (this.#A.get(f)?.turnId === ao.getString(W, "id")) {
              this.#A.delete(f);
              this.#b0(f, ao.getString(W, kL));
            }
            return;
          }
          if (!f || !g) return;
          const Q = ao.getRecord(e, "turn"),
            R = ao.getString(Q, "id");
          if (!R || this.#Q(bU, R) || this.hasEnded(R)) return;
          this.#du(R);
          const S = ao.getString(Q, kL) ?? bL,
            T =
              S === "completed" &&
              Q?.handledCommand !== true &&
              (yield* aa
                .sync(() => this.#cZ(g, f, R, b))
                .pipe(
                  aa.catchCause((X) => aj(X, (Y) => this.#o.emitError(ca, Y, g)).pipe(aa.as(false))),
                )),
            p = eO<{
              status: bu;
              fs: bv;
              cc: bv;
              completed: bv;
              observed: bv;
            }>("f", {
              $h: this.#r,
              $16: this.#q,
              $p: S,
              $2E: T,
              $6: f,
              $i: R,
              $H: this.#o.turnStopped(g, this.#a$(g, f), R),
            }),
            a = p.status;
          if (a !== "failed") this.#dF(R);
          if (p.fs === true)
            this.#o.emitFailure?.({
              code: bG,
              agentId: g,
              turnId: R,
              provider: b.provider,
              model: this.#o.turnModel(g, R),
              causeCode: ap(ao.getRecord(Q, kn)),
            });
          this.#h.clearForTurn(f, R, p.cc === true);
          if (p.observed === true) {
            this.#b_(f);
            this.#j.observeCompaction(f, p.completed === true ? bL : kM);
          }
          this.#j.threadTurnEnded(f);
          if (this.#j.isCompactionTurn(f, R)) {
            this.#x.delete(R);
            this.#j.finish(g, f, a);
            return;
          }
          const V = this.#x.get(R);
          this.#x.delete(R);
          this.#j.threadIdle(g, f, b);
          yield* this.#dG(g, f, R, ao.getArray(Q, kt).filter(af));
          yield* this.#b$(g, f, R, a, V).pipe(aa.catchCause((X) => aj(X, (Y) => this.#o.emitError(ca, Y, g))));
          return;
        }
        case "thread/tokenUsage/updated": {
          if (!f || !g) return;
          if (this.#d.openClientFor(f) !== b) return;
          this.#j.updateBudget(f, e, g, b.provider);
          const Z = ao.getRecord(e, "tokenUsage"),
            a = ao.getRecord(Z, "last");
          if (typeof a?.totalTokens === "number" && typeof Z?.modelContextWindow === "number")
            this.#j.observeUsage(
              f,
              a.totalTokens,
              Z.modelContextWindow,
              b.contextCompaction === "native" || b.compactsItself?.(f) === true,
              aN(b.contextCompaction) ? this.#j.autoCompactAt(b.provider, Z.modelContextWindow) : null,
              Z.estimated === true,
              aU.isAgentContextCategories(Z.categories) ? Z.categories : undefined,
            );
          return;
        }
        case "openbot/turn-continues": {
          const b = ao.getString(e, cx) ?? "",
            a = this.#x.get(b);
          if (!a) return;
          const p = eO<{
            c: bu[];
            r: [bu, bu[]][];
          }>("g", {
            $16: this.#q,
            $i: b,
            $0C: e,
            $0D: a.continues,
            $35: [...a.taskReports],
          });
          a.continues = p.c;
          a.taskReports = new Map(p.r);
          return;
        }
        case "openbot/unread-steers": {
          const a = ao.getString(e, cx);
          if (!f || !g || !a) return;
          yield* this.#dG(g, f, a, ao.getArray(e, kt).filter(af));
          this.#o.scheduleDrain(g);
          return;
        }
        case "openbot/background-work": {
          if (!f || !g) return;
          const a = ao.isRecord(e) && e.running === true;
          if (a) {
            for (const a of this.#x.values()) {
              if (a.threadId === f && a.client === b) a.startedBackgroundWork = true;
            }
          }
          const c = this.#B.has(f);
          if (!a && ao.isRecord(e) && e.closed === true) this.#a5(f, g, e.lost === true ? b : null);
          if (a === c) return;
          if (a)
            this.#B.set(f, {
              agentId: g,
              client: b,
              since: Date.now(),
            });
          else this.#B.delete(f);
          this.#o.emitRuntimeSnapshot();
          return;
        }
        case "openbot/context-compaction": {
          if (!f || !g || this.#d.openClientFor(f) !== b) return;
          const a = ao.getString(e, kL);
          if (a !== "running" && a !== "completed" && a !== "failed") return;
          if (a === "completed") {
            for (const a of this.#x.values()) {
              if (a.threadId === f && a.client === b) a.compacted = true;
            }
          }
          if (b.compactsOnDemand === true && this.#j.requested(f)) return;
          this.#j.observeCompaction(f, a, "none");
          if (a === "completed" && b.contextCompaction === "handoff" && ao.getString(e, "compactionId"))
            this.#cU(g, f, b);
          return;
        }
        case "openbot/turn-progress": {
          const a = ao.getString(e, cx),
            c = ao.getString(e, "detail");
          if (!f || !g || !a || !c || !this.#x.has(a)) return;
          if (this.#d.loadedClientFor(f) !== b) return;
          const h = ao.isRecord(e) && aU.isTurnRetryWait(e.retry) ? e.retry : null;
          this.#dH(g, this.#d.publicThreadId(g, f), a, c, null, null, h);
          return;
        }
        case "thread/archived": {
          if (f && this.#d.loadedClientFor(f) === b) this.#d.unloadThread(f);
          return;
        }
        case "account/rateLimits/updated": {
          this.#e.applyPushedUsage(b, e);
          return;
        }
        case aK: {
          const a = ao.getString(e, cx),
            b = ao.isRecord(e) && typeof e.resetsAt === "number" ? e.resetsAt : null;
          if (a && this.#x.has(a)) this.#I(fc, a, b);
          return;
        }
        case "error":
        case "warning": {
          const h = this.#o,
            p = ao.isRecord(e) ? e : null,
            z = ao.getRecord(e, kn),
            m = ao.getString(e, "message") ?? ao.getString(z, "message") ?? "",
            M = p && aQ(p.causeCode) ? p.causeCode : null,
            n = M ?? ap(z ?? m),
            k = ao.getString(e, cx),
            D = k !== null ? this.#x.get(k) : undefined,
            u = D !== undefined,
            N = k !== null && this.#H(fc, k),
            w = a.method === "error" && n === "empty_answer",
            F = a.method === "error" && aM(m) === "cut-off",
            y = a.method === "error" && g && f ? this.#a$(g, f) : null,
            t = h.redactMcp(m),
            d = gX(
              "errorPlan",
              this.#r,
              a.method,
              b.provider,
              e,
              n,
              g ?? null,
              f ?? null,
              Date.now(),
              u,
              D?.acted === false,
              Boolean(f && k && this.#j.isCompactionTurn(f, k)),
              Boolean(w && g && f && k && this.#dI(g, f, k)),
              Boolean(w && g && k && (this.#dJ(g, k) || this.#dK(g, k))),
              Boolean(w && g && k && this.#c9(g, k)),
              Boolean(a.method === "error" && k && u && aZ.refusedSessionFailure(b.provider, m) !== null),
              F,
              g ? h.mayFailOver(g) : false,
              Boolean(g && k && u && this.#df(g, k, n)),
              g ? h.poolHasOtherAccount(g) : false,
              g ? h.poolMovesOffAccount(g) : false,
              a.method === "error" && n === "rate_limit" && g && k !== null && u && !N ? h.backupReadyAt(g) : null,
              y,
              aU.agentProviderDescriptor(b.provider).reportsUsage,
              a.method === "warning" && av(m, "") === "",
              b.provider === "antigravity"
                ? ab("error.provider.antigravityLicenseRefused", {
                    detail: "",
                  }).trimEnd()
                : null,
              a.method === "error" && b.provider === "codex" ? ab(bW) : null,
            );
          if (d.A === "ignoredWarning") {
            eE.info("A provider warning needs no action.", {
              provider: b.provider,
              message: t,
            });
            return;
          }
          if (d.A === "willRetry") {
            const a = ao.getString(e, cx);
            if (g && f && a && b.provider === "codex") this.#dL(g, f, a);
            if (g && f && a && this.#j.providerRetried(g, f, a)) return;
            yield* this.#dM(g, f, a, b.provider, typeof d.B === "string" ? d.B : null);
            return;
          }
          if (d.A === "quietEmpty") {
            eE.info(String(d.E), {
              agentId: g,
              turnId: k,
              provider: b.provider,
            });
            return;
          }
          if (d.c)
            eE.warn("Codex could not load the settings of its ChatGPT account.", {
              message: t,
            });
          const J = d.d ? ab(bW) : m;
          if (d.e) {
            if (typeof d.n1 === "number") this.#a1(k ?? "", d.n1);
            if (d.A === "contextFull" || d.A === "return") return;
          }
          const l = {
              causeCode: n,
              provider: b.provider,
              model: g && k ? h.turnModel(g, k) : null,
              turnId: k,
              severity: a.method === "warning" ? ("warning" as const) : ("error" as const),
            },
            q = a.method === "error" ? hY(e) : undefined,
            K = g ?? "",
            s = k ?? "";
          if (d.A === "usage") {
            yield* this.#e.refreshUsageAfterLimit(b);
            if (d.f)
              yield* this.#dp(
                K,
                l.model,
                {
                  message: m,
                  context: l,
                  quiet: true,
                },
                null,
              );
            if ((d.g || d.h || d.C !== null) && u && this.#df(K, s, n)) {
              this.#I(bP, s, {
                message: m,
                context: l,
                quiet: true,
                ...(q
                  ? {
                      link: q,
                    }
                  : {}),
              });
              return;
            }
            if (d.h) {
              h.emitError(bG, m, g, l, q);
              return;
            }
            h.emitFailure?.({
              code: bG,
              ...(g !== undefined
                ? {
                    agentId: g,
                  }
                : {}),
              ...l,
            });
            if (d.C !== null) h.taskFailed(String(d.C), m);
            return;
          }
          if (d.A === "compactionFailed") {
            eE.warn("A provider compaction failed.", {
              provider: b.provider,
              causeCode: l.causeCode,
              message: t,
            });
            this.#cS(s, l, false, b);
            return;
          }
          if (d.A === "answerCutOff") {
            const a = this.#G<
                ei & {
                  stalled?: true;
                  loop?: true;
                  exited?: true;
                }
              >(bJ, s),
              b = a?.message ?? (F ? m : ab("error.agent.answerCutOff"));
            if (!a)
              this.#I(bJ, s, {
                message: b,
                context: l,
                exited: true,
              });
            this.#I(cs, s, b);
            return;
          }
          if (d.i)
            yield* this.#dp(
              K,
              l.model,
              {
                message: m,
                context: l,
              },
              null,
            );
          if (d.A === "failover" || (d.i && this.#df(K, s, n))) {
            this.#I(bP, s, {
              message: J,
              context: l,
              ...(q
                ? {
                    link: q,
                  }
                : {}),
            });
            return;
          }
          if (d.A === "warningNoText") {
            eE.info("A provider warning has no text to show.", {
              provider: b.provider,
              message: t,
            });
            h.emitFailure?.({
              code: cM,
              ...(g
                ? {
                    agentId: g,
                  }
                : {}),
              ...l,
            });
            return;
          }
          const v = a.method === "error" && n === "usage_limit" && g !== undefined ? h.blockedBackups(g) : null;
          if (v)
            eE.warn("A usage limit stopped an agent, and no backup model can take over.", {
              agentId: g,
              provider: b.provider,
              model: l.model,
              reason: v,
              message: t,
            });
          const L = v ? ab(hJ[v]) : J;
          if (y !== null) {
            h.emitFailure?.({
              code: bG,
              ...(g
                ? {
                    agentId: g,
                  }
                : {}),
              ...l,
            });
            h.taskFailed(y, L);
          } else h.emitError(`agent_${a.method}`, L, g, l, q);
        }
      }
    })
    .bind(this);
  #dN(a: bE, b: bu): bD[] {
    const c = this.#Z<em>(bF, b).map(({ message: d }) => d);
    return [...a.messages.filter((e) => e.turnId === b), ...c];
  }
  #dO(a: bE, b: bu) {
    return this.#dN(a, b).map(({ id: c, author: d, itemType: e, status: f, text: g }) => ({
      id: c,
      author: d,
      itemType: e,
      status: f,
      hasText: g.trim() !== "",
    }));
  }
  #dL(a: bu, b: bu, c: bu): void {
    if (!this.#x.has(c)) return;
    const d = this.#d.ensureSnapshot(a, this.#d.publicThreadId(a, b));
    this.#p.send({
      action: "rememberAnswer",
      turnId: c,
      candidates: this.#dO(d, c),
    });
  }
  #dP(a: bu, b: bE, c: bu, d: bu): void {
    const e = this.#p.ids({
        action: "replaceAnswer",
        turnId: c,
        replacement: d,
        candidates: this.#dO(b, c),
      }),
      f = b.threadId;
    if (!f || !e.length) return;
    this.#_(bF, c, e);
    const g = this.#a.database.persistConversationChanges({
      agentId: a,
      threadId: f,
      activeTurnId: b.activeTurnId,
      changedMessages: [],
      deletedMessageIds: e,
      eventType: "conversation.retried-answer-replaced",
      detail: {
        turnId: c,
        messageIds: e,
      },
    });
    for (let h = b.messages.length - 1; h >= 0; h -= 1) {
      if (e.includes(b.messages[h]?.id ?? "")) b.messages.splice(h, 1);
    }
    for (const i of e) this.#d.forgetDeletedMessage(a, f, i, g);
    b.revision = Math.max(b.revision, g);
  }
  readonly #dM = aa
    .fn("TurnLifecycle.providerRetried")(function* (
      this: bA,
      a: bu | bw | bz,
      b: bu | bw | bz,
      c: bu | bw,
      d: fF["provider"],
      e: bu | bw,
    ) {
      if (!a || !b || !c || !this.#x.has(c)) return;
      if (this.#G<ei>(bP, c)?.movesToBackup) return;
      const f = e !== null,
        { attempts: g, notice: h } = this.#p.retry(c, f, hE);
      eE.info("A provider retries a request.", {
        provider: d,
        attempts: g,
        atCapacity: f,
        usedPercent: this.#j.usedPercent(b),
      });
      if (!h) return;
      if (f && this.#dQ(a, b, c, d, e)) return;
      yield* this.#l.flushTurnAsync(c);
      const i = !f && this.#j.retrying(b),
        j = this.#j.usedPercent(b);
      this.#o.emitError(
        cM,
        f
          ? ab(cq)
          : i && j !== null
            ? ab("error.backend.providerRetryingLargeContext", {
                attempts: String(g),
                percent: String(j),
              })
            : ab("error.backend.providerRetrying", {
                attempts: String(g),
              }),
        a,
        {
          provider: d,
          model: this.#o.turnModel(a, c),
          turnId: c,
          severity: kb,
          ...(f
            ? {
                causeCode: gh,
              }
            : {}),
        },
      );
    })
    .bind(this);
  #dQ(a: bu, b: bu, c: bu, d: fF["provider"], e: bu): bv {
    const f = this.#x.get(c),
      g = this.#o.turnModel(a, c),
      h = this.#m.failureKey(a, g),
      i = this.#b.findDeliveriesByTurn(a, c),
      j = this.#F("m", {
        $0F: f !== undefined,
        $1c: h !== null,
        $0c: h ?? "",
        $b: i.map(({ delivery: k }) => k.id),
        $1d: this.#H(fc, c),
        $2F: this.#H(bP, c),
        $d: this.#G<bu>(cj, b) === c,
        $q: this.#j.isCompactionTurn(b, c),
        $I: this.#c1(this.#d.publicThreadId(a, b), i),
        $H: this.#o.turnStopped(a, this.#a$(a, b), c),
        $j: this.#o.mayFailOver(a),
      });
    if (j.proceed !== true || f === undefined) return false;
    eE.info("A model is at capacity, so OpenBot moves the turn to a backup model.", {
      provider: d,
      model: g,
    });
    this.#I(cs, c, e);
    this.#I(jY, c, gh);
    this.#I(bP, c, {
      message: e,
      context: {
        causeCode: gh,
        provider: d,
        model: g,
        turnId: c,
        severity: kn,
      },
      movesToBackup: true,
    });
    this.#I(cD, c, "capacity");
    aa.runFork(
      f.client
        .request(
          j9,
          {
            threadId: b,
            turnId: c,
          },
          ao.decodeRecordResponse,
        )
        .pipe(
          aa.catch((l) =>
            aa.sync(() => {
              if (!this.#dF(c) || !this.#x.has(c)) return;
              eE.warn("OpenBot could not stop a turn at capacity, so the provider tries again.", {
                provider: d,
                error: l,
              });
              this.#o.emitError(cM, ab(cq), a, {
                provider: d,
                model: g,
                turnId: c,
                severity: kb,
                causeCode: gh,
              });
            }),
          ),
        ),
    );
    return true;
  }
  #dF(a: bu): bv {
    return ci(this.#r, a);
  }
  requestNoUpdate(a: bu, b: bu, c: bu, n = false): "quiet" | "shown" | "unanswered" | bw {
    const d = this.#H(bH, c),
      e = n ? [] : this.#b.findDeliveriesByTurn(a, c),
      f = n ? undefined : this.#x.get(c),
      g = !n && this.#dc(f?.continues, e),
      h = !n && !g && this.#c4(this.#dR(a, b), c, e),
      i =
        !n &&
        e.some(
          ({ delivery: m }) =>
            m.sender.kind === "routine" ||
            bm.quietTeammateDelivery(m, this.#dS) ||
            bm.teammateRequest(m) ||
            this.#dT(m),
        ),
      j = !n && i && !d && this.#c0(a, b, e, true),
      k = !n && i && !d && !j && this.#c0(a, b, e, true, () => true),
      l = eX("n", {
        $1U: n,
        $p: d,
        $1A: e.length,
        $w: g,
        $e: h,
        $V: f?.unprompted === true,
        $05: (f?.continues.length ?? 0) > 0,
        $2k: i,
        $z: j,
        $0r: k,
      });
    if (l.addQuietChannel === true) this.#R(bQ, c);
    if (l.addNoUpdate === true) this.#R(ce, c);
    if (l.arm === true) this.#dU(a, c);
    return hS(l.result);
  }
  #dI(a: bu, b: bu, c: bu): bv {
    const d = this.#x.get(c),
      e = this.#Q(ce, c),
      f = this.#Q(bQ, c),
      g = d && e && !f ? this.#b.findDeliveriesByTurn(a, c) : [];
    return gu("o", {
      $1e: d !== undefined,
      $p: this.#H(bH, c),
      $1f: f,
      $G: e,
      $w: d !== undefined && this.#dc(d.continues, g),
      $z: d !== undefined && e && this.#c0(a, b, g, true),
      $e: d !== undefined && e && this.#c4(this.#dR(a, b), c, g),
    });
  }
  #dJ(a: bu, b: bu): bv {
    if (!this.#x.has(b) || this.#H(bH, b)) return false;
    const c = this.#b.findDeliveriesByTurn(a, b);
    return c.length > 0 && this.#dV(c);
  }
  #dV(a: readonly by[]): bv {
    return a.every(({ delivery: b }) => bm.teammateRequest(b) && this.#b.hasOwnReplyFrom(b.id));
  }
  #dK(a: bu, b: bu): bv {
    if (!this.#x.has(b) || this.#H(bH, b)) return false;
    const c = this.#b.findDeliveriesByTurn(a, b);
    return c.length > 0 && c.every((d) => this.#c3(a, d));
  }
  #c3(a: bu, b: by): bv {
    const { delivery: c, channelId: d } = b;
    return gu("p", {
      sk: c.sender.kind,
      ef: c.expectsReply === false,
      rt: c.replyToMessageId !== null,
      tx: c.text,
      ch: d === undefined,
      tr: bm.teammateRequest(c),
      fr:
        d === undefined &&
        c.sender.kind === "agent" &&
        bm.teammateRequest(c) &&
        this.#b.isFirstRequestSinceAsked(a, c.sender.agentId, c.messageId),
    });
  }
  #dW(a: bu, { delivery: b, channelId: c }: by): bv {
    return (
      c === undefined &&
      b.sender.kind === "agent" &&
      bm.teammateRequest(b) &&
      this.#b.isFirstRequestSinceAsked(a, b.sender.agentId, b.messageId)
    );
  }
  #dc(a: readonly bu[] | bz, b: readonly by[]): bv {
    return (
      b.length === 0 &&
      a !== undefined &&
      a.length > 0 &&
      this.#p.recovery({
        kind: "continues",
        turns: a,
      })
    );
  }
  #dU(a: bu, b: bu): void {
    const c = this.#z.get(b);
    if (c) {
      if (this.#Q(jA, b)) return;
      this.#R(jA, b);
      clearTimeout(c);
    }
    const d = c !== undefined,
      e = d ? 0 : gt;
    let f = Date.now();
    const g = () => {
        this.#z.delete(b);
        const i = this.#x.get(b);
        if (!i || this.#Q(jp, b)) return;
        const { client: j, threadId: k } = i;
        if (!this.#dI(a, k, b) || this.#o.turnStopped(a, this.#a$(a, k), b)) return;
        const l = ae.operations.quietEndCheckNative({
          stopKills: this.#dX(j, k),
          silentForMs: Date.now() - Math.max(f, i.lastEventAt),
          sinceCallMs: Date.now() - f,
          quietForMs: e,
          quietEndMaxMs: hK,
          openToolsCount: i.openTools.size,
          hasAttention: this.#h.hasAttentionForTurn(k, b),
          repeated: d,
        });
        if (l.action === "resetSilent") {
          f = Date.now();
          h(gt);
          return;
        }
        if (l.action === "waitBusy") {
          h(d ? hL : gt);
          return;
        }
        if (l.action === "waitSilent" && typeof l.waitMs === "number") {
          h(l.waitMs);
          return;
        }
        if (l.action === "stop") {
          this.#R(jp, b);
          eE.info(
            l.logKind === "repeated"
              ? "A quiet turn called the no-update tool again; OpenBot ends it."
              : l.logKind === "timeout"
                ? "A quiet turn did not end in time after its no-update call; OpenBot ends it."
                : "A quiet turn sent nothing after its no-update call; OpenBot ends it.",
            {
              agentId: a,
              turnId: b,
              provider: j.provider,
            },
          );
          this.#cT(j, k, b, "quiet");
          return;
        }
      },
      h = (m: bx) => {
        const n = setTimeout(g, m);
        n.unref?.();
        this.#z.set(b, n);
      };
    h(e);
  }
  #dX(a: fF, b: bu): bv {
    return a.provider === "claude" && this.#B.get(b)?.client === a;
  }
  #a6(a: bu): void {
    const b = this.#z.get(a);
    if (b) clearTimeout(b);
    this.#z.delete(a);
    this.#S(jp, a);
    this.#S(jA, a);
  }
  quietChannelTurn(a: bu): bv {
    return this.#Q(bQ, a) && !this.#H(bH, a);
  }
  channelNote(a: bu, b: bu): "result" | "pending" | "running" | bw {
    if (
      this.#p.recovery({
        kind: "hasNote",
        turnId: a,
        messageId: b,
      })
    )
      return "result";
    const c = this.#x.get(a);
    if (!c) return null;
    return c.narration === b && !c.narrationStepKnown ? "pending" : "running";
  }
  #dy(a: bu, b: bu): void {
    this.#p.send({
      action: kr,
      event: {
        kind: "keepNote",
        turnId: a,
        messageId: b,
      },
    });
  }
  keepChannelTurnAnswers(a: bu): void {
    this.#S(bQ, a);
  }
  reportRoutineFailure(a: bu, b: bu, c: bu, f = false): bv {
    const d = this.#b.findDeliveriesByTurn(a, b);
    if (!f && !d.some(({ delivery: e }) => e.sender.kind === "routine")) return false;
    this.#I(bH, b, c);
    return true;
  }
  #c0(a: bu, b: bu | bw, c: readonly by[], f = false, g: (delivery: bI) => bv = () => false): bv {
    const d = b === null ? null : this.#d.publicThreadId(a, b);
    return gu("q", {
      n: c.length,
      ex: this.#d.isExecutionThread(d),
      rt: d !== null && this.#o.isRoutineThread(d),
      nu: f,
      $3G: c.map(({ delivery: e }) => ({
        ta: bm.teammateRequest(e) && g(e),
        q: this.#c$(e),
        rq: e.sender.kind === "routine" && this.#o.quietRoutineDelivery(e.id),
        c: f && this.#dT(e),
      })),
    });
  }
  #dR(a: bu, b: bu): bE {
    return this.#d.ensureSnapshot(a, this.#d.publicThreadId(a, b));
  }
  #c4(a: bE, b: bu, c: readonly by[]): bv {
    const d = ae.operations.resultsAfterAnswerNative({
        deliveriesCount: c.length,
        anyChannelId: c.some(({ channelId: e }) => e !== undefined),
        channelForThreadPresent: this.#d.channelForThread(a.threadId) !== null,
        deliveries: c.map(({ delivery: f }) => {
          const g = this.#b.ownRequestOfResult(f);
          if (g === null)
            return {
              requestFound: false,
              turnInSnapshot: false,
              laterAnswer: false,
            };
          const h = Date.parse(g.createdAt);
          return {
            requestFound: true,
            turnInSnapshot: a.messages.some((i) => i.turnId === g.turnId),
            laterAnswer: a.messages.some(
              (j) =>
                j.turnId !== undefined &&
                j.turnId !== g.turnId &&
                j.turnId !== b &&
                Date.parse(j.createdAt) > h &&
                aU.isAgentAnswer(j) &&
                this.#dY(a.agentId, j.turnId),
            ),
          };
        }),
      });
    return d.result === true;
  }
  #dY(a: bu, b: bu): bv {
    return this.#b.completedDeliveriesOfTurn(a, b).some(({ delivery: c }) => this.#b.ownRequestOfResult(c) !== null);
  }
  #dT(a: by["delivery"]): bv {
    const b = bm.answeredRequestId(a),
      c = b ? this.#b.routineDeliveryOfRequest(a.recipientAgentId, b) : null;
    return c !== null && this.#o.quietRoutineDelivery(c.delivery.id);
  }
  #c$(a: bI): bv {
    return bm.quietTeammateTurnDelivery(a, (b) => this.#b.hasOwnReplyFrom(b.id), this.#dS);
  }
  readonly #dS = (a: bI): bv => this.#b.followsUpOwnAnswer(a);
  readonly #b$ = aa.fn("TurnLifecycle.completeTurn")(
    function* (this: bA, c: bu, d: bu, e: bu, f: bu, g?: eS) {
      if (this.#Q(bU, e) || this.hasEnded(e)) return;
      this.#du(e);
      const h = g ?? this.#x.get(e);
      this.#x.delete(e);
      this.#dZ(e);
      this.#a2(c, d, e, f);
      const i = this.#t.toolOutcomes(e),
        j = this.#t.take(e, new Date().toISOString());
      this.#a7(this.#u.finishTurn(e));
      this.#a6(e);
      if (h) this.#a3(e, h);
      const k = this.#d.publicThreadId(c, d),
        l = this.#o.turnModel(c, e),
        $ = gX(
          "ce",
          this.#r,
          this.#q,
          c,
          d,
          e,
          f,
          Date.now(),
          l ?? null,
          k,
          this.#d.isExecutionThread(k),
          this.#d.isRoutineSession(d),
          h?.startedAt ?? null,
          h?.sentAt ?? null,
          h?.firstOutputAt ?? null,
          h !== undefined,
        ),
        eN = $.h ? new Set($.l1) : undefined,
        eq = $.a,
        eU = $.b,
        eP = $.m1 ?? undefined,
        eH = $.c,
        eo = $.A ?? undefined;
      if (h && $.t1)
        eE.info("A turn finished.", {
          provider: h.client.provider,
          model: l,
          status: f,
          waitMs: $.t1.waitMs,
          firstOutputMs: $.t1.firstOutputMs,
          durationMs: $.t1.durationMs,
        });
      const ej = $.B ?? undefined,
        eA = aQ($.C) ? $.C : undefined,
        eC = $.d;
      this.#p.send({
        action: jX,
        turnId: e,
      });
      const eK = $.i1,
        er = $.e,
        eD = $.f,
        n = eD
          ? ab("error.provider.codexContextFull", {
              provider: ah("codex"),
            })
          : h !== undefined && f === "failed" && ej !== undefined
            ? aZ.refusedSessionFailure(
                h.client.provider,
                ej,
                {
                  contextWindow: h.client.contextWindow?.(d) ?? null,
                  localServer: h.client.servesLocalModel?.(d) ?? false,
                },
                er,
              )
            : null,
        o = h !== undefined && n !== null,
        ep = $.D ?? undefined,
        p = ep ? yield* this.#d_(ep, h?.acted === false && !h.carriedHistory ? h.client : null, d, e, ej ?? "") : null,
        q = f === "failed" && $.g,
        eI = $.n1,
        _ = $.e1 ?? undefined,
        eg = $.e2 ?? undefined;
      yield* this.#l.flushTurnAsync(e);
      yield* this.#k.waitForOperations(d, e);
      const r = this.#w.get(e);
      if (r) yield* aI.await(r).pipe(aa.catch(() => aa.void));
      const s = this.#f.finishTurn(e, f).get(c) ?? [],
        t = this.#a.get(c)?.workspacePath,
        u = yield* this.#g.finishTurn(c, e, t),
        v = this.#d.isRoutineSession(d),
        w = _ !== undefined && !q && f === "failed" && h !== undefined,
        x = w || (q && h !== undefined) ? this.#b.sentFromTurn(c, e) : [],
        y = w && !h.acted,
        z = _ !== undefined && isRefusedGeminiToken(_.context.provider, _.message),
        A = w && (x.length > 0 || this.#dg(c, e, h)),
        B = A && _.context.causeCode === "usage_limit",
        C = A && hU.has(_.context.causeCode),
        D = B || C,
        { freshAfterLoop: E, failingSession: F } = this.#p.finish({
          kind: "finish",
          agentId: c,
          turnId: e,
          threadId: d,
          chat: k,
          status: f,
          provider: h?.client.provider ?? null,
          refused: o,
          loopFailure: eg?.loop === true,
          count: !q && _?.context.causeCode !== "usage_limit" && eg === undefined && !v,
          needsFreshSession: eC,
        }),
        G = h !== undefined && F,
        H = !o && !G && !q && !y && !D && !v && this.#j.reserve(c, d, false, e);
      this.#i.endControl(k, e);
      const I = this.#d.ensureSnapshot(c, k);
      if (I.activeTurnId === e || !this.#x.has(I.activeTurnId ?? "")) I.activeTurnId = null;
      const J = this.#b.findDeliveriesByTurn(c, e),
        K = J.map(({ delivery: a }) => a.id),
        L = this.#d.isTaskThread(I.threadId),
        M =
          o &&
          J.length > 0 &&
          (L || !this.#d.isExecutionThread(I.threadId)) &&
          this.#E("2", {
            $b: K,
          });
      if (M && !h.produced) {
        if (eD && !L)
          this.#o.emitError(
            cM,
            ab("error.provider.codexContextRestarted", {
              provider: ah(h.client.provider),
            }),
            c,
            {
              provider: h.client.provider,
              model: this.#o.turnModel(c, e),
              turnId: e,
              severity: kb,
            },
          );
        yield* this.#d$(c, d, e, I, J);
        return;
      }
      let N =
        M && !er && !q && _ === undefined && eg === undefined && ej !== undefined && bt.isImageCountDiagnostic(ej);
      this.#d0(eK, f, ej);
      const O = !L && this.#d.isExecutionThread(I.threadId),
        P = L ? this.#a$(c, d) : null,
        Q =
          eg !== undefined &&
          !eg.loop &&
          _ === undefined &&
          f === "failed" &&
          h !== undefined &&
          !q &&
          !O &&
          !v &&
          (!L || P !== null) &&
          this.#a4(c, P, e, J, undefined) === "allowed"
            ? this.#n[eg.exited ? "afterProviderExit" : "afterFailedCompaction"]({
                agentId: c,
                taskId: P,
                deliveryIds: K,
                plan: br.continuationPlan(I.messages.find((a) => a.id === `${e}:plan`)?.plan ?? null, eP),
                earlierPlan: br.earlierPlanOf(I.messages, e),
              })
            : null,
        R = x.length > 0 || this.#dg(c, e, h),
        S = O ? J.some(({ channelId: a }) => a !== undefined) : J.every(({ channelId: a }) => a === undefined),
        T = q && R && J.length > 0 && (S || this.#o.mayContinueOnBackup(c)) && (yield* this.#dh(J));
      if (N) N = yield* this.#dh(J);
      const U = q && h !== undefined && (!h.acted || T) && J.length > 0,
        V = U ? J.filter(({ delivery: a }) => this.#di(c, e, a)) : [],
        W = U && V.length < J.length && (!O || T),
        X = q && h?.unprompted === true && J.length === 0 && !O && !v ? this.#dk(c, e, I, h) : null,
        Y = this.#m.failureKey(c, l),
        Z = this.#c1(I.threadId, J),
        h9 =
          Y !== null &&
          this.#E("0", {
            $0c: Y,
            $b: K,
          }),
        gl = eX("r", {
          $1B: y,
          $1C: D,
          $0s: C,
          $0G: B,
          $j: (y || C) && this.#o.mayFailOver(c),
          $R: B && this.#o.mayContinueOnBackup(c),
          $0d: Y !== null,
          $1A: J.length,
          $I: Z,
          $0W: h9,
          $0e: w,
          $1g: z,
          $1D: this.#d.channelForThread(I.threadId) === null,
          $x: _?.context.causeCode ?? "",
          $0f: J.every(({ delivery: a }) => teammateReply(a)),
        }),
        ha = gl.backupTakes === true,
        hb = gl.movesToBackup === true,
        gm = eX("s", {
          $3X: hb,
          $1A: J.length,
          $2G: hb ? J.map(({ delivery: a }) => this.#di(c, e, a)) : [],
        }),
        ia = gW(gm.answered).flatMap((a) => (J[a] ? [J[a]] : [])),
        ib = gW(gm.open).flatMap((a) => (J[a] ? [J[a]] : [])),
        fY = gm.failedOver === true,
        ic = gm.answeredOnly === true,
        [hc] = J,
        hd =
          gl.channelRunsAgainPre === true && hc !== undefined && (yield* this.#o.keepChannelDelivery(hc.delivery.id)),
        gD = hd || gl.runsAgainBase === true,
        gn = aa.gen(
          {
            self: this,
          },
          function* () {
            const f = h
              ? yield* aO(h.client, d, e).pipe(
                  aa.timeout("2 seconds"),
                  aa.map((a) => a.get(e) ?? ""),
                  aa.catch((a) =>
                    aa.sync(() => {
                      eE.warn("Could not read the interrupted turn's work steps.", {
                        error: a,
                      });
                      return "";
                    }),
                  ),
                )
              : "";
            if (j) this.#d1(I.messages, c, e, j);
            const a = j
                ? f6("t", {
                    $3H: j.steps,
                  })
                : "",
              b = turnRules("recoveredWork", { steps: f, savedSteps: af(a) ? a : "", sent: this.#dj(x) });
            return {
              turnId: e,
              previousTurnIds: [e],
              workSteps: this.#o.redactMcp(b),
            };
          },
        ),
        gE = I.messages.find((a) => a.id === `${e}:subagents`),
        ie = !v && I.threadId === this.#a.get(c)?.threadId,
        he = new Set(ie ? this.#d2(e).map(({ threadId: a }) => a) : []);
      bo.stopRunningSubagents(gE?.subagents, new Date().toISOString(), {
        background: false,
        keep: he,
      });
      if (this.#b4(c, e, gE?.subagents)) this.#o.emitRuntimeSnapshot();
      if (v && !this.#d3(c, e)) this.#R(cO, d);
      this.#p.send({
        action: "prune",
        turnId: e,
        keep: [...he],
      });
      for (const a of I.messages) {
        if (this.#G<bu>(bV, a.id) !== e || a.status !== "streaming") continue;
        a.status = am(U || X || fY || gD || Q || N ? bZ : f);
        al(a, a.status);
      }
      this.#a0(I.messages, e);
      this.#P(bV, e);
      if (X) {
        const a = h?.acted ? (yield* gn).workSteps : "";
        yield* this.#d4(c, d, e, I, X.deliveries, undefined, undefined, X.continuations, a);
        yield* this.#m.reached(c, eI, l);
        this.#o.scheduleDrain(c);
        return;
      }
      if (N) {
        yield* this.#d$(c, d, e, I, J, yield* gn);
        return;
      }
      if (W) {
        yield* this.#d5(I, V);
        yield* this.#d4(
          c,
          d,
          e,
          I,
          J.filter((a) => !V.includes(a)),
          T ? yield* gn : undefined,
          h?.failureReports,
        );
        yield* this.#m.reached(c, eI, l);
        this.#o.scheduleDrain(c);
        return;
      }
      if (_ && (fY || gD) && Y !== null) {
        if (fY && this.#cY(c, d, _)) this.#o.emitError(bG, _.message, c, _.context, _.link);
        else
          this.#o.emitFailure?.({
            code: bG,
            agentId: c,
            ..._.context,
          });
        const a = fY ? ib : J;
        this.#D("5", {
          $36: a.map(({ delivery: a }) => ({
            deliveryId: a.id,
            failedKey: Y,
            causeCode: _.context.causeCode,
            channelTask: Z,
            teammateReply: teammateReply(a),
          })),
        });
        if (fY) yield* this.#d5(I, ia);
        const b = fY || (hd && ha),
          f = b ? yield* this.#dn(c, l, _) : null;
        yield* this.#d4(
          c,
          d,
          e,
          I,
          a,
          (fY && (D || x.length > 0)) || (gD && !y) ? yield* gn : undefined,
          h?.failureReports,
        );
        if (b) yield* this.#dp(c, l, _, f);
        if (G) yield* this.#d6(c, d, h.client.provider);
        if (G && E) this.#cX(c, k);
        this.#o.scheduleDrain(c);
        return;
      }
      if (_ && Y !== null && ((y && L && this.#o.mayFailOver(c)) || (Z && ha) || ic))
        yield* this.#dp(c, l, _, yield* this.#dn(c, l, _));
      if (_) this.#a8(c, d, _, f === "failed" && !q);
      if (eg && Q)
        this.#o.emitFailure?.({
          code: bG,
          agentId: c,
          ...eg.context,
        });
      else if (eg && f === "failed" && !_) this.#a8(c, d, eg);
      if (q) yield* this.#m.reached(c, eI, l);
      else if (f === "completed") yield* this.#m.completed(c, l);
      let go = U && O;
      for (const { delivery: a } of go ? J : []) {
        if (yield* this.#o.requeueChannelDelivery(a.id)) continue;
        go = false;
        break;
      }
      const fb = go || Q ? bZ : f,
        gF = !L && this.#d.channelForThread(I.threadId) === null;
      if (gF && fb === "failed") this.#I(bX, c, e);
      else if (gF) this.#K(bX, c);
      const ft = n ?? p ?? ej;
      if (o) yield* this.#o.dropRefusedSession(c, d);
      if (o || p !== null) {
        const a =
          p === null || ep === undefined
            ? undefined
            : {
                causeCode: "content_blocked" as const,
                provider: ep,
                model: l,
                turnId: e,
              };
        if (P !== null && ft !== undefined) {
          this.#o.emitFailure?.({
            code: bG,
            agentId: c,
            causeCode: ap(ft),
            ...a,
          });
          this.#o.taskFailed(P, ft);
        } else this.#o.emitError(bG, ft, c, a);
      }
      if (G) yield* this.#d6(c, d, h.client.provider, failedTurnImages(J));
      if (G && E) this.#cX(c, k);
      if (J.some((a) => a.delivery.sender.kind === "agent")) {
        const c = this.#dV(J),
          d = ae.operations.dropPlaceholderAnswersNative(
              I.messages.map((a) => ({
                ...h$(a),
                hasLetterNumber: /[\p{L}\p{N}]/u.test(a.text),
                isFiller: c && ag.isFillerAnswer(a.text),
              })),
              e,
              c,
            );
        for (const c of [...d].sort((a, b) => b - a)) I.messages.splice(c, 1);
      }
      const ga = aU.latestTurnAnswer(I.messages, e)?.text,
        ig = (a: bI) => !this.#d.isExecutionThread(I.threadId) && this.#d7(c, e, a, J, ga),
        gb = fb === "completed" && eo === undefined,
        ih = gb && eq && ag.writesNoAnswer(I, e) && this.#c4(I, e, J),
        f1 = gb && (this.#dc(h?.continues, J) || this.#c0(c, I.threadId, J, eq, ig) || ih),
        gG = gb && h?.acted === false && ag.writesNoAnswer(I, e) && this.#c6(J);
      if (gG) dropEmptyAttempts(I.messages, e);
      const fu =
          gG ||
          (gb &&
            (f1
              ? ag.settleQuietRoutineTurn(I, e, eq || h_(J, I, e), h?.client.provider ?? this.#a.get(c)?.provider)
              : eH
                ? ag.settleQuietChannelTurn(I, e)
                : !O &&
                  J.every(({ delivery: a }) => a.sender.kind !== "routine") &&
                  ag.dropNoUpdateAnswers(I, e))),
        gH = gb && h?.unprompted === true && J.length === 0 && h.continues.length > 0;
      if ((fu && f1) || gH)
        this.#p.send({
          action: kr,
          event: {
            kind: bL,
            turnId: e,
            quiet: Boolean(fu && f1),
            followUp: gH,
          },
        });
      if (fu && f1 && J.some(({ delivery: a }) => a.sender.kind === "routine")) this.#o.routineRunEndedQuiet?.(e);
      if (!fu) this.#S(bQ, e);
      const fd = aU.latestTurnAnswer(I.messages, e),
        gI =
          fd !== undefined &&
          J.some(({ delivery: a }) => a.sender.kind === "routine") &&
          ag.isNoUpdateAnswer(fd.text),
        hf = J[0]?.delivery.id;
      if (v && hf && fb === "completed" && !fu && !gI && fd) yield* this.#o.routineAnswered(c, hf, fd.text);
      const hg: bN =
          fb === "completed" &&
          eo === undefined &&
          h !== undefined &&
          !gG &&
          !O &&
          !v &&
          (!L || P !== null) &&
          !this.#b.awaitsTeammate(
            c,
            P,
            new Set([
              e,
              ...J.flatMap(({ resumeAfterUsageLimit: a, planContinuation: b }) => [
                ...(a?.previousTurnIds ?? []),
                ...(b?.turnIds ?? []),
              ]),
            ]),
          )
            ? this.#a4(c, P, e, J, fd?.text)
            : "no",
        gc: bN =
          hg !== "no" &&
          (eU ||
            (h?.startedBackgroundWork === true &&
              (yield* (h.client.wakesAfterBackgroundWork?.(d) ?? aa.succeed(false)).pipe(
                aa.orElseSucceed(() => false),
              ))))
            ? "no"
            : hg,
        gJ = gc !== "no" && (this.#b.awaitsTeammate(c, P, null) || this.#b5(c, P) || this.#o.awaitsChannelResult(c, P)),
        hh = br.continuationPlan(I.messages.find((a) => a.id === `${e}:plan`)?.plan ?? null, eP),
        gd = j?.steps.filter((a) => a.kind === "tool") ?? [],
        gK = gc === "no" ? null : this.#b8(c, J),
        gL = [e, ...J.flatMap(({ planContinuation: a }) => a?.turnIds ?? [])],
        hi = fd !== undefined || I.messages.some((a) => a.turnId === e && showsOutput(a));
      if (hi) this.#O(ck, gL);
      const gM = hi ? undefined : this.#de(gL),
        gp = fd?.text ?? (gM !== undefined && gd.length > 0 ? "" : undefined),
        hj: bN =
          gp === undefined ||
          this.#o.checkFinish === undefined ||
          (gd.length === 0 && !br.leavesWorkUndone(gp) && !gJ && gK === null)
            ? "no"
            : gc,
        f2 =
          gc === "no" || (gc === "only" && hj === "no")
            ? null
            : this.#n.consider({
                agentId: c,
                taskId: P,
                deliveryIds: K,
                plan: hh,
                earlierPlan: br.earlierPlanOf(I.messages, e),
                answer: fd?.text,
                finishCheck: hj,
                nextStep: !gJ,
                origin: gK?.delivery.id,
                worked: gd.length > 0,
                evidence: gd.map((a) => (a.endedAt === null ? null : (i.get(a.id)?.evidence ?? null))),
              }),
        hk =
          f2?.kind === "check" && gp !== undefined
            ? yield* this.#cQ(c, P, e, I, J, gd, i, hh, gp, f2.continuations, f2.earlierGaps, gJ, gK)
            : null,
        f3 = f2?.kind !== "check" ? f2 : hk === null ? null : this.#n.afterFinishCheck(c, P, hk),
        e3 = Q ?? (f3 && f3.kind !== "stopped" && f3.kind !== "limitReached" ? f3 : null),
        ii = f3?.kind === "stopped",
        ij = f3?.kind === "limitReached";
      if (!e3) {
        this.#n.cancel(c, P ?? (this.#b6(c, d) === bq.MESSAGING_LANE ? bq.MESSAGING_LANE : null));
        this.#O(ck, gL);
        if (fb === "completed" && gM !== undefined && !this.#o.turnStopped(c, P, e)) this.#dd(c, e, gM, I.messages);
      }
      const ge = `${c}\u0000${k}`;
      if (J.length > 0) {
        const a = e3
            ? null
            : turnRules("deliveryOutcome", {
                status: fb,
                hasFailure: Boolean(ft),
                hasNotice: eo !== undefined,
                sessionRefused: o,
                limited: q,
                tokenRefused: z,
                temporaryCause: eA !== undefined && hX.has(eA),
                deliveries: J.map(({ delivery: a, channelId: b }) => ({
                  sender: a.sender.kind,
                  channel: b !== undefined,
                })),
              }),
          f: by[] = [];
        for (const [b, d] of J.entries()) {
          this.#D("4", {
            $n: d.delivery.id,
          });
          if (a === null) {
            yield* this.#b.requeueForPlan(d.delivery.id, e).pipe(ee);
            continue;
          }
          const f = a.reasons[b] === "failure" ? ft : a.reasons[b] === "notice" ? eo : undefined;
          yield* this.#b
            .markTerminal(d.delivery.id, a.status, f === undefined ? null : this.#o.redactMcp(f))
            .pipe(ee);
          this.#c.syncDeliveryMessage(I, d.delivery.id);
        }
        if (a?.status === "completed" && !this.#d.isExecutionThread(I.threadId)) {
          const a = fu ? ga : fd?.text,
            b = (d: bu | bw) => {
              if (a !== undefined) return "";
              const b = (a: bu) => aq(this.#o.redactMcp(a)),
                c = j?.steps.filter((a) => a.kind === "tool") ?? [],
                g = I.messages
                  .filter((a) => a.author === "assistant" && a.turnId === e)
                  .flatMap((a) => a.attachments ?? [])
                  .map((a) => b(a.name)),
                f = c.slice(-h0),
                h = turnRules("noteLines", {
                  steps: f.map((a) => b(a.command ?? a.text ?? "")),
                  files: g,
                  subagents: (gE?.subagents ?? []).filter((a) => a.status === "running").map((a) => b(a.title)),
                });
              return ae.operations.noResultNoteNative({
                  stepCount: c.length,
                  failedCount: c.filter((a) => a.failed).length,
                  shownSteps: f.map((a, b) => ({
                    line: h.steps[b] ?? "",
                    endedAtNull: a.endedAt === null,
                    failed: a.failed === true,
                  })),
                  fileLines: h.files,
                  runningTitles: h.subagents,
                  withoutEvidence: d,
                });
            },
            d = b(null);
          for (const g of J) {
            if (yield* this.#d8(c, e, g, J, a, a === undefined && this.#dW(c, g) ? b(h2) : d)) f.push(g);
          }
          yield* this.#d9(c, e, J, a ?? d);
        }
        if (f.length > 0)
          this.#J(cg, ge, {
            turnIds: [e],
            requests: f,
            ...(h?.startedBackgroundWork
              ? {
                  interim: true as const,
                }
              : {}),
          });
        else this.#K(cg, ge);
        if (a && a.status !== "completed") {
          for (const { delivery: b } of J) yield* this.#ea(c, b.id, a.temporary);
          const d = a.status === "failed" && ft ? this.#o.redactMcp(ft) : null,
            g = ae.operations.endedTaskReportNoteNative(d, a.missingReason);
          yield* this.#d9(c, e, J, g);
        }
        for (const { delivery: a } of J) if (a.sender.kind === "agent") this.#o.scheduleDrain(a.sender.agentId);
      } else if (h?.unprompted && fb === "completed" && !e3 && !eq && ga?.trim()) {
        const a = this.#G<{
          turnIds: readonly bu[];
          requests: readonly by[];
          interim?: true;
        }>(cg, ge);
        if (a && (h.continues.length === 0 || h.continues.some((b) => a.turnIds.includes(b)))) {
          const b: by[] = [];
          for (const d of a.requests) if (yield* this.#eb(c, e, d, ga)) b.push(d);
          if (b.length > 0)
            this.#I(cg, ge, {
              turnIds: [...a.turnIds, e],
              requests: b,
              ...(h.startedBackgroundWork
                ? {
                    interim: true as const,
                  }
                : {}),
            });
          else this.#K(cg, ge);
        }
      }
      if (fd && !gI && !this.#d.isExecutionThread(I.threadId)) {
        yield* this.#a.updatePreview(c, fd.text).pipe(ee);
        this.#o.emit({
          type: "agents-changed",
          agents: this.#o.listAgents(),
        });
      }
      if (fb === "completed" && fd && !fu && !gI) {
        const a = aV(fd.text);
        if (a.length > 0) yield* this.#o.attachAnswerFiles(c, I, fd, a);
      }
      const hl =
        j && fu && f1 && J.some(({ delivery: a }) => a.sender.kind === "routine") && aL(I.messages, e) === undefined
          ? ag.quietRunStepsMessage(e, j, eN)
          : null;
      if (hl) I.messages.push(hl);
      if (j) this.#d1(I.messages, c, e, j);
      const hm = aB(e, s, (a) => this.#o.redactMcp(a));
      if (hm) I.messages.push(hm);
      if (u) I.messages.push(au(e, u));
      const gf = h?.client.provider,
        ik =
          gf !== undefined &&
          ft ===
            ab("error.provider.signInExpired", {
              provider: ah(gf),
            }),
        gN = gf ?? this.#a.get(c)?.provider,
        f4 = eX("1", {
          $37: fb,
          $0B: fu,
          $2l: f1,
          $2H: gH,
          $1h: e3 !== null,
          $1E: ii,
          $1i: ij,
          $2I: go,
          $38: gF,
          $o: v,
          $0X: this.#o.inMessagingLane(c, k),
          $0t: J.length,
          $0u: I.messages.some((a) => a.turnId === e),
          $0Y: ik,
          $0v: gN !== undefined,
          $0Z: Boolean(ga?.trim()),
          $06: J.every(({ delivery: a }) => a.sender.kind === "user"),
          $1d: q,
        });
      const hn = turnRules("endNotice", {
        turnId: e,
        continuation: e3?.kind ?? null,
        systemKey: af(f4.systemKey) ? f4.systemKey : null,
        stopped: f4.stoppedNotice === true,
        stoppedSuffix: aU.PLAN_STOPPED_ID_SUFFIX,
      });
      if (hn)
        I.messages.push({
          id: hn.id,
          author: cF,
          source: cF,
          status: bL,
          createdAt: new Date().toISOString(),
          itemType: hn.continuationLine ? aU.PLAN_CONTINUATION_ITEM_TYPE : aU.NO_ANSWER_NOTICE_ITEM_TYPE,
          text: ab(END_NOTICE_KEYS[hn.notice], { current: e3?.current ?? 0, limit: e3?.limit ?? 0 }),
        });
      if (f4.turnFailure === true && gN !== undefined)
        I.messages.push(h3(e, this.#o.redactMcp(_?.message ?? eg?.message ?? ft ?? ""), gN));
      if (f4.signInFailure === true && gf !== undefined && ft !== undefined)
        I.messages.push({
          id: `${e}:sign-in-failure`,
          author: cF,
          source: cF,
          status: bL,
          createdAt: new Date().toISOString(),
          itemType: `${aU.SIGN_IN_FAILURE_ITEM_TYPE_PREFIX}${gf}`,
          text: ft,
        });
      this.#a0(I.messages, e);
      this.#S(cE, e);
      this.#d.emitConversation(I, jn, {
        turnId: e,
        status: fb,
      });
      if (J.length > 0) {
        try {
          this.#c.emitQueue(c);
        } catch (a) {
          this.#o.emitError(cA, a, c);
          this.#c.retryDeliveryReconciliation(c);
        }
      }
      const il = !fu && !e3 && !L && !O && !v && this.#b9(c, fb, J);
      this.#o.emit({
        type: jo,
        agentId: c,
        threadId: k,
        turnId: e,
        status: fb,
        origin: J[0]?.delivery.sender.kind ?? kc,
        ...(fu
          ? {
              quiet: true as const,
            }
          : {}),
        ...(e3
          ? {
              continues: true as const,
            }
          : {}),
        ...(il
          ? {
              answersUser: true as const,
            }
          : {}),
      });
      if (f2?.kind === "check") this.#o.emitRuntimeSnapshot();
      if (!O && !v) {
        const a = fb === "completed" && !fu && !e3 && J.every(({ delivery: a }) => a.sender.kind !== "routine"),
          b = s.some((a) => a.action !== "notChanged"),
          d = L ? I.threadId : null;
        yield* this.#o.conversationTurnEnded(c, d, a, b);
      }
      if (H) yield* this.#j.request(c, d);
      else this.#o.scheduleDrain(c);
    },
    aa.uninterruptible,
    (a, b, c, d, e, _preRemovedRunning) =>
      aa.suspend(() => {
        if (this.#Q(bU, d) || this.hasEnded(d)) return aa.void;
        return a.pipe(
          aa.onError((f) =>
            aa.andThen(
              aa.sync(() => this.#j.dropReservation(b, c, d)),
              bc.hasInterruptsOnly(f) ? aa.void : this.settleOrphanedTurn(b, c, d, e === "failed" ? kM : bZ),
            ),
          ),
          aa.ensuring(
            aa.andThen(
              aa.sync(() => {
                this.#S(bU, d);
                this.#S(bQ, d);
              }),
              () => this.#b1(c, this.#S(cO, c)),
            ),
          ),
        );
      }),
  );
  readonly settleOrphanedTurn = aa.fn("TurnLifecycle.settleOrphanedTurn")(function* (
    this: bA,
    a: bu,
    b: bu | bw,
    c: bu,
    d: "failed" | "interrupted",
  ) {
    const e = (l: bc.Cause<bK>) => aj(l, (m) => this.#o.emitError(ca, m, a));
    this.#du(c);
    const f = this.#x.get(c),
      g = f?.threadId ?? b;
    if (f) this.#a3(c, f);
    this.#a9(a, c);
    this.#x.delete(c);
    this.#K(cL, c);
    this.#p.send({
      action: jX,
      turnId: c,
    });
    this.#K(bH, c);
    this.#S("quietEmptyAnswers", c);
    this.#a6(c);
    this.#dZ(c);
    this.#g.dropTurn(a, c);
    const h = this.#t.take(c, new Date().toISOString());
    this.#a7(this.#u.finishTurn(c));
    this.#a_(jr, c);
    const i = yield* en(() => this.#b.findDeliveriesByTurn(a, c)).pipe(aa.catchCause((n) => e(n).pipe(aa.as([]))));
    for (const { delivery: o } of i) yield* this.#b.markTerminal(o.id, d, null).pipe(ee, aa.catchCause(e));
    const j = this.#d.snapshotWithTurn(a, c),
      k = yield* en(() => {
        if (
          !j &&
          i.length === 0 &&
          (b === null || this.#a.database.readActiveTurnId(a, this.#d.publicThreadId(a, b)) !== c)
        )
          return null;
        const p = j ?? this.#d.ensureSnapshot(a, b),
          q = p.threadId;
        if (!q) return null;
        const r = structuredClone(p),
          s = new Set<bu>(),
          t = am(d),
          u = new Date().toISOString();
        for (const x of r.messages) {
          if (x.status !== "streaming") continue;
          if (x.turnId !== c && this.#G<bu>(bV, x.id) !== c) continue;
          bo.stopRunningSubagents(x.subagents, u, {
            background: false,
          });
          if (x.subagents && this.#b4(a, c, x.subagents)) this.#o.emitRuntimeSnapshot();
          x.status = t;
          al(x, t);
          s.add(x.id);
        }
        for (const { delivery: y } of i) {
          this.#c.syncDeliveryMessage(r, y.id);
          s.add(y.id);
        }
        const v = h && this.#d1(r.messages, a, c, h);
        if (v) s.add(v.id);
        const w = this.#a0(r.messages, c);
        if (r.activeTurnId === c) r.activeTurnId = null;
        return {
          closed: r,
          publicThreadId: q,
          changedIds: s,
          removedMessageIds: w,
        };
      }).pipe(aa.catchCause(e));
    if (k) {
      const z = yield* aa.result(
        this.#a.database.persistConversationChangesAsync({
          agentId: a,
          threadId: k.publicThreadId,
          activeTurnId: k.closed.activeTurnId,
          changedMessages: k.closed.messages.filter((A) => k.changedIds.has(A.id)),
          removedMessageIds: k.removedMessageIds,
          eventType: jn,
          detail: {
            turnId: c,
            status: d,
          },
        }),
      );
      if (bn.isFailure(z))
        yield* e(
          bc.fail(
            new TurnOperationFailed({
              cause: z.failure,
            }),
          ),
        );
      else {
        k.closed.revision = z.success;
        yield* en(() => {
          this.#d.setSnapshot(a, k.closed);
          this.#d.publishConversation(k.closed);
          this.#o.emit({
            type: jo,
            agentId: a,
            threadId: k.publicThreadId,
            turnId: c,
            status: d,
            origin: i[0]?.delivery.sender.kind ?? kc,
          });
        }).pipe(aa.catchCause(e));
      }
    }
    this.#P(bV, c);
    this.#S(cE, c);
    if (g && this.#d.isRoutineSession(g)) yield* this.#b1(g, !this.#d3(a, c));
    yield* en(() => this.#c.emitQueue(a)).pipe(aa.catchCause(e));
    yield* en(() => {
      for (const { delivery: B } of i) if (B.sender.kind === "agent") this.#o.scheduleDrain(B.sender.agentId);
      this.#o.scheduleDrain(a);
    }).pipe(aa.catchCause(e));
  }, aa.uninterruptible);
  forgetImageLimit(a: bu, b: bu): void {
    this.#D("a", {
      $k: `${a}\u0000${b}`,
    });
  }
  #d0(a: fl | bw, b: bu, c: bu | bz): void {
    if (a === null) return;
    this.#D("u", {
      $k: a.key,
      $3I: a.model,
      $r: b,
      $1V: b === "failed" && c !== undefined && bt.isImageCountDiagnostic(c),
    });
  }
  readonly #d6 = aa.fn("TurnLifecycle.dropFailingSession")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: fF["provider"],
    d: readonly bu[] = [],
  ) {
    eE.warn("A provider session cannot answer; OpenBot opens a new one.", {
      provider: c,
      images: d.length,
    });
    yield* this.#o.dropRefusedSession(a, b, d);
  });
  #dZ(a: bu): void {
    this.#p.send({
      action: "end",
      turnId: a,
      limit: hG,
    });
  }
  readonly #d_ = aa.fn("TurnLifecycle.dropSafetyBlockedTurn")(function* (
    this: bA,
    a: eF,
    b: fF | bw,
    c: bu,
    d: bu,
    e: bu,
  ) {
    const f =
      b !== null &&
      (yield* b
        .request(
          "thread/revert",
          {
            threadId: c,
            beforeTurnId: d,
          },
          ao.decodeRecordResponse,
          hN,
        )
        .pipe(
          aa.as(true),
          aa.catch((g) => {
            eE.warn("A provider kept a turn that its safety check blocked.", {
              provider: b.provider,
              error: this.#o.redactMcp(String(g.cause ?? g.message)),
            });
            return aa.succeed(false);
          }),
        ));
    return gY(a, e, f);
  });
  #a9(a: bu, b: bu): void {
    const c = this.#L<eF>("safetyBlockedTurns", b),
      d = c.found && c.value !== null ? c.value : undefined;
    if (!d) return;
    this.#o.emitError(bG, gY(d, this.#G<bu>(cs, b) ?? "", false), a, {
      causeCode: "content_blocked",
      provider: d,
      turnId: b,
    });
  }
  readonly #d$ = aa.fn("TurnLifecycle.retryRefusedTurn")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: bu,
    d: bE,
    e: readonly by[],
    f?: bO,
  ) {
    this.#D("6", {
      $b: e.map(({ delivery: g }) => g.id),
    });
    yield* this.#d4(a, b, c, d, e, f);
    yield* this.#o.dropRefusedSession(a, b);
    this.#o.scheduleDrain(a);
  }, aa.uninterruptible);
  readonly #d5 = aa.fn("TurnLifecycle.closeAnswered")(function* (this: bA, a: bE, b: readonly by[]) {
    for (const { delivery: c } of b) {
      this.#D("4", {
        $n: c.id,
      });
      yield* this.#b.markTerminal(c.id, bL, null).pipe(ee);
      this.#c.syncDeliveryMessage(a, c.id);
    }
  }, aa.uninterruptible);
  readonly #d4 = aa.fn("TurnLifecycle.requeueTurn")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: bu,
    d: bE,
    e: readonly by[],
    f?: bO,
    g?: ReadonlySet<bu>,
    h?: ReadonlyMap<bu, bO>,
    q = "",
  ) {
    const i = this.#d.publicThreadId(a, b),
      j = this.#a$(a, b) !== null && this.#d.channelForThread(i) === null ? i : null,
      k = ae.requeueRecoveryNative(c, d.messages, e, f, g, h, q);
    for (const l of k.remove) d.messages.splice(l, 1);
    for (const { deliveryId: m, continuation: n, finished: o } of k.entries) {
      yield* this.#b.requeueRefused(m, n, o).pipe(ee);
      this.#c.syncDeliveryMessage(d, m);
      if (j)
        this.#J(cd, m, {
          agentId: a,
          threadId: j,
        });
    }
    this.#d.emitConversation(d, jn, {
      turnId: c,
      status: bZ,
    });
    try {
      this.#c.emitQueue(a);
    } catch (p) {
      this.#o.emitError(cA, p, a);
      this.#c.retryDeliveryReconciliation(a);
    }
    this.#o.emit({
      type: jo,
      agentId: a,
      threadId: this.#d.publicThreadId(a, b),
      turnId: c,
      status: bZ,
      origin: e[0]?.delivery.sender.kind ?? kc,
    });
  }, aa.uninterruptible);
  #dr(a: bu, b: bv, d = b, e = false): void {
    const c = this.#x.get(a);
    if (!c) return;
    c.produced = true;
    if (b) c.acted = true;
    if (b && !e) c.workedBesidesReaction = true;
    if (d) c.firstOutputAt ??= Date.now();
  }
  readonly #dw = aa.fn("TurnLifecycle.associateStartedTurn")(function* (this: bA, a: bu, b: bu | bw, c: bu, d: bE) {
    const e = yield* en(() => this.#b.startingDeliveriesForAgent(a, b));
    if (e.length === 0) return;
    yield* aa
      .gen(
        {
          self: this,
        },
        function* () {
          for (const { delivery: f } of e) {
            yield* this.#b.markRunning(f.id, c).pipe(ee);
            yield* en(() => this.#c.syncDeliveryMessage(d, f.id));
          }
          yield* en(() => this.#c.emitQueue(a));
        },
      )
      .pipe(aa.catch((g) => aa.sync(() => this.#o.emitError(bT, g.cause, a))));
  }, aa.uninterruptible);
  readonly #dG = aa.fn("TurnLifecycle.requeueUnreadSteers")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: bu,
    d: readonly bu[],
  ) {
    const e = fK(
      eX("v", {
        $p: d,
        $39: d.map((f) => this.#b.steeredIntoOtherWork(f)),
      }).ids,
    );
    if (e.length === 0) return;
    for (const g of e)
      yield* this.#b.restoreUnsteered(g, c).pipe(aa.catch((h) => aa.sync(() => this.#o.emitError(bT, h.cause, a))));
    yield* en(() => {
      const i = new Set(
        fK(
          eX("w", {
            ids: e,
            $1W: e.map((k) => this.#b.getDelivery(k)?.delivery.status === "queued"),
          }).restored,
        ),
      );
      if (i.size === 0) return;
      const j = this.#d.ensureSnapshot(a, this.#d.publicThreadId(a, b));
      for (let l = j.messages.length - 1; l >= 0; l -= 1) {
        if (i.has(j.messages[l]?.id ?? "")) j.messages.splice(l, 1);
      }
      this.#c.syncMailboxMessages(j);
      this.#c.emitQueue(a);
    }).pipe(aa.catchCause((m) => aj(m, (n) => this.#o.emitError(ca, n, a))));
  });
  #ea(a: bu, b: bu, c: bv): aa.Effect<void> {
    return this.#b
      .answerFailedRequest(
        b,
        (d) => this.#o.taskOpen(d),
        (e) => this.#a.has(e),
        false,
        c,
      )
      .pipe(
        aa.match({
          onFailure: (f) => this.#o.emitError("failed_request_answer_failed", f.cause, a),
          onSuccess: (g) => {
            if (g) this.#c.emitQueue(g);
          },
        }),
      );
  }
  #d7(a: bu, b: bu, c: bI, d: readonly by[], e: bu | bz): bv {
    if (c.sender.kind !== "agent") return false;
    const f = c.messageId,
      g = this.#b.chainOriginAgentId(f),
      h = c.sender.agentId;
    if (!this.#a.has(h)) return false;
    const i = new Set(
      d
        .filter(
          ({ delivery: j }) => j.sender.kind === "agent" && j.sender.agentId === h && this.#b.expectsReply(j.messageId),
        )
        .map(({ delivery: k }) => k.messageId),
    );
    return !(
      !g ||
      g === a ||
      !this.#b.expectsReply(f) ||
      this.#b.hasReplyFrom(a, f) ||
      this.#b.heldByTask(a, f) ||
      this.#b.hasAgentReplyOrRequestFromTurnTo(a, b, h, i) ||
      (e === undefined && this.#b.hasRequestFromTurn(a, b)) ||
      this.#b.steeredIntoOtherWork(c.id)
    );
  }
  readonly #d8 = aa.fn("TurnLifecycle.relayAgentResult")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: by,
    d: readonly by[],
    e: bu | bz,
    f: bu,
  ) {
    if (!this.#d7(a, b, c.delivery, d, e)) return false;
    if (c.delivery.sender.kind !== "agent") return false;
    yield* this.#ec(a, b, c.delivery.messageId, c.delivery.sender.agentId, e ?? f);
    return true;
  });
  readonly #eb = aa.fn("TurnLifecycle.relayLaterResult")(function* (
    this: bA,
    a: bu,
    b: bu,
    { delivery: c }: by,
    d: bu,
  ) {
    if (c.sender.kind !== "agent" || !this.#a.has(c.sender.agentId)) return false;
    if (this.#b.hasAgentMessageFromTurnTo(a, b, c.sender.agentId, new Set())) return false;
    yield* this.#ec(a, b, c.messageId, c.sender.agentId, d);
    return true;
  });
  readonly #d9 = aa.fn("TurnLifecycle.relayTaskResults")(function* (this: bA, a: bu, b: bu, c: readonly by[], d: bu) {
    const e = new Set(
        c.flatMap(({ delivery: i, senderTaskId: j }) =>
          j && i.sender.kind === "agent" && i.sender.agentId === a ? [j] : [],
        ),
      ),
      f = new Set([...e].filter((k) => !this.#b.taskStillWorks(a, k))),
      g = new Set([...f].flatMap((l) => this.#b.requestsHeldByTask(a, l))),
      h = new Set(c.map(({ delivery: m }) => m.messageId));
    for (const n of g) {
      const o = this.#b.requestSenderAgentId(n);
      if (
        !o ||
        !this.#a.has(o) ||
        this.#b.hasReplyFrom(a, n) ||
        this.#b.hasAgentMessageFromTurnTo(a, b, o, h) ||
        this.#b.heldByTask(a, n, f)
      )
        continue;
      yield* this.#ec(a, b, n, o, d);
    }
  });
  readonly #ec = aa.fn("TurnLifecycle.sendResult")(function* (this: bA, a: bu, b: bu, c: bu, d: bu, e: bu) {
    const f = this.#b.answerTaskId(a, c, [d]),
      g = f && this.#o.taskOpen(f) ? f : undefined,
      h = yield* this.#b
        .enqueue({
          sender: {
            kind: kF,
            agentId: a,
          },
          requesterIds: this.#b.requesterIds(c),
          recipientAgentIds: [d],
          text: e,
          replyToMessageId: c,
          ...(g
            ? {
                taskId: g,
              }
            : {}),
          expectsReply: false,
          idempotencyKey: `${bq.AUTO_RESULT_KEY_PREFIX}${b}:${c}`,
        })
        .pipe(ee),
      i = this.#d.snapshotToUpdate(a);
    if (i) {
      this.#c.syncMailboxMessages(i);
      this.#d.emitConversation(i);
    }
    for (const j of h.deliveries) yield* this.#o.steerAgentMessage(d, j.id);
    this.#c.emitQueue(d);
    this.#o.scheduleDrain(d);
  }, aa.uninterruptible);
  #dv(a: bu, b: bu, c: fF) {
    const d = this.#a.get(a);
    if (!d) return undefined;
    const e =
      this.#a.database
        .listProviderSessions(this.#d.publicThreadId(a, b))
        .find((f) => f.externalSessionId === b && f.provider === c.provider) ??
      (this.#d.isRoutineSession(b)
        ? {
            id: `routine:${b}`,
            provider: c.provider,
            createdAt: new Date().toISOString(),
          }
        : undefined);
    return e
      ? {
          agent: d,
          session: e,
        }
      : undefined;
  }
  readonly #dz = aa.fn("TurnLifecycle.recordSkillLoads")(function* (
    this: bA,
    a: bu,
    b: bu,
    c: bu,
    d: bu,
    e: bu | bw,
    f: readonly fX[],
    g: fF,
  ) {
    const h = this.#dv(a, b, g);
    if (!h) return;
    const i: (bx | bw)[] = [];
    for (const p of f)
      i.push(
        yield* aW(p, {
          cwd: e,
          workspace: h.agent.workspacePath ?? null,
          provider: h.session.provider,
        }),
      );
    const j = this.#dv(a, b, g);
    if (!j) return;
    const { agent: k, session: l } = j,
      m = this.#a.database.usage,
      n = m.turnModel(k.id, l.id, c) ?? k.model,
      o = new Date().toISOString();
    try {
      for (const [q, r] of f.entries())
        m.recordSkillLoad({
          agentId: k.id,
          sessionId: l.id,
          turnId: c,
          itemId: d,
          provider: l.provider,
          model: n,
          skill: r.skill,
          tokens: i[q] ?? null,
          occurredAt: o,
        });
    } catch {
      this.#o.emitError(fP, new Error(cG), a);
    }
  });
  readonly #dC = aa.fn("TurnLifecycle.applyItem")(function* (this: bA, a: bu, b: bu, c: bu, d: ao.ThreadItem, e: bv) {
    const f = this.#p.value({
        action: kT,
        turnId: c,
        id: af(d.id) ? d.id : null,
        user: d.type === "userMessage",
      }),
      g = e ? aZ.toolUsage(d) : null;
    if (g)
      this.#o.emitToolUsage({
        ...g,
        agentId: a,
        turnId: c,
      });
    if (yield* this.#k.handleItem(a, b, c, d, e)) return;
    const h = aZ.toolProgressText(d, e),
      i = this.#x.get(c),
      j = i?.openTools,
      k = eX("7", {
        $1e: j !== undefined,
        $1X: aZ.isToolItem(d),
        $0g: e,
        id: af(d.id) ? d.id : null,
        $2m: j ? [...j] : [],
      });
    if (j && i && k.trackTool === true && af(d.id)) {
      i.toolsSinceCompaction.add(d.id);
      j.clear();
      for (const q of fK(k.openTools)) j.add(q);
    }
    const l = k.lastToolClosed === true,
      m = e ? aZ.toolFailureText(d, (r) => this.#o.redactMcp(r)) : null;
    this.#ed(c, d, e, h, m);
    if (h) {
      const s = aZ.toolActivity(d, e);
      this.#dH(a, this.#d.publicThreadId(a, b), c, h, s, m);
      return;
    }
    if (l) {
      this.#dH(a, this.#d.publicThreadId(a, b), c, ab("status.agent.toolResultReviewing"), "reviewing");
      return;
    }
    if (e && d.type !== "agentMessage" && af(d.id)) {
      const t = this.#u.finish(d.id);
      if (t) this.#dt(t);
    }
    if (d.type !== "agentMessage" || !af(d.id)) return;
    const n = this.#d.ensureSnapshot(a, b);
    let o = this.#T<em>(bF, c, d.id)?.message ?? n.messages.find((u) => u.id === d.id);
    const p = o === undefined;
    if (!o) {
      o = ak(d.id, c);
      n.messages.push(o);
    }
    if (af(d.text)) o.text = this.#u.complete(d.id, d.text);
    if (af(d.phase)) o.itemType = d.phase;
    o.status = e ? bL : kg;
    this.#I(bV, d.id, c);
    if (f && e && isReplyAnswer(o)) this.#dP(a, n, c, d.id);
    if (this.#ds(a, b, b, c, n, o, p)) return;
    this.#d.emitConversation(n);
  });
  #dD(a: bu, b: bu, c: bu, d: cb): void {
    const e = this.#d.ensureSnapshot(a, b),
      f = `${c}:plan`;
    let g = e.messages.find((k) => k.id === f);
    if (!g) {
      g = ak(f, c);
      e.messages.push(g);
    }
    const h = aU.conversationPlanStep(g.plan);
    g.itemType = aU.CONVERSATION_PLAN_ITEM_TYPE;
    g.text = aU.conversationPlanText(d);
    g.plan = d;
    g.status = kg;
    this.#I(bV, f, c);
    this.#d.emitConversation(e);
    const i = aU.conversationPlanStep(d),
      j = ae.operations.planStepDecisionNative.from(h?.current ?? null, i?.current ?? null, h?.total ?? null, i?.total ?? null);
        if (j.emitRuntime === true) this.#o.emitRuntimeSnapshot();
  }
  #b3(a: bu, b: bu, c: bu, d: bS[]): void {
    const e = this.#d.ensureSnapshot(a, b),
      f = `${c}:subagents`,
      g = e.messages.find((o) => o.id === f),
      h = !g && !this.#x.has(c) ? this.#a.database.readConversationMessages(a, e.threadId, [f])[0] : undefined,
      i = (g ?? h)?.subagents,
      j = ae.operations.applySubagentsDecisionNative({
          messageFound: g !== undefined,
          runningHasTurn: this.#x.has(c),
          storedPresent: h !== undefined,
          noRunningForAgentThread: ![...this.#x.values()].some(
            (p) => p.agentId === a && this.#d.publicThreadId(a, p.threadId) === e.threadId,
          ),
          unreadCandidates: d.map((q) => ({
            subagentId: q.id,
            background: q.background === true,
            status: q.status,
            previousRunning: i?.find((r) => r.id === q.id)?.status === "running",
          })),
          statesEqual: i !== undefined && subagentStates(i) === subagentStates(d),
        });
    if (j.action === "trackOnly") {
      if (this.#b4(a, c, d)) this.#o.emitRuntimeSnapshot();
      return;
    }
    let k = g ?? h;
    if (k && !g) e.messages.push(k);
    if (!k) {
      k = ak(f, c);
      e.messages.push(k);
      this.#I(bV, f, c);
    }
    const l = k.subagents;
    if (Array.isArray(j.unreadKeys)) {
      const s = `${a}\u0000${e.threadId}`;
      for (const t of j.unreadKeys) {
        if (typeof t === "string") this.#V(kj, s, t, c);
      }
    }
    k.itemType = aU.CONVERSATION_SUBAGENTS_ITEM_TYPE;
    k.text = aU.conversationSubagentsText(d);
    k.subagents = d;
    if (l && j.statesEqual === true) {
      this.#d.emitReplacedMessage(e, f, "turn.subagents-updated");
      return;
    }
    this.#d.emitConversation(e);
    if (this.#b4(a, c, d)) this.#o.emitRuntimeSnapshot();
    const m = e.threadId;
    if (!m) return;
    const n = f6("x", {
      $0H: l ?? [],
      $3Y: d,
    });
    if (Array.isArray(n)) {
      for (const u of n) {
        if (!ac(u) || !af(u.id) || !af(u.title)) continue;
        this.#o.emit({
          type: "subagent-failed",
          agentId: a,
          threadId: m,
          turnId: c,
          subagentId: u.id,
          title: u.title,
        });
      }
    }
  }
  #b4(a: bu, b: bu, c: readonly bS[] | bz): bv {
    return this.#p.value({
      action: "track",
      agentId: a,
      turnId: b,
      running: c?.some((d) => d.status === "running") === true,
    });
  }
  #d3(a: bu, b: bu): bv {
    return this.#p.value({
      action: "working",
      agentId: a,
      turnId: b,
    });
  }
  #dA(a: bu, b: bu, c: bu, d: ew): void {
    const e = this.#d.ensureSnapshot(a, b),
      f = e.messages.find((i) => i.id === `${c}:subagents`)?.subagents ?? [],
      g = bo.foldCodexSubagentItem(f, d, new Date().toISOString()),
      h = g && aU.clampConversationSubagents(g);
    if (!h) return;
    this.#p.send({
      action: "children",
      parent: {
        agentId: a,
        threadId: b,
        turnId: c,
      },
      updates: h.map((j) => [j.id, j.status === "running"]),
    });
    this.#b3(a, b, c, h);
  }
  #dB(a: bu, b: bu, c: bu, d: ew): void {
    const e = ao.getString(d, "agentThreadId"),
      f = ao.getString(d, "kind");
    if (!e) return;
    const { parent: g, starts: h } = this.#p.activity(
        {
          agentId: a,
          threadId: b,
          turnId: c,
        },
        e,
        f,
      ),
      i = this.#d.ensureSnapshot(g.agentId, g.threadId),
      j = `${g.turnId}:subagents`,
      k =
        i.messages.find((n) => n.id === j)?.subagents ??
        this.#a.database.readConversationMessages(g.agentId, i.threadId, [j])[0]?.subagents ??
        [],
      l = bo.foldCodexSubagentActivity(k, d, new Date().toISOString()),
      m = l && aU.clampConversationSubagents(l);
    if (m) this.#b3(g.agentId, g.threadId, g.turnId, m);
    if (!h)
      this.#p.send({
        action: "removeChild",
        child: e,
      });
  }
  workingCodexChildren(
    a: bu,
    b: bu,
  ): Array<{
    threadId: bu;
    turnId: bu;
    client: fF;
  }> {
    return this.#d2(b, a);
  }
  #d2(
    a: bu,
    b?: bu,
  ): Array<{
    threadId: bu;
    turnId: bu;
    client: fF;
  }> {
    if (!this.#A.size) return [];
    const c = this.#p.ids({
      action: "workingChildren",
      turnId: a,
      agentId: b,
      running: b === undefined ? [] : [...this.#x.keys()],
      live: [...this.#A.keys()],
    });
    return c.map((d) => ({
      threadId: d,
      ...ad(this.#A.get(d)),
    }));
  }
  #b0(a: bu, b: bu | bw): void {
    const c = this.#p.parent(a, [...this.#x.keys()]);
    if (!c) return;
    const d = this.#d.ensureSnapshot(c.agentId, c.threadId),
      e = `${c.turnId}:subagents`,
      f =
        d.messages.find((h) => h.id === e)?.subagents ??
        this.#a.database.readConversationMessages(c.agentId, d.threadId, [e])[0]?.subagents;
    if (!f) {
      const i = this.#d2(c.turnId).length > 0;
      if (!i && this.#b4(c.agentId, c.turnId, [])) this.#o.emitRuntimeSnapshot();
      return;
    }
    const g = bo.endCodexChild(f, a, b, new Date().toISOString());
    if (g) this.#b3(c.agentId, c.threadId, c.turnId, g);
  }
  codexNotificationQueue(a: bu, b: bu, c?: bR): bu {
    const d = Boolean(this.#d.agentForThread(b)),
      e = d && c ? ao.getRecord(c.params, kT) : null,
      f: bu[] = [];
    if (e?.type === "subAgentActivity" && af(e.agentThreadId)) f.push(e.agentThreadId);
    if (e?.type === "collabAgentToolCall") {
      if (Array.isArray(e.receiverThreadIds)) f.push(...e.receiverThreadIds.filter(af));
      if (ac(e.agentsStates)) f.push(...Object.keys(e.agentsStates));
    }
    if (d && !f.length) return b;
    return this.#p.send<{ key: bu }>({ action: "queue",
      client: a,
      threadId: b,
      owned: d, children: f, }).key;
  }
  codexQueueDrained(a: bu, b: bu): void {
    this.#p.send({
      action: "drained",
      client: a,
      threadId: b,
    });
  }
  codexSubagentParent(a: bu): eY | bz {
    return this.#p.parent(a);
  }
  #dx(a: bu, b: ew | bw): void {
    const c = this.#p.parent(a);
    if (!c || !b) return;
    this.#D("l", {
      $5: c.agentId,
      now: Date.now(),
    });
    const d = this.#d.ensureSnapshot(c.agentId, c.threadId),
      e = d.messages.find((h) => h.id === `${c.turnId}:subagents`)?.subagents,
      f = e && bo.foldCodexChildItem(e, a, b),
      g = f && aU.clampConversationSubagents(f);
    if (g) this.#b3(c.agentId, c.threadId, c.turnId, g);
  }
  #dE(a: bu, b: bu, c: bu): void {
    const d = this.#d.ensureSnapshot(a, b),
      e = d.messages.findIndex((f) => f.id === `${c}:plan`);
    if (e < 0) return;
    d.messages.splice(e, 1);
    this.#K(bV, `${c}:plan`);
    this.#d.emitConversation(d);
  }
  #ed(a: bu, b: ao.ThreadItem, c: bv, d: bu | bw, e: bu | bw): void {
    const f = af(b.id),
      g = aZ.isToolItem(b),
      h = eX("y", {
        $3J: f,
        $1X: g,
        $3p: b.type,
        $3K: af(b.phase) ? b.phase : null,
        $G: g && bm.isNoUpdateToolCall(b),
        $0g: c,
        $3q: g && c && aZ.toolFailed(b),
      });
    if (!f || !af(b.id)) return;
    if (h.recordNoUpdate === true) this.#$(jr, a, b.id);
    const i = hT(h.kind);
    if (i === "tool")
      this.#t.observe(a, b.id, "tool", {
        completed: c,
        failed: h.toolFailed === true,
        text: d,
        error: e,
        ...aZ.toolTraceDetail(b),
        ...(this.#o.checkFinish === undefined
          ? {}
          : {
              tool: aZ.toolCallName(b),
              result: c ? aZ.toolResultText(b, (j) => aq(this.#o.redactMcp(j))) : null,
              evidence: c ? aZ.toolEvidence(b) : null,
            }),
      });
    else if (i === "reasoning" || i === "message")
      this.#t.observe(a, b.id, i, {
        completed: c,
      });
  }
  #d1(a: bD[], b: bu, c: bu, d: aU.ConversationTurnTrace): bD | bz {
    const e = aL(a, c);
    if (!e) return undefined;
    let f:
      | {
          tokens: bx;
          cachedInput: bx;
          costUsd: bx | bw;
        }
      | bw = null;
    try {
      const h = new Date(Date.parse(d.startedAt) - hM).toISOString();
      f = this.#a.database.usage.readTurnTotals(b, c, h);
    } catch (i) {
      eE.warn("The usage of a turn could not be read for its trace.", {
        error: i,
      });
    }
    const g = eX("z", {
      $3L: d,
      $3M: f,
    });
    e.trace =
      f && typeof g.tokens === "number" && typeof g.cachedInput === "number"
        ? {
            ...d,
            tokens: g.tokens,
            cachedInput: g.cachedInput,
            costUsd: typeof g.costUsd === "number" ? g.costUsd : null,
          }
        : d;
    return e;
  }
  #dH(
    a: bu,
    b: bu,
    c: bu,
    d: bu,
    f: aU.AgentStepActivity | bw = null,
    g: bu | bw = null,
    h: aU.TurnRetryWait | bw = null,
  ): void {
    const e = (this.#x.get(c)?.openTools.size ?? 0) > 0;
    this.#o.emit({
      type: "turn-progress",
      agentId: a,
      threadId: b,
      turnId: c,
      detail: d,
      ...(e
        ? {
            running: e,
          }
        : {}),
      ...(f
        ? {
            activity: f,
          }
        : {}),
      ...(g
        ? {
            error: g,
          }
        : {}),
      ...(h
        ? {
            retry: h,
          }
        : {}),
    });
  }
}
const h_ = (a: readonly by[], b: bE, c: bu): bv =>
  ae.operations.answeredRequestTurnNative({
      count: a.length,
      allTeammateRequests: a.every(({ delivery: d }) => bm.teammateRequest(d)),
      writesNoAnswer: ag.writesNoAnswer(b, c),
    });
function h$(a: bD | bz): eB {
  return eO<eB>("6", {
    $a: a ?? null,
  });
}
export function teammateReply(a: bI): bv {
  return eO<bv>("h", {
    $1Y: a.sender.kind,
    $0h: a.replyToMessageId,
  });
}
export function dropEmptyAttempts(c: bD[], d: bu): void {
  const e = eO<bx[]>("7", {
    $F: c,
    $i: d,
  });
  for (const f of [...e].sort((a, b) => b - a)) c.splice(f, 1);
}
export class TurnOperationFailed extends bk.TaggedError<bK>()("TurnOperationFailed", {
  cause: bk.Defect(),
}) {}
const { sync: en, rewrap: ee } = bb(TurnOperationFailed),
  h0 = 6,
  h2 = aR("noReply", {}).join("\n");
function h3(a: bu, b: bu, c: eF): bD {
  const d = ab("error.provider.acpRefusedNoReason", {
    provider: aU.agentProviderDescriptor(c).displayName,
  });
  return eO<bD>("8", {
    $i: a,
    $2n: new Date().toISOString(),
    $2J: aU.TURN_FAILURE_NOTICE_ITEM_TYPE,
    $1Z: aq(av(b, d)),
  });
}
const gZ: ReadonlySet<eF> = new Set(["codex", "claude", "pi", ...aJ]);
export function keepsNarration(a: ew, b: bv): bv {
  const c = aZ.toThreadItem(a);
  return ad(ae.callNative.select("boolean", {
        op: "keepsNarration",
        threadType: ao.getString(c, "type"),
        openBotTool: c && aZ.openBotTool(c),
        name: ao.getString(c, "name"),
        completed: b,
        calls: ao.getArray(ao.getRecord(ao.getRecord(c, "result"), "metadata"), "toolCalls"),
    }),
  );
}
export function channelNoteStep(a: ew): "result" | "other" | bw {
  const b = aZ.toThreadItem(a);
  return ad(ae.callNative.decode("channelNoteStepNative", {
        op: "channelNoteStep",
        threadType: ao.getString(b, "type"),
        isToolItem: b !== null && aZ.isToolItem(b),
        openBotTool: b && aZ.openBotTool(b),
        name: ao.getString(b, "name"),
        code: ao.getString(ao.getRecord(b, kO), "code"),
        called: ao.getString(b?.arguments, "name") ??
                ao.getString(b?.arguments, "tool") ??
                ao.getString(b?.arguments, "tool_name"),
    }),
  );
}
export function isUserReactionCall(a: ew): bv {
  const b = aZ.toThreadItem(a); return ad(ae.callNative.select("boolean", {
        op: "isUserReactionCall",
        threadType: ao.getString(b, "type"),
        hasThreadItem: b !== null,
        openBotTool: b && aZ.openBotTool(b),
    }));
}
export function isReplyAnswer(a: bD): bv {
  return eO<bv>("i", {
    $a: a,
  });
}
export function showsOutput(a: bD): bv {
  return eO<bv>("l", {
    $a: a,
  });
}
export function subagentStates(a: readonly bS[]): bu {
  return eO<bu>("e", {
    $2o: a,
  });
}
