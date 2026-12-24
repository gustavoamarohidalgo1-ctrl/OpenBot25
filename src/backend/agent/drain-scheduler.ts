import type { DrainHooks, DrainSchedulerOptions, Lane as eH, TaskLanes } from "./drain-scheduler-types";

export type { TaskLanes } from "./drain-scheduler-types";

import { randomUUID as fE } from "node:crypto";
import * as n0 from "@openbot/contracts/ipc";
import { isDynamicRecord as aR, type DynamicRecord as cj } from "@openbot/contracts/runtime-values";
import { matchingSourceKeys as bT, isFixedSourceText as cb, sourceText as z } from "@openbot/i18n/source";
import { createOpenBotLogger as bG } from "@openbot/logging";
import { classifyFailure as cT } from "@openbot/telemetry";
import { classifyUserError as at } from "@openbot/user-errors";
import { Context as $c, Effect as e, Result as f8, Schema as f9, Deferred as O } from "effect";
import * as n1 from "../agent-client";
import type { AgentStore as fX } from "../agent-store";
import type { ChannelService as eF } from "../channel-service";
import { causeHelpers as d$ } from "../effect-boundary";
import {
  MESSAGING_LANE as a3,
  channelLane as cR,
  type DeliveryContext as eo,
  type MailboxStore as fF,
} from "../mailbox-store";
import type { MessagingThreads as d_ } from "../messaging/messaging-threads";
import { nativeDocument as ae, requireNative as au } from "../native-request";
import { decodeTurnResponse as bU } from "../protocol";
import { ProviderSignInError as ad } from "../provider-client-effects";
import { bridgeValue as aj } from "../rust-backend";
import { rustLogic } from "../rust-logic";
import type { TurnRulesContract } from "../turns-rust-contract";
import { agentTerms as c5 } from "./agent-catalog";
import type { ContextCompaction as dM } from "./context-compaction";
import type { ConversationRuntime as dh } from "./conversation-runtime";
import * as t from "./delivery-content";
import type { StopNote as ep } from "./developer-instructions";
import type { DuplicationGate as eq } from "./duplication-gate";
import { handoffHasHistory as cc } from "./handoff-history";
import type { MailboxSync as fG } from "./mailbox-sync";
import type { MemoryHold as fY } from "./memory-hold";
import type { PlanContinuation as d0 } from "./plan-continuation";
import type { ProfileSave as fH } from "./profile-save";
import { isPlanLimitDiagnostic as aX, providerResetDelayMs as bf } from "./provider-diagnostics";
import type { ProviderRuntime as er } from "./provider-runtime";
import type { RoutineScheduler as d1 } from "./routine-scheduler";
import { RoutineStartRetry as cd } from "./routine-start-retry";
import { sessionSettingsOverrides as aB } from "./session-settings";
import * as g from "./thread-items";
import type { ThreadLifecycle as es } from "./thread-lifecycle";
import { TurnSlots as fW } from "./turn-slots";
import type { UsageLimitGate as eG } from "./usage-limit-gate";
import { codexSandboxPolicy as bV, checkAgentFolders as ce, providerWorkspace as cf } from "./workspace-sandbox";

const $e = $c.makeUnsafe<unknown>(new Map());
const J = z("error.agent.endpointRemoved");

export { J as REMOVED_ENDPOINT_MESSAGE };

const turnRules = rustLogic<TurnRulesContract>("turnRules");
const av = bG("drain-scheduler");
const E = "The provider could not start this assignment. Resume to try again.";
const aw: ReadonlySet<string> = new Set(c5("providerMissingKeys"));
const W = 5 * 60_000;
const bg: ReadonlySet<string> = new Set(c5("otherWorkHolds"));
type ActiveAttempt = {
  id: number;
  startedAt: number;
};
type BusyRetryPlan = {
  skip: boolean;
  delay: number;
  generation: number;
};
type HoldPlan = {
  blocked: boolean;
  report: boolean;
  settleStale: boolean;
  settleTaskTurns: boolean;
  recoverIdle: boolean;
  followPending: boolean;
  followUsage: boolean;
};
type ReportHoldPlan = {
  proceed: boolean;
  emitQueue: boolean;
  signInWait: boolean;
  announceUsage: boolean;
  logJson: string;
};
type DeliveryLane = eH & {
  ownSession: boolean;
  includeReplies: boolean;
  includeUsers: boolean;
  startWithLater: boolean;
  holdRefresh: boolean;
  needsExecution: boolean;
  canWake: boolean;
};
type StartFailurePlan = {
  action: "wait-turn" | "model-failover" | "routine-check" | "turn-start-timeout" | "failure";
  tail: "turn-start-timeout" | "failure";
  holdProviderTurn: boolean;
  resumeTimedOut: boolean;
  waitMessage: string | null;
  modelMessage: string;
  routineMessage: string;
  retryBusy: boolean;
  modelLimited: boolean;
  stoppedKey:
    | "error.provider.stoppedBeforeStart"
    | "error.provider.sessionStartTimedOut"
    | "error.provider.sessionResumeTimedOut"
    | null;
};
function c<T>(op: string, ...a: unknown[]): T {
  return au(
    ae<T>(
      "json",
      JSON.stringify(
        aj({
          op: `schedulerVoiceLogic.${op}`,
          a,
        }),
      ),
    ),
  );
}
function j(a: number): string {
  return c<string>("txt", a);
}
const a4 = new FinalizationRegistry<number>((et) => {
  try {
    aj({
      op: "drainSchedulerState.drop",
      instance: et,
    });
  } catch {
    return;
  }
});
function bh(ga: DrainScheduler): number {
  const bi = aj({
    op: "drainSchedulerState.create",
  });
  if (!aR(bi) || typeof bi.instance !== "number") throw new Error(j(0));
  a4.register(ga, bi.instance);
  return bi.instance;
}
const M = (eI: string, fI: string | null = null): eH => c<eH>("lnf", eI, fI);
const cg = (gO: string): eH => c<eH>("lof", gO);
const dN = (eJ: string, gi: Iterable<string>): string[] => {
  const bW = [...gi];
  return bW.length ? c<string[]>("owk", eJ, bW) : [];
};
export class DrainScheduler {
  readonly #al = bh(this);
  readonly #q: fX;
  readonly #a: fF;
  readonly #c: fG;
  readonly #b: dh;
  readonly #e: er;
  readonly #W: eq;
  readonly #X: fH;
  readonly #t: dM;
  readonly #l: d1;
  readonly #j: es;
  readonly #R: fY;
  readonly #i: eG;
  readonly #u: d0;
  readonly #x: TaskLanes;
  readonly #ak: fW;
  readonly #d: DrainHooks;
  readonly #f: eF | undefined;
  readonly #g: d_ | undefined;
  readonly #m = new Map<string, O.Deferred<void, DeliveryStartFailed>>();
  readonly #k = new Map<string, O.Deferred<void>>();
  readonly #h = new cd({
    retry: (di, eK, eu) => e.runFork(this.#U(di, eK, eu)),
  });
  #p<T>(op: string, eL: cj = {}): T {
    const ch = aj({
      op: `drainSchedulerState.${op}`,
      instance: this.#al,
      ...eL,
    });
    if (aR(ch) && j(111) in ch) {
      return au(ae<T>("json", JSON.stringify(ch.value)));
    }
    return au(ae<T>("json", JSON.stringify(ch)));
  }
  #r(gP: string, gQ: string): boolean {
    return this.#p<boolean>(j(112), {
      set: gP,
      key: gQ,
    });
  }
  #z(gR: string, gS: string): void {
    this.#p(j(113), {
      set: gR,
      key: gS,
    });
  }
  #B(gT: string, gU: string): boolean {
    return this.#p<boolean>(j(114), {
      set: gT,
      key: gU,
    });
  }
  constructor(s: DrainSchedulerOptions) {
    this.#q = s.store;
    this.#a = s.mailbox;
    this.#c = s.mailboxSync;
    this.#b = s.conversation;
    this.#e = s.providers;
    this.#W = s.duplication;
    this.#X = s.profileSave;
    this.#t = s.compaction;
    this.#l = s.routines;
    this.#j = s.threads;
    this.#R = s.memory;
    this.#i = s.usageLimits;
    this.#u = s.planContinuation;
    this.#x = s.tasks;
    this.#d = s.hooks;
    this.#f = s.channels;
    this.#g = s.messaging;
    this.#ak = new fW({
      limit: () => this.#R.turnLimit(),
      lanes: () =>
        c<string[]>(
          "lks",
          a3,
          this.#q.list().map(({ id }) => ({
            g: id,
            t: this.#x.openTaskIds(id),
            c: this.#G(id),
          })),
        ),
      isRunning: (gj) => {
        const dj = cg(gj);
        if (this.#Z(dj) || this.#r(j(115), gj)) return true;
        const eM = this.#J(dj);
        return eM === undefined
          ? this.#a.laneActive(dj.agentId, dj.taskId)
          : eM.activeTurnId === null || !this.#d.waitsForPersonInTurn(dj.agentId, eM.activeTurnId);
      },
      isWaiting: (gV) => {
        const fZ = cg(gV);
        return this.#af(fZ) && this.#R.mayDrain(fZ.agentId);
      },
      head: (gW) => {
        const f$ = cg(gW);
        return this.#a.nextQueued(f$.agentId, f$.taskId)?.delivery ?? null;
      },
    });
  }
  mayDrain(eN: string): boolean {
    return this.#S(M(eN)) === null;
  }
  #G(dk: string): string[] {
    const cU = new Set(this.#a.channelLanes(dk));
    for (const ev of this.#b.workingChannelSnapshots(dk)) {
      const id = this.#b.channelForThread(ev.threadId);
      if (id) cU.add(cR(id));
    }
    return [...cU];
  }
  #M(eO: string, gb: readonly (string | null)[]) {
    return gb.filter((fJ) => this.#ag(M(eO, fJ)));
  }
  #ag(d2: eH): boolean {
    return this.#r(j(115), d2.key) || this.#J(d2) !== undefined || this.#a.laneActive(d2.agentId, d2.taskId);
  }
  #J(d3: eH) {
    if (d3.ownTaskId === null) return this.#v(d3);
    const ew = this.#x.threadId(d3.ownTaskId);
    return this.#b.workingTaskSnapshots(d3.agentId).find((cV) => cV.threadId === ew && cV.activeTurnId);
  }
  #N(eP: string, dO: boolean): boolean {
    return this.#P(eP, dO) !== undefined;
  }
  #P(dl: string, dP: boolean) {
    return [...this.#b.activeSnapshots()].find(
      ([id, ak]) =>
        id === dl &&
        Boolean(ak.activeTurnId) &&
        !this.#b.isSideThread(ak.threadId) &&
        dP ===
          (ak.threadId !== null &&
            this.#b.isExecutionThread(ak.threadId) &&
            this.#g?.inMessagingLane(dl, ak.threadId) === true),
    )?.[1];
  }
  #v(cW: eH) {
    if (cW.taskId === null || cW.messaging) return this.#P(cW.agentId, cW.messaging);
    const cl = cW.channelId;
    if (cl === null) return undefined;
    return this.#b.workingChannelSnapshots(cW.agentId).find((ex) => this.#b.channelForThread(ex.threadId) === cl);
  }
  #o(dm: eH): void {
    const bH = this.#v(dm);
    const bj = bH?.activeTurnId;
    if (!bH?.threadId || !bj || this.#r(j(116), bj)) return;
    const cm = dm.taskId !== null && dm.channelId !== null ? dm.taskId : undefined;
    const bX = this.#d.staleTurnSettlement(dm.agentId, bH.threadId, bj, cm);
    if (!bX) return;
    this.#z(j(116), bj);
    e.runFork(bX.pipe(e.ensuring(e.sync(() => this.#B(j(116), bj)))));
  }
  #y(f_: eH): void {
    const { agentId: aE, taskId: d4 } = f_;
    if (d4 !== null || this.#r(j(1), aE) || this.#J(f_) !== undefined || !this.#a.laneActive(aE, d4)) return;
    const cX = this.#d.orphanedDeliveryRecovery(aE);
    if (!cX) return;
    this.#z(j(1), aE);
    e.runFork(cX.pipe(e.ensuring(e.sync(() => this.#B(j(1), aE)))));
  }
  #Y(dn: eH) {
    const dp = this.#t.heldThreads(dn.agentId).map((bk) => {
      const N = this.#b.publicThreadId(dn.agentId, bk);
      const cn = this.#b.channelForThread(N);
      const co = cn === null && this.#g?.inMessagingLane(dn.agentId, N) === true;
      return [N, cn, co, cn === null && !co && this.#b.isTaskThread(N)];
    });
    const cS = dp.length && dn.ownTaskId !== null ? this.#x.threadId(dn.ownTaskId) : null;
    return {
      entries: dp,
      taskThreadId: cS,
    };
  }
  #Z(eQ: eH): boolean {
    const dQ = this.#Y(eQ);
    return dQ.entries.length > 0 && c<boolean>("cmh", eQ.taskId, eQ.channelId, dQ.taskThreadId, dQ.entries);
  }
  #S(cp: eH): string | null {
    const { agentId: l, taskId: c6 } = cp;
    const bI = this.#q.get(l);
    const cq = cp.ownTaskId;
    const eR = this.#a.nextQueued(l, c6)?.delivery;
    const cr = this.#x.oneTurnAtATime(l);
    const cY = bI !== undefined && !this.#e.agentClientCurrent(bI);
    const bl = this.#Y(cp);
    return c<string | null>(
      "lhd",
      cp.taskId,
      cp.channelId,
      this.#d.isDeleting(l),
      this.#p<boolean>(j(2), {
        agentId: l,
      }),
      this.#J(cp) !== undefined,
      this.#r(j(3), cp.key),
      cr,
      cY,
      cq !== null && this.#x.threadId(cq) === null,
      this.#M(l, this.#G(l)),
      this.#M(l, this.#x.openTaskIds(l)),
      cr || cY ? this.#M(l, [null, a3]) : [],
      this.#x.limit(l),
      bI !== undefined &&
        this.#h.agentWaits(l) &&
        eR !== undefined &&
        this.#h.waiting(eR.id, g.providerForAgent(bI)) &&
        this.#s(l, c6),
      bI !== undefined && this.#e.signInRequired(g.providerForAgent(bI)) && this.#K(eR),
      c6 === null && cr && !(this.#f?.mayDrain(l) ?? true),
      !this.#X.mayDrain(l),
      !this.#W.mayDrain(l),
      bl.entries,
      bl.taskThreadId,
      !this.#l.mayDrain(l),
      !this.#i.mayDrain(l) && !this.#i.mayTry(l),
      this.#i.passesOver(l) && this.#d.mayFailOver(l),
      this.#d.pendingRuntimeWaits(l),
    );
  }
  #$(cs: eH, ax: string): void {
    const bJ = cs.agentId;
    const gk = cs.key;
    const al = this.#p<boolean>(j(4), {
      key: gk,
      reason: ax,
    });
    const ct = al ? false : Boolean(this.#a.nextQueued(bJ, cs.taskId));
    const cu = ax === j(117) && cs.taskId === null ? this.#b.workingSnapshot(bJ) : undefined;
    const aS = ax === j(118) ? this.#ae(cs) : null;
    const dq = c<ReportHoldPlan>(
      "rhp",
      al,
      ct,
      ax === j(5),
      ax === j(119),
      Boolean(aS),
      cs.taskId,
      cs.channelId,
      cu !== undefined,
      cu?.threadId ?? null,
      cu?.activeTurnId ?? null,
      bJ,
      ax,
      aS,
    );
    if (!dq.proceed) return;
    this.#p(j(6), {
      key: gk,
      reason: ax,
    });
    if (dq.emitQueue) this.#c.emitQueue(bJ);
    if (dq.signInWait && aS) this.#d.signInWait(bJ, aS);
    if (dq.announceUsage) this.#i.announceHeld(bJ);
    av.info(j(7), JSON.parse(dq.logJson));
  }
  #ae(gl: eH): n1.AgentProvider | null {
    const eS = this.#q.get(gl.agentId);
    return eS ? g.providerForAgent(eS) : null;
  }
  messagingTurnActive(eT: string): boolean {
    return this.#N(eT, true);
  }
  channelTurnLimit(cv: string): number {
    return c<number>("ctl", this.#x.limit(cv), this.#M(cv, this.#x.openTaskIds(cv)));
  }
  channelTurnFull(bm: string, dR: string): boolean {
    const dS = this.#G(bm);
    for (const d5 of dS) if (!this.#a.laneActive(bm, d5)) this.#o(M(bm, d5));
    return dS.includes(cR(dR)) || dS.length >= this.channelTurnLimit(bm);
  }
  busyWithOtherWork(eU: string, fK: string | null): boolean {
    const f0 = this.#S(M(eU, fK));
    return f0 !== null && bg.has(f0);
  }
  ownChatHold(eV: string): string | null {
    return this.#S(M(eV));
  }
  taskHold(bn: string, d6: string): string | null {
    if (!this.#a.nextQueued(bn, d6)) return null;
    const f1 = M(bn, d6);
    const cw = !this.#R.mayDrain(bn) || this.#r(j(120), f1.key);
    return this.#S(f1) ?? this.#H(bn) ?? (cw ? j(121) : null);
  }
  #H(dr: string): "providers-not-ready" | "provider-cli-replaced" | "endpoint-reload" | null {
    if (!this.#e.isReady()) return "providers-not-ready";
    if (this.#E(dr).some((ey) => this.#e.isReplacingCli(ey))) return "provider-cli-replaced";
    if (this.awaitsEndpointReload(dr)) return "endpoint-reload";
    return null;
  }
  awaitsEndpointReload(eW: string): boolean {
    const cx = this.#q.get(eW);
    if (!cx) return false;
    const bK = g.providerForAgent(cx);
    if (!this.#e.reloadPending(bK)) return false;
    const d7 = this.#e.runningAgentClient(cx);
    return (
      d7 !== null &&
      this.#d.servesModel(cx.model, bK, null) &&
      !this.#d.servesModel(cx.model, bK, this.#e.configRevision(d7))
    );
  }
  scheduleDrain(ds: string, bo = true): void {
    this.#p(j(10), {
      agentId: ds,
    });
    this.#ab(ds, bo);
    this.retrySlotWaiters();
  }
  scheduleDrains(ez: Iterable<string>): void {
    this.#ak.round(() => {
      for (const eX of ez) this.scheduleDrain(eX);
    });
  }
  #V(cy: string): e.Effect<void> {
    const eY = this.#p<BusyRetryPlan>(j(11), {
      agentId: cy,
    });
    if (eY.skip) return e.void;
    const gc = e.sync(() => {
      if (
        this.#p<boolean>(j(12), {
          agentId: cy,
          generation: eY.generation,
        })
      )
        this.scheduleDrain(cy);
    });
    return e.asVoid(e.forkDetach(gc.pipe(e.delay(eY.delay))));
  }
  #_(eZ: string, gm: string): boolean {
    return this.#p<boolean>(j(13), {
      agentId: eZ,
      lane: gm,
    });
  }
  retrySlotWaiters(): void {
    const dt = this.#p<string[] | null>(j(14));
    if (!dt) return;
    try {
      this.#ak.round(() => {
        for (const gX of dt) this.#A(cg(gX));
      });
    } finally {
      this.#p(j(15));
    }
  }
  #ab(du: string, bp = true): void {
    if (this.#A(M(du), bp)) return;
    this.#F(du);
  }
  #F(bq: string): void {
    for (const d8 of [...this.#a.queuedTaskIds(bq), ...this.#a.sideLanes(bq, true)])
      if (this.#a.nextQueued(bq, d8)) this.#A(M(bq, d8), false);
  }
  #A(aY: eH, br = true): boolean {
    const dT = aY.key;
    if (this.#d.isStopping() || this.#r(j(16), dT)) return false;
    const e$ =
      (!this.#e.isReady() && j(8)) || (this.#r(j(115), dT) && j(122)) || this.#S(aY) || (this.#Q(aY) && j(121));
    const cz = c<HoldPlan>("hlp", e$ || null, br);
    if (cz.report && e$) this.#$(aY, e$);
    if (cz.settleStale) this.#o(aY);
    if (cz.settleTaskTurns) this.#d.settleStaleTaskTurns(aY.agentId);
    if (cz.recoverIdle) this.#y(aY);
    if (cz.followPending && this.#d.followPendingRuntime(aY.agentId)) return true;
    if (cz.followUsage && this.#d.followUsageLimit(aY.agentId)) return true;
    if (cz.blocked) return false;
    this.#z(j(16), dT);
    const aF = O.makeUnsafe<void, DeliveryStartFailed>();
    this.#m.set(dT, aF);
    queueMicrotask(() => {
      e.runFork(
        e.gen(
          {
            self: this,
          },
          function* () {
            this.#B(j(16), dT);
            const gn = yield* e.exit(this.#d.isStopping() ? e.void : this.#ad(aY));
            yield* O.done(aF, gn);
            if (this.#m.get(dT) === aF) this.#m.delete(dT);
          },
        ),
      );
    });
    return false;
  }
  holdSessionSettings(cA: string): () => void {
    this.#p(j(17), {
      agentId: cA,
    });
    let eA = false;
    return () => {
      if (eA) return;
      eA = true;
      this.#p(j(18), {
        agentId: cA,
      });
      this.scheduleDrain(cA);
    };
  }
  holdsSessionSettings(e_: string): boolean {
    return this.#p<boolean>(j(2), {
      agentId: e_,
    });
  }
  pendingTasks(): e.Effect<void, DeliveryStartFailed>[] {
    return [...this.#m.values()].map(O.await);
  }
  drainingAgentIds(): Set<string> {
    return this.#m.size ? new Set(c<string[]>("lwo", [...this.#m.keys()])) : new Set();
  }
  taskFor(e0: string): e.Effect<void, DeliveryStartFailed> | undefined {
    const bs = dN(e0, this.#m.keys()).flatMap((gY) => {
      const bY = this.#m.get(gY);
      return bY ? [O.await(bY)] : [];
    });
    return bs.length > 0
      ? e.all(bs, {
          discard: true,
        })
      : undefined;
  }
  forgetAgent(dv: string): void {
    this.#p(j(123), {
      agentId: dv,
    });
    this.#h.forgetAgent(dv);
    this.retrySlotWaiters();
  }
  dispose(): void {
    this.#h.dispose();
    this.#p(j(124));
  }
  #Q(dw: eH): boolean {
    if (!this.#R.mayDrain(dw.agentId)) {
      if (this.#a.nextQueued(dw.agentId, dw.taskId)) this.#R.held(dw.agentId);
      return true;
    }
    const go = dw.key;
    if (this.#ak.mayStart(go)) return false;
    this.#z(j(120), go);
    return true;
  }
  #af(e1: eH): boolean {
    return !this.#d.isStopping() && !this.#r(j(115), e1.key) && this.#H(e1.agentId) === null && this.#S(e1) === null;
  }
  drainAgent(e2: string) {
    return this.#ad(M(e2));
  }
  readonly #ad = e.fn("DrainScheduler.drainLane")(function* (this: DrainScheduler, aZ: eH) {
    if (this.#d.isStopping()) return;
    const { agentId: o, taskId: bt } = aZ;
    const fL = aZ.key;
    const e3 = (this.#r(j(115), fL) && j(122)) || this.#S(aZ) || this.#H(o) || (this.#Q(aZ) && j(121));
    if (e3) {
      const d9 = c<HoldPlan>("hlp", e3, false);
      if (d9.report) this.#$(aZ, e3);
      if (d9.settleStale) this.#o(aZ);
      if (d9.settleTaskTurns) this.#d.settleStaleTaskTurns(o);
      if (d9.recoverIdle) this.#y(aZ);
      return;
    }
    this.#p(j(19), {
      key: fL,
    });
    this.#z(j(115), fL);
    yield* e
      .gen(
        {
          self: this,
        },
        function* () {
          if (this.#J(aZ) !== undefined) return;
          const P = this.#a.nextQueued(o, bt);
          if (!P) {
            this.#y(aZ);
            if (bt === null) yield* this.#d.startRequestedNewChat(o);
            return;
          }
          const cZ = P.planContinuation?.queued
            ? this.#u.claim(o, bt, P.delivery.id, this.#a.laneQueuedIds(o, bt).length > 0)
            : null;
          if (P.planContinuation?.queued && cZ === null) {
            yield* this.endPlanContinuation(o, bt);
            return;
          }
          if (aZ.ownTaskId === null) {
            const cB = this.#q.get(o);
            const X = this.#f?.store.assignmentForDelivery(P.delivery.id);
            const B = X
              ? this.#f?.store.context(X.channelId, X.agentId).threadId
              : (this.#g?.threadForDelivery(P.delivery.id) ?? cB?.threadId);
            if (X && B) this.#b.registerChannelThread(o, B, X.channelId);
            const bZ = this.#w(P);
            if (cB && B === cB.threadId) {
              const ea = this.#a.laneQueuedIds(o, null);
              if (
                bZ &&
                ea.every((id) => {
                  const aH = this.#a.getDelivery(id);
                  return aH !== null && this.#w(aH);
                })
              )
                yield* this.#d.startRequestedNewChat(o, ea);
              this.#d.dropRequestedNewChat(o);
            }
            const aG = cB && B && !bZ ? this.#q.database.activeProviderSession(B, cB.provider) : null;
            if (aG) this.#t.expectInput(aG.externalSessionId, P.delivery.text.length);
            if (aG && this.#t.reserve(o, aG.externalSessionId)) {
              yield* this.#t.request(o, aG.externalSessionId);
              return;
            }
          }
          this.#i.tryStarted(o);
          yield* this.startDelivery(P, cZ ?? undefined);
        },
      )
      .pipe(
        e.ensuring(
          e.sync(() => {
            this.#B(j(115), fL);
            if (this.#B(j(20), o) || this.#a.nextQueued(o)) this.#A(M(o));
            this.#F(o);
            this.retrySlotWaiters();
          }),
        ),
      );
  }, e.uninterruptible);
  readonly endPlanContinuation = e.fn(j(21))(
    function* (this: DrainScheduler, bu: string, eb: string | null) {
      this.#u.cancel(bu, eb);
      const dx = yield* this.#a.settlePlanContinuations(bu, eb);
      if (dx.length === 0) return;
      for (const b$ of dx) {
        const Y = this.#a.taskIdForDelivery(b$);
        const a$ = Y === null ? null : this.#x.threadId(Y);
        const bL = Y === null ? this.#b.loadedSnapshot(bu) : a$ ? this.#b.executionSnapshot(a$) : undefined;
        if (!bL) continue;
        this.#c.syncDeliveryMessage(bL, b$);
        this.#b.emitConversation(bL);
      }
      this.#c.emitQueue(bu);
    },
    (fM, e4) => fM.pipe(e.catch((e5) => e.sync(() => this.#d.emitError(j(22), e5, e4)))),
  );
  readonly startDelivery = e.fn(j(23))(function* (this: DrainScheduler, am: eo, S?: string) {
    const e6 = am.resumeAfterUsageLimit;
    const { delivery: d } = am;
    const k = this.#f ? this.#f.store.assignmentForDelivery(d.id) !== null : false;
    const m = this.#g?.ownsDelivery(d.id) ?? false;
    const ay = this.#a.taskIdForDelivery(d.id);
    const c7 = this.#a.laneIdForDelivery(d.id);
    const a5 = this.#p<number>(j(24), {
      agentId: d.recipientAgentId,
    });
    const i = c<DeliveryLane>(
      "dlp",
      d.recipientAgentId,
      c7,
      ay,
      d.sender.kind,
      S !== undefined,
      k,
      m,
      d.sender.kind === j(125) && ay !== null && this.#x.isRoutineThread(ay),
    );
    const { ownSession: dy } = i;
    const dz = i.includeReplies
      ? [...this.#a.repliesToStartWith(d.id), ...this.#a.ownTaskReportsToStartWith(d.id)]
      : [];
    const aI =
      S !== undefined
        ? this.#a.planContinuationsToStartWith(d.id)
        : i.includeUsers
          ? this.#a.userMessagesToStartWith(d.id)
          : [];
    const dA = [...dz, ...aI];
    let p = [am, ...(i.startWithLater ? aI : dz)];
    let x: string | null = null;
    let y: string | null = null;
    const dB = this.#E(d.recipientAgentId);
    this.#p(j(25), {
      providers: dB,
      delta: 1,
    });
    let az: () => void = () => {};
    const K = this.#R.reserveTurn();
    let b_ = false;
    let aJ = false;
    let v: string | null = null;
    const c$ = Date.now();
    const bv: ActiveAttempt = {
      id: this.#p<number>(j(26)),
      startedAt: c$,
    };
    yield* e
      .gen(
        {
          self: this,
        },
        function* () {
          for (const f2 of p) {
            yield* this.#a.markStarting(f2.delivery.id).pipe(b);
            this.#p(j(27), {
              deliveryId: f2.delivery.id,
              attemptId: bv.id,
            });
          }
          this.#c.emitQueue(d.recipientAgentId);
          yield* this.#a.verifyDeliveryAttachments(d.id).pipe(b);
          const Q = new Set<string>();
          for (const { delivery: a8 } of dA) {
            const c_ = yield* e.result(this.#a.verifyDeliveryAttachments(a8.id).pipe(b));
            if (f8.isFailure(c_)) {
              const dV = c_.failure.cause;
              const fN = this.#d.redactMcp(dV instanceof Error ? dV.message : String(dV));
              yield* this.#a.markTerminal(a8.id, "failed", fN).pipe(b);
              Q.add(a8.id);
            }
          }
          if (Q.size > 0) {
            p = p.filter((gq) => !Q.has(gq.delivery.id));
            this.#c.emitQueue(d.recipientAgentId);
          }
          const f = yield* this.#q.getOrCreate(d.recipientAgentId).pipe(b);
          yield* ce(f);
          v = f.model;
          const Z = (b8: number | null) => () => {
            if (!this.#d.servesModel(f.model, g.providerForAgent(f), b8)) throw new Error(J);
          };
          yield* ck(Z(null));
          yield* this.#j.applyPendingRuntimeRefresh(f, new Set(p.map((gr) => gr.delivery.id)));
          az = this.#j.holdRuntimeRefresh(f.id, i.holdRefresh);
          const bM = this.#e.agentClientRunning(f);
          const a6 = Date.now();
          const w = yield* e.provideContext(this.#e.ensureAgentClient(f), $e).pipe(
            e.tapError(() =>
              e.sync(() => {
                aJ = true;
              }),
            ),
            e.mapError((failure: unknown) => ({
              cause: failure instanceof Error && "cause" in failure ? failure.cause : failure,
            })),
            b,
          );
          this.#d.deliveriesStarting(
            p.map((gs) => gs.delivery.id),
            {
              pickedAt: c$,
              providerStartMs: bM ? null : Date.now() - a6,
            },
          );
          const a7 = this.#g;
          const bN = this.#f;
          const V = ay === null ? null : this.#x.threadId(ay);
          const A:
            | {
                threadId: string;
                text?: string;
              }
            | null
            | undefined =
            ay !== null
              ? V
                ? {
                    threadId: V,
                  }
                : null
              : m
                ? a7
                  ? yield* a7.prepare(am).pipe(b)
                  : undefined
                : bN
                  ? yield* bN.prepare(am).pipe(b)
                  : null;
          if (i.needsExecution && !A) {
            for (const f3 of p) {
              const e8 = this.#a.getDelivery(f3.delivery.id)?.delivery;
              if (e8?.status === j(127))
                yield* this.#a
                  .markTerminal(
                    f3.delivery.id,
                    "interrupted",
                    ay !== null ? z("error.backend.threadArchived") : k ? j(28) : j(29),
                  )
                  .pipe(b);
            }
            this.#h.forget(d.id);
            this.#c.emitQueue(f.id);
            return;
          }
          if (V) this.#b.registerTaskThread(f.id, V);
          const cC = i.channelId;
          if (k && cC !== null && A) this.#b.registerChannelThread(f.id, A.threadId, cC);
          if (dy) {
            const b9 = A?.threadId ?? (yield* this.#q.ensureThreadId(f.id).pipe(b));
            if (this.#b.ensureSnapshot(f.id, b9).activeTurnId) {
              for (const gt of p) yield* this.#a.restoreQueued(gt.delivery.id).pipe(b);
              this.#c.emitQueue(f.id);
              return;
            }
            y = yield* this.#j.startRoutineThread(f, w, A?.threadId, this.#l.runsTooFarApartForLongCache(f.id)).pipe(b);
          }
          let q = y ?? (yield* this.#j.ensureThread(f, w, A?.threadId).pipe(b));
          this.#h.forget(d.id);
          const I = this.#b.ensureSnapshot(f.id, q);
          if (I.activeTurnId) {
            for (const gu of p) yield* this.#a.restoreQueued(gu.delivery.id).pipe(b);
            this.#c.emitQueue(f.id);
            return;
          }
          const b0 = t.agentNamesById(this.#q.list());
          const gp = this.#d.tagReferences(f.id, this.#b.publicThreadId(f.id, q));
          const b1 = new Set(
            p.flatMap(({ delivery: e9 }) =>
              e9.sender.kind === j(129) && e9.replyToMessageId ? [e9.replyToMessageId] : [],
            ),
          );
          const a_ = new Set([...b1].flatMap((dW) => this.#a.stillWorkingRecipients(f.id, dW)));
          const dC = new Set([...b1].flatMap((dX) => this.#a.unansweredRecipients(dX)).filter((c9) => !a_.has(c9)));
          const L = new Map<string, string>();
          const aA = (aK: string | undefined) => {
            const cG = new Set<string>();
            const fa = t.combinedPromptInput(
              p.map((b3) => {
                const aa = b3.delivery.id;
                const bO = b3.delivery.sender.kind;
                const { resumeAfterUsageLimit: h, ...gv } = b3;
                const c0 = h !== undefined && (h.recapSent === true || cG.has(h.turnId));
                if (h && !c0) {
                  cG.add(h.turnId);
                  L.set(h.turnId, h.workSteps);
                }
                const aL = bO === j(125) ? this.#l.runForDelivery(aa) : null;
                return t.deliveryPromptInput(c0 ? gv : b3, {
                  agentNames: b0,
                  snapshot: I,
                  routineRun: aL ?? this.#l.linkedRunForDelivery(aa),
                  skippedRoutineRuns: aL ? this.#l.skippedBefore(aL) : null,
                  workflowRunSource: bO === j(125) ? this.#l.workflowRunSource(aa) : null,
                  workflowStepFeedsWork: bO === j(125) && this.#l.workflowStepFeedsWork(aa),
                  wokenWaits: bO === j(125) ? this.#l.wokenWaits(aa) : [],
                  continuesWait: bO === j(125) && this.#l.continuesWait(aa),
                  routineTimezone: bO === j(125) ? this.#l.timezoneForDelivery(aa) : undefined,
                  answeredRoutine: this.answeredRoutine(b3.delivery),
                  followsUpOwnAnswer: this.#a.followsUpOwnAnswer(b3.delivery),
                  repeatsHandledResult: this.#a.answersHandledRequest(aa),
                  taskReport: this.taskReport(b3),
                  taskReportWaiting: this.taskReportWaiting(b3),
                  tags: gp,
                  liveVoice: this.#d.liveVoiceRelayed(aa),
                  fromChrome: this.#d.fromChrome(aa),
                  externalChat: this.#g?.ownsDelivery(aa) === true,
                  ...(aK === undefined
                    ? {}
                    : {
                        executionText: aK,
                      }),
                });
              }),
              [...dC],
              b0,
              [...a_],
            );
            const a9 = turnRules("restartNote", {
              deliveries: p.map((ec) => ({
                restarted: Boolean(ec.restartedResult),
                routine: ec.delivery.sender.kind === j(125),
                continues: Boolean(ec.resumeAfterUsageLimit || ec.planContinuation),
                retriesEmptyAnswer: this.#d.runsAgainAfterEmptyAnswer(ec.delivery.id),
              })),
            });
            return a9 ? t.restartedResultInput(fa, a9) : fa;
          };
          const cD =
            S === undefined
              ? aA(A?.text)
              : [
                  {
                    type: "text" as const,
                    text: S,
                  },
                ];
          const cE = k ? bN : m ? a7 : undefined;
          const e7 = cE?.delta(d.id);
          const b2 = e7 ? aA(e7.text) : null;
          const a0 = new Map<string, string>();
          const _ = new Map<string, ep>();
          const c8 = (ag: string) => {
            const bP = this.#d.stopNote(ag);
            if (!bP) return {};
            _.set(ag, bP);
            return {
              openBotStopNote: bP.text,
            };
          };
          const b7 = (F: string) => {
            const aM = this.#j.consumePendingHandoff(F);
            const ba =
              b2 && cE?.sendsDelta(d.id, F)
                ? b2
                : S !== undefined && aM && cc(aM)
                  ? t.restatedContinuationInput(aA(A?.text), S)
                  : cD;
            if (!aM) return ba;
            a0.set(F, aM);
            const fO = ba.some((gz) => gz.type === j(130)) ? [] : this.#j.failedTurnImages(f.id, F);
            return c<t.DeliveryInputItem[]>("mgh", ba, aM, t.CURRENT_MESSAGE_SEPARATOR, fO);
          };
          const gd = p.map(({ delivery: ed }) => {
            const dD = ed.sender.kind !== j(129) && this.#a.isWelcomeDelivery(ed.id);
            return [dD, !dD && ed.sender.kind !== j(129) && k && Boolean(this.#f?.resumesAfterSubtasks(ed.id))];
          });
          for (const fb of c<n0.ConversationMessage[]>("dsm", p, gd, I.messages)) {
            I.messages.push(fb);
          }
          this.#b.emitConversation(I);
          const dU = (bx: string) =>
            i.canWake &&
            p.every((gA) => gA.delivery.sender.kind === "user") &&
            this.#b.publicThreadId(f.id, bx) === this.#q.get(f.id)?.threadId;
          const cF = (G: string) =>
            e.gen(
              {
                self: this,
              },
              function* () {
                yield* ck(Z(this.#e.configRevision(w)));
                const b4 = this.#j.writeAreas();
                const { cwd: gZ, runtimeWorkspaceRoots: R } = yield* cf(f, w.provider, this.#q.sharedRoot, b4).pipe(b);
                const cH = yield* bV(f, w.provider, this.#q.sharedRoot, b4, R).pipe(b);
                return yield* this.#j
                  .requestWithArchivedThreadRecovery(
                    f,
                    w,
                    j(131),
                    c<cj>(
                      "dtp",
                      G,
                      f.model,
                      f.reasoningEffort,
                      aB(this.#q.get(f.id) ?? f),
                      d.id,
                      (e6 || S !== undefined) && w.provider !== j(132) ? fE() : null,
                      d.sender.kind === j(129) &&
                        d.expectsReply === false &&
                        (!d.replyToMessageId || this.#a.followsUpOwnAnswer(d)),
                      dU(G),
                      this.#j.writeAreasParam(f, w),
                      b7(G),
                      c8(G),
                      gZ,
                      R,
                      this.#j.approvalPolicy(f),
                      cH,
                      w.provider === "codex" || w.provider === "claude" ? this.#ah(f, w.provider) : null,
                    ),
                    bU,
                  )
                  .pipe(b);
              },
            );
          this.#d.turnRestarting(d.id);
          const af = yield* e.result(cF(q));
          let C: e.Success<ReturnType<typeof cF>>;
          if (f8.isSuccess(af)) C = af.success;
          else {
            const { compactionRefusal: bb, missingSession: ca } = g.threadStartFailure(af.failure.cause, w.provider);
            const ee = c<"compaction" | "recover" | "throw">("fsp", Boolean(y), bb, ca);
            if (ee === j(134)) {
              for (const gB of p) yield* this.#a.restoreQueued(gB.delivery.id).pipe(b);
              this.#t.holdForRefusal(f.id, q, w);
              this.#c.emitQueue(f.id);
              return;
            }
            if (ee !== j(135)) return yield* af.failure;
            const n = q;
            if (this.#b.loadedClientFor(n) === w) this.#b.unloadThread(n);
            q = yield* this.#j.ensureThread(f, w, A?.threadId).pipe(b);
            if (q !== n) this.#d.clearStopNote(n, _.get(n));
            C = yield* cF(q);
            if (q === n) this.#j.logRecovery(f.id, w.provider, "resumed");
          }
          if (!this.#d.turnEnded(C.turn.id)) I.activeTurnId = C.turn.id;
          x = C.turn.id;
          this.#d.clearStopNote(q, _.get(q));
          this.#p(j(30), {
            agentId: f.id,
          });
          this.#p(j(137), {
            key: i.key,
            turnId: C.turn.id,
            model: f.model,
          });
          for (const gC of p) yield* this.#a.markRunning(gC.delivery.id, C.turn.id).pipe(b);
          if (L.size > 0)
            yield* this.#a.markContinuationRecapsSent(f.id, L, c7).pipe(
              e.catch((fc) =>
                e.sync(() =>
                  av.warn(j(31), {
                    agentId: f.id,
                    error: fc.cause,
                  }),
                ),
              ),
            );
          if (this.#f) yield* this.#f.accepted(d.id, q, C.turn.id).pipe(b);
          if (m) this.#g?.accepted(d.id, q);
          if (this.#d.turnEnded(C.turn.id)) {
            yield* this.#d.turnEndHandled(w, q);
            for (const ef of p) {
              const dE = this.#a.getDelivery(ef.delivery.id)?.delivery;
              if (dE?.status !== j(138) || dE.turnId !== C.turn.id) continue;
              yield* this.#a.markTerminal(ef.delivery.id, "interrupted", null).pipe(b);
              if (k && this.#f) yield* this.#f.deliveryFailed(ef.delivery.id, E).pipe(b);
              this.#g?.deliverySettled(ef.delivery.id, "interrupted");
            }
            const fd = this.#b.ensureSnapshot(f.id, q);
            for (const f4 of new Set([I, fd])) if (f4.activeTurnId === C.turn.id) f4.activeTurnId = null;
            for (const gD of p) this.#c.syncDeliveryMessage(fd, gD.delivery.id);
            this.#c.emitQueue(f.id);
            this.#b.emitConversation(fd);
          } else {
            const an = this.#a.getDelivery(d.id)?.delivery;
            if (an?.status === j(138) && an.turnId === C.turn.id) {
              for (const gE of p) this.#c.syncDeliveryMessage(I, gE.delivery.id);
              this.#c.emitQueue(f.id);
              this.#b.emitConversation(I);
            }
          }
          this.#j.forgetFailedTurnImages(f.id, q);
          yield* this.#j.deletePendingHandoff(q, a0.get(q)).pipe(
            e.catch((fe) =>
              e.sync(() => {
                this.#d.emitError(j(32), fe.cause, f.id);
              }),
            ),
          );
        },
      )
      .pipe(
        e.catchDefect((ge) =>
          e.fail(
            new DeliveryStartFailed({
              cause: ge,
            }),
          ),
        ),
        e.catch((cI) =>
          e.gen(
            {
              self: this,
            },
            function* () {
              const r = cI.cause instanceof Error ? cI.cause : new Error(String(cI.cause));
              const a1 = "providerName" in r && typeof r.providerName === "string" ? r.providerName : "";
              if (x) {
                this.#d.emitError(j(22), r, d.recipientAgentId);
                this.#c.retryDeliveryReconciliation(
                  d.recipientAgentId,
                  x,
                  p.map(({ delivery: gF }) => gF.id),
                );
                return;
              }
              const H = this.#q.get(d.recipientAgentId);
              const ao = r instanceof n1.ProviderStoppedError;
              const ah = r instanceof n1.ProviderSettingsConflictError;
              const aN = g.isRequestTimeout(r, j(141));
              const aC = (ao || ah || aN) && this.#_(d.recipientAgentId, i.key);
              const b5 = r instanceof n1.ProviderTurnActiveError;
              const dF = !b5 && !aC && H ? this.#e.signInRequired(g.providerForAgent(H)) && this.#K(d) : false;
              const a2 = r instanceof n1.ProviderModelLimitedError;
              const ap = r instanceof n1.ProviderModelNotOfferedError;
              const da = (ap || a2) && !k && !m ? this.#d.mayFailOver(d.recipientAgentId) : false;
              const aD = g.isRequestTimeout(r, j(142));
              const bc = g.isRequestTimeout(r, j(131));
              const ab = c<StartFailurePlan>(
                "sfp",
                Boolean(H),
                ao,
                ah,
                aN,
                b5,
                aC,
                dF,
                this.#p<number>(j(24), {
                  agentId: d.recipientAgentId,
                }) === a5,
                r instanceof n1.ProviderSessionBusyError,
                a2,
                ap,
                da,
                k,
                m,
                aJ,
                aD,
                p.length,
                bc,
              );
              if (ab.action === j(143) || ab.action === j(33)) {
                if (ab.holdProviderTurn) this.#z(j(3), i.key);
                if (ab.action === j(33)) {
                  if (ab.modelLimited) {
                    av.warn(ab.modelMessage, {
                      agentId: d.recipientAgentId,
                      model: v,
                      reason: this.#d.redactMcp(r.message),
                    });
                    this.#i.failed(
                      d.recipientAgentId,
                      v,
                      bf(r.message),
                      false,
                      false,
                      false,
                      r.message,
                      false,
                      cT(r.message) === j(144),
                    );
                  } else {
                    av.warn(ab.modelMessage, {
                      agentId: d.recipientAgentId,
                      model: v,
                    });
                    this.#i.notOffered(d.recipientAgentId, v, r.message);
                  }
                  for (const gG of p) yield* this.#a.restoreQueued(gG.delivery.id).pipe(b);
                  this.#c.emitQueue(d.recipientAgentId);
                  if (!this.#d.followUsageLimit(d.recipientAgentId)) this.#z(j(3), i.key);
                  return;
                }
                for (const gH of p) yield* this.#a.restoreQueued(gH.delivery.id).pipe(b);
                this.#c.emitQueue(d.recipientAgentId);
                if (ab.waitMessage !== null)
                  av.warn(ab.waitMessage, {
                    agentId: d.recipientAgentId,
                    provider: a1,
                  });
                if (ab.retryBusy) yield* this.#V(d.recipientAgentId);
                return;
              }
              let eg = ab.action;
              if (eg === j(145)) {
                if (H && this.#ac(am, r, c7)) {
                  const c1 = g.providerForAgent(H);
                  if (this.#h.schedule(d.id, d.recipientAgentId, c1)) {
                    for (const gI of p) yield* this.#a.restoreQueued(gI.delivery.id).pipe(b);
                    this.#c.emitQueue(d.recipientAgentId);
                    av.warn(ab.routineMessage, {
                      agentId: d.recipientAgentId,
                      provider: c1,
                      reason: this.#d.redactMcp(r instanceof Error ? r.message : String(r)),
                    });
                    return;
                  }
                }
                eg = ab.tail;
              }
              this.#h.forget(d.id);
              if (eg === j(34)) {
                b_ = true;
                this.#f?.deliveryUncertain(d.id);
                this.#d.emitError(
                  j(35),
                  z("error.backend.turnStartUnconfirmed", {
                    provider: a1,
                  }),
                  d.recipientAgentId,
                );
                const gf = p.map(({ delivery: gJ }) => gJ.id);
                const bd = O.makeUnsafe<void>();
                for (const id of gf) this.#k.set(id, bd);
                yield* e.forkDetach(
                  O.await(bd).pipe(
                    e.as(true),
                    e.timeoutOrElse({
                      duration: W,
                      orElse: () => e.succeed(false),
                    }),
                    e.flatMap((fg) => this.#I(d.recipientAgentId, gf, K, y, fg)),
                    e.ensuring(
                      e.sync(() => {
                        for (const id of gf) if (this.#k.get(id) === bd) this.#k.delete(id);
                      }),
                    ),
                  ),
                );
                return;
              }
              const eh = this.#d.redactMcp(r instanceof Error ? r.message : String(r));
              const by = g.isCodexThreadInUse(r);
              const aO =
                ab.stoppedKey === null || !H
                  ? null
                  : z(ab.stoppedKey, {
                      provider: g.providerLabel(g.providerForAgent(H)),
                    });
              const db = by ? z("error.provider.codexThreadInUse") : (aO ?? eh);
              const ff: "normal" | "channel" | "restore" = m ? "normal" : c("flm", aX(db), k);
              if (ff !== j(146)) {
                if (ff === j(147)) {
                  for (const gK of p) yield* this.#a.restoreQueued(gK.delivery.id).pipe(b);
                  this.#c.emitQueue(d.recipientAgentId);
                  yield* this.#i.reached(d.recipientAgentId, null, v);
                  return;
                }
                yield* this.#i.reached(d.recipientAgentId, null, v);
                if (e6 && (yield* this.#d.requeueChannelDelivery(d.id, true))) {
                  yield* this.#a.restoreQueued(d.id).pipe(b);
                  this.#c.emitQueue(d.recipientAgentId);
                  this.#z(j(20), d.recipientAgentId);
                  return;
                }
                if (yield* this.#d.requeueChannelDelivery(d.id)) {
                  yield* this.#a.markTerminal(d.id, "interrupted", null).pipe(b);
                  this.#c.emitQueue(d.recipientAgentId);
                  this.#z(j(20), d.recipientAgentId);
                  return;
                }
              }
              yield* this.#a.markTerminal(d.id, "failed", db).pipe(b);
              for (const { delivery: cJ } of p) if (cJ.id !== d.id) yield* this.#a.restoreQueued(cJ.id).pipe(b);
              this.#c.emitQueue(d.recipientAgentId);
              yield* this.#O(d.id, d.recipientAgentId);
              const bz = this.#ai(H, r);
              if (this.#f) yield* this.#f.deliveryFailed(d.id, bz ?? E).pipe(b);
              this.#g?.deliveryFailed(d.id, bz);
              av.warn(j(36), {
                agentId: d.recipientAgentId,
                model: v,
                reason: eh,
              });
              this.#d.emitError(j(37), by || aO ? db : r, d.recipientAgentId);
              this.scheduleDrain(d.recipientAgentId);
              if (d.sender.kind === "agent") this.scheduleDrain(d.sender.agentId);
            },
          ),
        ),
        e.ensuring(
          e.gen(
            {
              self: this,
            },
            function* () {
              if (y && !x && !b_) yield* this.#j.closeRoutineThread(y);
              az();
              if (!x && !b_) K();
              this.#p(j(25), {
                providers: dB,
                delta: -1,
              });
              const g$ = p.map(({ delivery: gL }) => gL.id);
              const { unstarted: cK, forget: fP } = this.#aa(g$, bv);
              this.#C(fP, bv);
              if (cK.length > 0) yield* e.forkDetach(this.#T(i, cK, bv, x, K));
            },
          ),
        ),
      );
  }, e.uninterruptible);
  #O(dG: string, fh: string): e.Effect<void> {
    return this.#a
      .answerFailedRequest(
        dG,
        (fQ) => this.#x.threadId(fQ) !== null,
        (id) => this.#q.list().some((gg) => gg.id === id),
      )
      .pipe(
        e.match({
          onFailure: (fi) => this.#d.emitError(j(38), fi.cause, fh),
          onSuccess: (bA) => {
            if (bA) this.#c.emitQueue(bA);
          },
        }),
      );
  }
  #ac(fj: eo, fk: unknown, fR: string | null): boolean {
    const { delivery: aT } = fj;
    return (
      aT.sender.kind === j(125) &&
      !this.#f?.store.assignmentForDelivery(aT.id) &&
      !this.#g?.ownsDelivery(aT.id) &&
      !(fk instanceof ad) &&
      at(fk) !== "auth" &&
      this.#s(aT.recipientAgentId, fR)
    );
  }
  #s(fl: string, fS: string | null): boolean {
    return this.#a.laneQueuedIds(fl, fS).every((id) => this.#a.getDelivery(id)?.delivery.sender.kind === j(125));
  }
  providerResumed(eB: n1.AgentProvider): void {
    this.#h.providerResumed(eB);
  }
  readonly #U = e.fn("DrainScheduler.retryRoutineStart")(function* (
    this: DrainScheduler,
    ai: string,
    bB: string,
    aU: n1.AgentProvider,
  ): e.fn.Return<void> {
    if (this.#d.isStopping()) return;
    if (this.#a.getDelivery(ai)?.delivery.status !== j(148)) {
      this.#h.forget(ai);
      return;
    }
    const fm = this.#q.get(bB);
    if (!fm || g.providerForAgent(fm) !== aU) {
      this.#h.forget(ai);
      this.scheduleDrain(bB);
      return;
    }
    yield* e.provideContext(this.#e.refreshProvider(aU), $e).pipe(e.ignore);
    const dY = this.#e.status().providers?.some((gM) => gM.id === aU && gM.state === j(149));
    if (!dY && this.#h.schedule(ai, bB, aU, !this.#e.isReady())) return;
    this.scheduleDrain(bB);
  });
  #w(fo: eo): boolean {
    const { id, sender: ei } = fo.delivery;
    if (ei.kind !== j(125)) return false;
    const bC = this.#a.taskIdForDelivery(id);
    const aq = bC === null && Boolean(this.#f?.store.assignmentForDelivery(id));
    return c<boolean>(
      "osn",
      ei.kind,
      bC,
      bC !== null && this.#x.isRoutineThread(bC),
      aq,
      bC === null && !aq && this.#g?.ownsDelivery(id) === true,
    );
  }
  taskReport(cL: eo): t.TaskReportState | null {
    const { sender: ej, recipientAgentId: bD } = cL.delivery;
    const fp = ej.kind === "agent" && ej.agentId === bD;
    return fp && cL.senderTaskId ? this.#x.taskReport(cL.senderTaskId) : null;
  }
  taskReportWaiting(dH: eo): string[] {
    const { sender: ek, recipientAgentId: u, messageId: dZ } = dH.delivery;
    const { senderTaskId: D } = dH;
    const aP = Boolean(D) && ek.kind === "agent" && ek.agentId === u;
    const f5 =
      aP && D ? this.#a.taskBusy(u, D) || this.#a.taskRunsInProvider(u, D) || this.#a.taskAwaitsTeammate(u, D) : false;
    const fq = aP && !f5 ? this.#a.heldRequestIdsOf(dZ) : [];
    return c<string[]>(
      "trw",
      aP,
      f5,
      fq.map((be) => {
        const c2 = this.#a.requestSenderAgentId(be);
        return [this.#a.hasReplyFrom(u, be), this.#a.heldByTask(u, be, new Set([D ?? ""])), c2 === null ? [] : [c2]];
      }),
    );
  }
  answeredRoutine(bQ: eo["delivery"]): t.AnsweredRoutine | null {
    const fr = bQ.replyToMessageId;
    if (bQ.sender.kind !== "agent" || !fr) return null;
    const fT = this.#a.routineDeliveryOfRequest(bQ.recipientAgentId, fr);
    if (fT?.delivery.sender.kind !== "routine" || !this.#w(fT)) return null;
    return {
      routineName: fT.delivery.sender.routineName,
      task: fT.delivery.text,
    };
  }
  readonly #n = e.fn("DrainScheduler.settleStartingDeliveries")(function* (
    this: DrainScheduler,
    dc: readonly string[],
    gh: string | null,
  ) {
    let fs = false;
    for (const id of dc) {
      const dI = this.#a.getDelivery(id)?.delivery;
      if (dI?.status !== j(127) || dI.turnId) continue;
      yield* this.#a.markTerminal(id, "interrupted", gh).pipe(b);
      if (this.#f?.store.assignmentForDelivery(id)) yield* this.#f.deliveryFailed(id, E).pipe(b);
      this.#g?.deliverySettled(id, "interrupted");
      fs = true;
    }
    return fs;
  });
  readonly #I = e.fn("DrainScheduler.settleUnstarted")(
    function* (
      this: DrainScheduler,
      cM: string,
      dd: readonly string[],
      aV: () => void,
      ar: string | null,
      ft: boolean,
    ) {
      if (this.#d.isStopping()) return;
      const fu = yield* this.#n(dd, z("error.backend.turnNotStarted"));
      if (!fu) return;
      if (ar) yield* this.#j.closeRoutineThread(ar);
      aV();
      this.#c.emitQueue(cM);
      if (!ft) this.#d.emitError(j(35), z("error.backend.turnStartAbandoned"), cM);
      this.scheduleDrain(cM);
    },
    e.catch((fv) => e.sync(() => this.#d.emitError(j(35), fv.cause))),
  );
  #aa(g_: readonly string[], fw: ActiveAttempt) {
    return c<{
      unstarted: string[];
      forget: string[];
    }>(
      "sts",
      g_.map((id) => {
        const dJ = this.#a.getDelivery(id)?.delivery;
        return [
          id,
          this.#p<boolean>(j(39), {
            deliveryId: id,
            attemptId: fw.id,
          }),
          dJ?.status ?? null,
          dJ?.turnId ?? null,
          this.#k.has(id),
        ];
      }),
    );
  }
  #C(de: readonly string[], fx: ActiveAttempt): void {
    this.#p(j(40), {
      deliveryIds: [...de],
      attemptId: fx.id,
    });
  }
  #aj(fy: eH): string | null | undefined {
    const el = fy.ownTaskId;
    if (el === null) return this.#v(fy)?.activeTurnId;
    const eC = this.#x.threadId(el);
    return this.#b.workingTaskSnapshots(fy.agentId).find((eD) => eD.threadId === eC)?.activeTurnId;
  }
  #L(f6: eH): boolean {
    const em = this.#aj(f6);
    return this.#r(j(115), f6.key) || !this.#e.isReady() || Boolean(em && this.#d.turnRunning(em));
  }
  readonly #T = e.fn("DrainScheduler.settleStalledStart")(function* (
    this: DrainScheduler,
    en: eH,
    bE: readonly string[],
    cN: ActiveAttempt,
    U: string | null,
    $: () => void,
  ) {
    let gN = c<number>("ssw", cN.startedAt, Date.now());
    while (true) {
      yield* e.sleep(gN);
      const c3 = this.#d.isStopping();
      const aQ = c3 ? [] : this.#aa(bE, cN).unstarted;
      const ac = aQ.length > 0 && U !== null && this.#d.turnRunning(U);
      const ci = c<"stop" | "break" | "wait" | "settle-unstarted" | "settle-ended">(
        "ssd",
        c3,
        aQ.length,
        U !== null,
        ac,
        aQ.length > 0 && !ac && this.#L(en),
      );
      if (ci === "stop") return;
      if (ci === j(150)) break;
      if (ci === "wait") {
        gN = W;
        continue;
      }
      if (ci === j(41)) yield* this.#I(en.agentId, aQ, $, null, false);
      else yield* this.#D(en.agentId, aQ, $);
      this.#o(en);
      break;
    }
    this.#C(bE, cN);
  });
  readonly #D = e.fn("DrainScheduler.settleEndedConfirmedStart")(
    function* (this: DrainScheduler, dK: string, df: readonly string[], aW: () => void) {
      yield* this.#n(df, null);
      aW();
      this.#c.emitQueue(dK);
      this.scheduleDrain(dK);
    },
    e.catch((fz) => e.sync(() => this.#d.emitError(j(22), fz.cause))),
  );
  settleUnconfirmedStart(dL: string): e.Effect<void> {
    const cO = this.#k.get(dL);
    return cO ? e.asVoid(O.succeed(cO, undefined)) : e.void;
  }
  modelForTurn(fA: string, fU: string): string | null {
    return this.#p<string | null>(j(42), {
      agentId: fA,
      turnId: fU,
    });
  }
  hasStartingDeliveries(eE: n1.AgentProvider): boolean {
    return (
      this.#p<number>(j(151), {
        provider: eE,
      }) > 0
    );
  }
  #ai(cP: n0.AgentSummary | undefined, cQ: unknown): string | null {
    if (g.isCodexThreadInUse(cQ)) return z("error.provider.codexThreadInUse");
    if (!cP || !(cQ instanceof Error)) return null;
    const dg = cQ.message;
    const bR = g.providerForAgent(cP);
    const b6 = this.#e.status().providers?.find((fV) => fV.id === bR)?.message === dg;
    const f7 = c<"raw" | "sign-in" | "none">(
      "str",
      b6 && bT(dg).some((g0) => aw.has(g0)),
      cQ instanceof ad || (this.#e.signInRequired(bR) && b6),
      cb(dg),
      at(cQ) === "auth",
    );
    if (f7 === "raw") return dg;
    if (f7 === j(118))
      return z("error.provider.signInExpired", {
        provider: g.providerLabel(bR),
      });
    return null;
  }
  #K(bS: eo["delivery"] | undefined): boolean {
    if (!bS) return true;
    return !(this.#f?.store.assignmentForDelivery(bS.id) || this.#g?.ownsDelivery(bS.id));
  }
  #E(fB: string): n1.AgentProvider[] {
    const fC = this.#q.get(fB);
    return fC ? [g.providerForAgent(fC)] : [...n0.AGENT_PROVIDERS];
  }
  #ah(
    fD: n0.AgentSummary,
    c4: "codex" | "claude",
  ): {
    serviceTier?: string | null;
  } {
    const bF = this.#q.get(fD.id) ?? fD;
    return c<{
      serviceTier?: string | null;
    }>("srt", bF.fastMode ?? null, bF.ultrafast === true, bF.model, c4, [
      ...this.#e.accountModels(c4, bF.providerAccountId),
      ...this.#e.listModels(),
    ]);
  }
}
export class DeliveryStartFailed extends f9.TaggedError<DeliveryStartFailed>()("DeliveryStartFailed", {
  cause: f9.Defect(),
}) {}
const { sync: ck, rewrap: b } = d$(DeliveryStartFailed);
