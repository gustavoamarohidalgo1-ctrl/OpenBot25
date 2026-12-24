import type { RoutineMutationOptions, RoutineSchedulerOptions, RoutineTriggerAccess } from "./routine-scheduler-types";

export type { RoutineMutationOptions, RoutineTriggerAccess } from "./routine-scheduler-types";

import { randomUUID as g } from "node:crypto";
import { sortConversationMessages as M } from "@openbot/contracts/conversation-order";
import type {
  RoutineRunConversationEventStatus as aC,
  RoutineConversationEventAction as aX,
  CreateRoutineInput as c9,
  ConversationSnapshot as cr,
  ListRoutineRunsInput as cs,
  QueueDelivery as d8,
  DeleteRoutineInput as da,
  UpdateRoutineInput as db,
  TestRoutineInput as dC,
  RoutineMissedRuns as dc,
  WorkflowRunSource as dd,
  AgentSummary as e3,
  Routine as f3,
  AgentWait as fA,
  AgentEvent as fr,
  RoutineRun as k,
  ConversationMessage as Q,
  RoutineRunConversationEventStatus,
} from "@openbot/contracts/ipc";
import {
  routineRunConversationEventItemType as N,
  routineConversationEventItemType as P,
} from "@openbot/contracts/ipc";
import type { EventRoutine as e4 } from "@openbot/contracts/ipc-events";
import type { DynamicRecord as d9 } from "@openbot/contracts/runtime-values";
import { sourceText as C } from "@openbot/i18n/source";
import { redactText as h, createOpenBotLogger as l } from "@openbot/logging";
import { RoutineInputError as j } from "@openbot/team-client/routine-schedule";
import { Schema as i, Effect as q } from "effect";
import { agentRoutineStore, type AgentRoutineStore as m } from "../agent-routine-store";
import type { AgentStore as fs } from "../agent-store";
import type { AgentWaits as ft } from "../agent-waits/agent-waits";
import { causeHelpers as n } from "../effect-boundary";
import type { MailboxStore as o } from "../mailbox-store";
import { requireNative as p, nativeDocument as r } from "../native-request";
import type { DynamicToolCallParams as b8 } from "../protocol";
import { recordRestartActivity as s } from "../restart-activity";
import * as gp from "../routine-schedule-native";
import type * as n0 from "../routine-store";
import type { RoutineTimer as e5, RoutineDueSource as t } from "../routine-timer";
import { bridgeValue as u } from "../rust-backend";
import { rustRules } from "../rust-logic";
import { WorkflowRunStore as v } from "../workflows/workflow-run-store";
import { feedsWorkingStep as w } from "../workflows/workflow-walk";
import { agentPromptLines as x } from "./agent-catalog";
import * as n1 from "./conversation-runtime";
import type { SkippedRoutineRuns as z } from "./delivery-content";
import * as c from "./routine-tools";
import * as e from "./webhook-routine-tool";
export interface RoutineHooks {
  emit(event: fr): void;
  emitError(code: string, error: unknown, agentId?: string): void;
  emitQueue(agentId: string): void;
  scheduleDrain(agentId: string): void;
  interrupt(agentId: string, turnId: string): q.Effect<void, RoutineOperationFailed>;
  awaitDrain(agentId: string): q.Effect<void, RoutineOperationFailed> | undefined;
  syncMailboxMessages(snapshot: cr): void;
  listAgents(): e3[];
  excludedAgents(): ReadonlySet<string>;
  isRunning(): boolean;
  usageLimited(agentId: string): boolean;
  routineThread(
    agentId: string,
    routineId: string,
    routineName: string,
  ): {
    taskId: string;
    threadId: string;
  } | null;
  waitThread(
    agentId: string,
    taskId: string,
  ): {
    taskId: string;
    threadId: string;
  } | null;
  queueHold(agentId: string, taskId: string | null): string | null;
  routineDeleted(agentId: string, routineId: string): q.Effect<void>;
  checkScriptSkips(run: k, checkScript: string): q.Effect<boolean>;
  forkRun(run: q.Effect<void>): void;
}
type ToolStartResult =
  | {
      a: "none";
    }
  | {
      a: "list" | "create" | "createWebhook" | "updateWebhook" | "update" | "delete" | "test";
      g: string;
      r: d9;
    };
type InterruptPlan = {
  awaitDrain: boolean;
  startError: boolean;
  indices: number[];
  turns: string[];
};
type LastRunView = {
  status: k["status"];
  at: string;
  skipped?: {
    scheduledFor: string;
    until?: string;
    count?: number;
    moreThan?: number;
  };
  reason?: string;
};
type EnqueueInput = Parameters<o["enqueue"]>[0];
const f = l("routine-scheduler");
const rules = rustRules("coordinationRules");
type RoutineDelivery =
  | { action: "none" }
  | { action: "requeue"; status: "queued"; error: string | null }
  | { action: "record"; status: RoutineRunConversationEventStatus; error: string | null };

const af = 10_000;
const R = "Skipped: OpenBot did not start the routine at the scheduled time. OpenBot does not know why.";
const ag = new FinalizationRegistry<number>((dQ) => {
  try {
    d<null>("rtd", dQ);
  } catch {
    return;
  }
});
function d<T>(op: string, ...a: unknown[]): T {
  return p(
    r<T>(
      "json",
      JSON.stringify(
        u({
          op: `schedulerVoiceLogic.${op}`,
          a,
        }),
      ),
    ),
  );
}
function D(a: number): string {
  return d<string>("txt", a);
}
function S(fB: RoutineScheduler): number {
  const bY = d<number>("rtc");
  ag.register(fB, bY);
  return bY;
}
export class RoutineScheduler implements t {
  readonly #L = S(this);
  readonly #G: fs;
  readonly #c: o;
  readonly #b: n1.ConversationRuntime;
  readonly #e: RoutineHooks;
  readonly #a: m;
  readonly #p: v;
  readonly #H: ft;
  readonly #M: e5;
  readonly #s: () => string;
  readonly #v: (() => e.WebhookRoutineWriter) | undefined;
  #l<T>(op: string, ea: d9 = {}): T {
    return d<T>("rts", this.#L, op, ea);
  }
  #I<T>(op: string, eb: d9 = {}): T {
    const aO = d<
      | {
          ok: true;
          v: T;
        }
      | {
          ok: false;
          e: string;
          p: boolean;
        }
    >("rtp", this.#L, op, eb);
    if (!aO.ok) throw aO.p ? new Error(aO.e) : new j(aO.e);
    return aO.v;
  }
  #t(ec: string): boolean {
    return this.#l<boolean>("deletionAgentHas", {
      agentId: ec,
    });
  }
  #D(ed: string): void {
    this.#l("deletionAgentAdd", {
      agentId: ed,
    });
  }
  #A(ee: string): void {
    this.#l("deletionAgentDelete", {
      agentId: ee,
    });
  }
  #y(cu: string, dR: string): void {
    this.#l("deliveryTimezoneSet", {
      deliveryId: cu,
      timezone: dR,
      limit: af,
    });
  }
  #B(ef: string, de: string): void {
    this.#l("checkingRoutineAdd", {
      g: ef,
      r: de,
    });
  }
  #w(eg: string, df: string): void {
    this.#l("checkingRoutineDelete", {
      g: eg,
      r: df,
    });
  }
  constructor(J: RoutineSchedulerOptions) {
    this.#G = J.store;
    this.#c = J.mailbox;
    this.#b = J.conversation;
    this.#e = J.hooks;
    this.#M = J.timer;
    this.#a = agentRoutineStore(J.store.database);
    this.#p = new v({
      database: J.store.database,
    });
    this.#H = J.waits;
    this.#s = J.timezone ?? c.localTimezone;
    this.#v = J.webhookRoutines;
  }
  noteDeliveryTimezone(cv: string, dS: string): void {
    this.#y(cv, dS);
  }
  turnSenderTimezone(eh: string, e6: string): string | undefined {
    const cw = this.#c.findDeliveriesByTurn(eh, e6).map(({ delivery: bZ }) => [bZ.id, bZ.sender.kind === "user"]);
    return (
      this.#l<string | null>("tsz", {
        d: cw,
      }) ?? undefined
    );
  }
  mayDrain(cx: string): boolean {
    return !this.#t(cx) && !this.#e.excludedAgents().has(cx);
  }
  #q(cy: string): boolean {
    return this.mayDrain(cy) && this.#e.listAgents().some((fC) => fC.id === cy);
  }
  runsTooFarApartForLongCache(ei: string, gi = Date.now()): boolean {
    const dT = this.#a.list(ei).map((cz) => [cz.active, Date.parse(cz.trigger.nextRunAt)]);
    return this.#l<boolean>("rtf", {
      r: dT,
      n: gi,
    });
  }
  list(cA: string): f3[] {
    this.#b.requireKnownAgent(cA);
    return this.#a.list(cA);
  }
  listFor(ej: string): f3[] {
    return this.#a.list(ej);
  }
  hasActiveRuns(bg: (agentId: string) => boolean): boolean {
    const e7 = this.#e.listAgents().map((dg) => {
      const fD = bg(dg.id);
      const f4 = this.#a
        .listRecords(dg.id)
        .flatMap((ek) =>
          this.#a
            .activeRuns(dg.id, ek.id)
            .map((fE) => [
              fE.status,
              fE.deliveryId ? (this.#c.getDelivery(fE.deliveryId)?.delivery.status ?? null) : null,
            ]),
        );
      return {
        w: fD,
        r: f4,
      };
    });
    return this.#l<boolean>("har", {
      g: e7,
    });
  }
  runForDelivery(cB: string): k | null {
    return this.#a.runForDelivery(cB);
  }
  skippedBefore(fF: k): z | null {
    if (fF.kind !== D(152) || fF.source !== undefined) return null;
    const { rows: f5, complete: dU } = this.#a.skippedBefore(fF);
    return this.#l<z | null>(D(153), {
      rows: f5.map(({ count: fG, error: el }) => ({
        count: fG,
        reason: el ? h(el) : null,
      })),
      complete: dU,
      unknownReason: R,
    });
  }
  workflowRunSource(cC: string): dd | null {
    const dD = this.#c.getDelivery(cC)?.delivery.sender;
    return dD?.kind === "routine" ? this.#p.handoffSource(dD.runId) : null;
  }
  workflowStepFeedsWork(aq: string): boolean {
    const aY = this.#c.getDelivery(aq)?.delivery;
    if (aY?.sender.kind !== "routine") return false;
    const fH = this.#p.run(aY.sender.runId);
    if (!fH) return false;
    const fu = this.#p
      .agentStepsOf(fH.id, aY.recipientAgentId)
      .find((br) => br.deliveryId === aq || this.#c.deliveryForKey(`workflow-step:${br.id}`)?.delivery.id === aq);
    return fu !== undefined && w(fH.graph, fu.nodeId);
  }
  timezoneForDelivery(a7: string): string {
    const fI = this.#a.runForDelivery(a7);
    if (fI) return this.#a.getRecord(fI.agentId, fI.routineId)?.timezone || this.#s();
    const dE = this.#c.getDelivery(a7)?.delivery.sender;
    if (dE?.kind === "routine")
      for (const fJ of this.#e.listAgents()) {
        const cD = this.#a.getRecord(fJ.id, dE.routineId);
        if (cD) return cD.timezone || this.#s();
      }
    return this.#s();
  }
  wokenWaits(cE: string): fA[] {
    return this.#H.wokenBy(cE);
  }
  continuesWait(ab: string): boolean {
    const aZ = this.#c.getDelivery(ab)?.delivery;
    if (aZ?.sender.kind !== "routine") return false;
    const e8 = this.#a.run(aZ.sender.runId);
    if (e8?.agentId !== aZ.recipientAgentId || e8.deliveryId === null || e8.deliveryId === ab) return false;
    if (this.#c.taskIdForDelivery(ab) !== null) return true;
    return this.#c.deliveryForKey(`routine-wait:${e8.deliveryId}:chat`)?.delivery.id === ab;
  }
  linkedRunForDelivery(cF: string): k | null {
    const a$ = this.#c.getDelivery(cF)?.delivery;
    if (a$?.sender.kind !== "routine") return null;
    const fK = this.#a.run(a$.sender.runId);
    return fK && fK.agentId !== a$.recipientAgentId ? fK : null;
  }
  quietRunForDelivery(ac: string): boolean {
    const fL = this.#a.runForDelivery(ac) ?? this.linkedRunForDelivery(ac);
    if (fL !== null)
      return this.#l<boolean>("qr", {
        k: fL.kind,
        s: fL.source ?? null,
      });
    return this.workflowRunSource(ac) !== null && !this.workflowStepFeedsWork(ac);
  }
  retriesAfterRestart(cG: string): boolean {
    const dh = this.#a.runForDelivery(cG);
    const cH = dh ? this.#a.getRecord(dh.agentId, dh.routineId) : undefined;
    const fM = dh && cH ? this.#a.listRuns(dh.agentId, dh.routineId, 50, true) : [];
    return this.#l<boolean>("rar", {
      r: dh ?? null,
      t: cH ?? null,
      l: fM.map((em) => ({
        kind: em.kind,
        scheduledFor: em.scheduledFor,
      })),
      n: Date.now(),
    });
  }
  duplicate(bs: string, bt: string, gj: Date): Map<string, f3> {
    return new Map(this.#a.duplicate(bs, bt, gj));
  }
  skipMissed(gk: Date, f6?: n0.RoutineHoldWindow): void {
    this.#a.skipMissed(gk, f6);
  }
  pauseForAgentsHiddenBeforeWork(): number {
    return this.#a.pauseForAgentsHiddenBeforeWork(
      this.#e.listAgents().flatMap((en) => (en.hiddenAt === undefined ? [] : [en.id])),
    ).length;
  }
  create(bu: c9, bv: RoutineMutationOptions = {}): f3 {
    this.#b.requireKnownAgent(bu.agentId);
    const eo =
      bv.recordConversationEvent === false
        ? this.#a.create(bu, new Date())
        : this.#f(
            bu.agentId,
            "created",
            () => this.#a.create(bu, new Date()),
            (ep) => ep,
            bv.turnId,
            undefined,
            bv.sideThreadId,
          );
    this.stateChanged(bu.agentId);
    this.arm();
    return eo;
  }
  update(bw: db, bx: RoutineMutationOptions = {}): f3 {
    this.#b.requireKnownAgent(bw.agentId);
    const eq =
      bx.recordConversationEvent === false
        ? this.#a.update(bw, new Date())
        : this.#f(
            bw.agentId,
            "updated",
            () => this.#a.update(bw, new Date()),
            (er) => er,
            bx.turnId,
            undefined,
            bx.sideThreadId,
          );
    this.stateChanged(bw.agentId);
    this.arm();
    return eq;
  }
  notePausedByRun(es: string, di: string, bS: string): void {
    try {
      this.#a.markPausedByRun(di, {
        scheduledFor: bS,
      });
    } catch (dj) {
      f.warn(D(43), {
        error: dj instanceof Error ? dj.message : String(dj),
      });
      return;
    }
    this.stateChanged(es);
  }
  resumeAfterRunPause(
    et: {
      agentId: string;
      routineId: string;
      updatedAt: string;
    },
    dF: b8 | null,
  ): "resumed" | "kept" | "failed" {
    const { agentId: aP, routineId: by } = et;
    const bz = this.#a.get(aP, by);
    if (bz === null || bz.active || bz.updatedAt !== et.updatedAt) return "kept";
    try {
      this.update(
        {
          agentId: aP,
          routineId: by,
          active: true,
        },
        dF === null
          ? {
              recordConversationEvent: false,
            }
          : this.#k(aP, aP, dF),
      );
      return "resumed";
    } catch (dk) {
      f.warn(D(44), {
        error: dk instanceof Error ? dk.message : String(dk),
      });
      return "failed";
    }
  }
  listRecords(cI: string): n0.OwnedRoutineRecord[] {
    this.#b.requireKnownAgent(cI);
    return this.#a.listRecords(cI);
  }
  listRecordsFor(eu: string): n0.OwnedRoutineRecord[] {
    return this.#a.listRecords(eu);
  }
  getRecord(cJ: string, dl: string): n0.OwnedRoutineRecord | null {
    this.#b.requireKnownAgent(cJ);
    return this.#a.getRecord(cJ, dl);
  }
  saveRecord(ar: string, aD: string | undefined, dm: n0.RoutineRecordInput): n0.OwnedRoutineRecord {
    this.#b.requireKnownAgent(ar);
    const ev =
      dm.trigger.kind === D(156)
        ? this.#f(
            ar,
            aD === undefined ? "created" : "updated",
            () => this.#a.saveRecord(ar, aD, dm, new Date()),
            (fN) => fN,
          )
        : this.#a.saveRecord(ar, aD, dm, new Date());
    this.stateChanged(ar);
    this.arm();
    return ev;
  }
  readonly receiveWebhook = q.fn(D(45))(function* (
    this: RoutineScheduler,
    aQ: string,
    dn: string,
    fO: n0.ReceivedWebhookEvent,
  ) {
    if (!this.mayDrain(aQ))
      return {
        kind: "unavailable",
      } as const;
    const b9 = yield* b(() => this.#a.receiveWebhook(aQ, dn, fO));
    if (b9.kind === "started")
      yield* this.#m(b9.run).pipe(
        q.catch((ew) => q.sync(() => this.#e.emitError("routine_delivery_failed", ew.cause, aQ))),
      );
    yield* b(() => this.stateChanged(aQ));
    return b9;
  }, q.uninterruptible);
  readonly delete = q.fn(D(47))(function* (
    this: RoutineScheduler,
    ex: da,
    bA: RoutineMutationOptions & RoutineTriggerAccess = {},
  ) {
    const F = ex.agentId;
    const au = ex.routineId;
    const cK = yield* b(() => {
      this.#b.requireKnownAgent(F);
      const bB = this.#a.getRecord(F, au);
      if (!bB || (bB.trigger.kind === D(159) && !bA.webhook)) throw new j(C("error.backend.routineGone"));
      if (this.#t(F)) throw new j(C("error.backend.routineDeletionBusy"));
      return bB;
    });
    yield* q.acquireUseRelease(
      q.sync(() => this.#D(F)),
      () =>
        q.gen(
          {
            self: this,
          },
          function* () {
            const a_ = yield* this.#n(F, this.#a.activeRuns(F, au));
            yield* b(() => {
              const a8 = this.#u(F, au, a_);
              if (bA.recordConversationEvent === false || cK.trigger.kind !== D(156))
                n1.withDatabaseTransaction(
                  this.#G.database,
                  () => {
                    for (const ey of a8) {
                      if (ey.status === D(148) && ey.deliveryId)
                        if (this.#c.getDelivery(ey.deliveryId)?.delivery.status === D(148))
                          this.#c.cancelNow(F, ey.deliveryId);
                      this.#a.updateRunStatus(ey.id, "cancelled");
                    }
                    this.#h(F, au);
                    this.#a.delete(F, au);
                  },
                  () => this.#c.restorePersistedState(),
                );
              else
                this.#f(
                  F,
                  "deleted",
                  () => this.#a.delete(F, au),
                  () => cK,
                  bA.turnId,
                  {
                    beforeMutate: (dV) => {
                      const U: Q[] = [];
                      for (const ez of a8) {
                        if (ez.status === D(148) && ez.deliveryId)
                          if (this.#c.getDelivery(ez.deliveryId)?.delivery.status === D(148))
                            this.#c.cancelNow(F, ez.deliveryId);
                        U.push(this.#o(dV, ez, "cancelled").message);
                      }
                      this.#h(F, au);
                      return U;
                    },
                    onRollback: () => this.#c.restorePersistedState(),
                  },
                );
              this.#e.emitQueue(F);
              this.stateChanged(F);
              this.arm();
            });
          },
        ),
      () =>
        q.sync(() => {
          this.#A(F);
          if (this.#c.nextQueued(F)) this.#e.scheduleDrain(F);
        }),
    );
    yield* this.#e.routineDeleted(F, au);
  }, q.uninterruptible);
  readonly stopRun = q.fn(D(48))(function* (
    this: RoutineScheduler,
    ca: {
      agentId: string;
      routineId: string;
      runId: string;
    },
  ) {
    const aE = ca.agentId;
    const fv = yield* b(() => {
      const fw = this.#a.activeRuns(aE, ca.routineId).filter((gl) => gl.id === ca.runId);
      for (const e9 of fw) {
        this.#d(e9, "cancelled");
        if (e9.deliveryId && this.#c.getDelivery(e9.deliveryId)?.delivery.status === D(148))
          this.#c.cancelNow(aE, e9.deliveryId);
      }
      return fw;
    });
    if (fv.length === 0) return;
    yield* this.#n(aE, fv).pipe(
      q.catch((eA) =>
        q.sync(() =>
          f.warn(D(49), {
            runId: ca.runId,
            cause: String(eA.cause),
          }),
        ),
      ),
    );
    yield* b(() => {
      this.#e.emitQueue(aE);
      this.stateChanged(aE);
      if (this.#c.nextQueued(aE)) this.#e.scheduleDrain(aE);
    });
  }, q.uninterruptible);
  readonly test = q.fn(D(50))(function* (this: RoutineScheduler, dp: dC, fa: RoutineTriggerAccess = {}) {
    if (!fa.webhook)
      yield* b(() => {
        if (this.getRecord(dp.agentId, dp.routineId)?.trigger.kind === D(159))
          throw new j(C("error.backend.routineGone"));
      });
    return yield* this.runWithPayload({
      ...dp,
      payload: "",
      source: "test",
    });
  });
  readonly runWithPayload = q.fn(D(51))(function* (
    this: RoutineScheduler,
    bC: dC & {
      payload: string;
      source: "test" | "script";
      waitId?: string;
    },
  ) {
    const cb = bC.agentId;
    const gm = yield* b(() => {
      if (!this.mayDrain(cb)) throw new j(C("error.backend.routineWaitForAgent"));
      this.#b.requireKnownAgent(cb);
      const ah = this.#a.getRecord(cb, bC.routineId);
      if (!ah) throw new j(C("error.backend.routineGone"));
      const cL = bC.payload.trim();
      const cc = cL
        ? x("eventPayload", {
            instruction: ah.instruction,
            payload: cL,
          }).join("\n")
        : ah.instruction;
      return this.#a.createRun(
        {
          id: ah.id,
          agentId: ah.ownerId,
          name: ah.name,
          instruction: cc,
        },
        null,
        bC.source,
        new Date().toISOString(),
      );
    });
    const fb = yield* this.#m(gm, bC.waitId ?? null);
    yield* b(() => this.stateChanged(cb));
    return fb;
  }, q.uninterruptible);
  importRuns(bD: string, bE: string, f7: readonly n0.ImportedRoutineRun[]): string[] {
    this.#b.requireKnownAgent(bD);
    if (!this.#a.getRecord(bD, bE)) throw new j(C("error.backend.routineGone"));
    return this.#a.importRuns(bD, bE, f7);
  }
  listRuns(a0: cs, cd = false): k[] {
    this.#b.requireKnownAgent(a0.agentId);
    if (!this.#a.getRecord(a0.agentId, a0.routineId)) throw new j(C("error.backend.routineGone"));
    return this.#a.listRuns(a0.agentId, a0.routineId, a0.limit, cd);
  }
  handleTool(fc: b8, bF: string, aF: () => boolean): q.Effect<c.OpenBotToolResponse | null, RoutineOperationFailed> {
    return this.#J(fc, bF, aF).pipe(
      q.catchDefect((fP) =>
        q.fail(
          new RoutineOperationFailed({
            cause: fP,
          }),
        ),
      ),
      q.catch((bG) => (bG.cause instanceof j ? q.succeed(c.openBotToolFailure(bG.cause.message)) : q.fail(bG))),
    );
  }
  #k(cM: string, bH: string, ce: b8): RoutineMutationOptions {
    if (cM !== bH) return {};
    const ap = this.#b.publicThreadId(cM, ce.threadId);
    return this.#b.isTaskThread(ap)
      ? {
          turnId: ce.turnId,
          sideThreadId: ap,
        }
      : {
          turnId: ce.turnId,
        };
  }
  #x(cN: string): string {
    try {
      this.#b.requireKnownAgent(cN);
    } catch (dq) {
      throw new j(dq instanceof Error ? dq.message : String(dq));
    }
    return cN;
  }
  #j(f8: d9): string {
    return this.#I<{
      r: string;
    }>("trid", {
      a: f8,
    }).r;
  }
  readonly #J = q.fn("RoutineScheduler.handleTool")(function* (
    this: RoutineScheduler,
    ax: b8,
    B: string,
    L: () => boolean,
  ) {
    const aR = ax.turnId;
    const al = this.#I<ToolStartResult>("ts", {
      t: ax.tool,
      a: ax.arguments === undefined ? null : ax.arguments,
      s: B,
    });
    if (al.a === "none") return null;
    const A = this.#x(al.g);
    const av = al.r;
    if (al.a === "list") {
      const fx = this.#I<{
        r: string | null;
      }>("tlp", {
        a: av,
      });
      const bk = fx.r === null ? null : this.#i(A, fx.r).id;
      const eB = (eC: { id: string }) => bk === null || eC.id === bk;
      const b$ = this.list(A)
        .filter(eB)
        .map((bI) => ({
          ...bI,
          ...(bk === null ? c.routineListInstruction(bI.instruction) : {}),
          lastRun: this.#K(A, bI.id),
        }));
      return c.openBotToolResult({
        routines: b$,
        ...(b$.some((eD) => D(52) in eD)
          ? {
              truncatedInstructions: c.ROUTINE_LIST_TRUNCATION_NOTE,
            }
          : {}),
        webhookRoutines: this.#a.listRecords(A).flatMap((ai) =>
          ai.trigger.kind === "webhook" && eB(ai)
            ? [
                {
                  ...e.webhookRoutineSummary({
                    ...ai,
                    trigger: ai.trigger,
                  }),
                  ...(bk === null
                    ? {}
                    : {
                        instruction: ai.instruction,
                      }),
                  lastRun: this.#K(A, ai.id),
                },
              ]
            : [],
        ),
      });
    }
    if (al.a === D(163)) {
      const dW = this.list(A).map((cO) => [cO.id, cO.name]);
      const f9 = this.#I<{
        i: c9;
      }>("tcp", {
        a: av,
        g: A,
        s: B,
        z: av.timezone === undefined ? (this.turnSenderTimezone(B, aR) ?? this.#s()) : "",
        x: dW,
      });
      return c.openBotToolResult(this.create(f9.i, this.#k(A, B, ax)));
    }
    if (al.a === D(164)) {
      const dX = this.#z(L);
      const dY = this.#a.listRecords(A).map((cQ) => [cQ.id, cQ.name]);
      const ga = this.#I<{
        f: n0.RoutineRecordInput & {
          agentId: string;
        };
      }>("twp", {
        m: D(163),
        a: av,
        g: A,
        z: this.turnSenderTimezone(B, aR) ?? this.#s(),
        x: dY,
      });
      const cP = yield* dX.save({
        ...ga.f,
        ...e.webhookToolTrigger(av),
      });
      const dG = A === B ? aR : undefined;
      const dZ = this.#r(A, "created", cP, dG);
      return c.openBotToolResult(e.webhookRoutineToolResult(cP, dZ && dG !== undefined));
    }
    if (al.a === D(165)) {
      const d$ = this.#z(L);
      const aH = this.#j(av);
      const aj = this.#a.getRecord(A, aH);
      if (aj?.trigger.kind !== "webhook")
        throw new j(
          this.#l<string>("wrm", {
            m: D(166),
            r: aH,
          }),
        );
      const d_ = this.#a.listRecords(A).map((cS) => [cS.id, cS.name]);
      const gb = this.#I<{
        f: n0.RoutineRecordInput & {
          agentId: string;
          routineId: string;
        };
      }>("twp", {
        m: D(167),
        a: av,
        g: A,
        r: aH,
        z: aj.timezone,
        c: {
          a: aj.active,
          n: aj.name,
          i: aj.instruction,
        },
        x: d_,
      });
      const cR = yield* d$.save({
        ...gb.f,
        ...e.webhookToolTrigger(av, aj.trigger),
      });
      const dH = A === B ? aR : undefined;
      const d0 = this.#r(A, "updated", cR, dH);
      return c.openBotToolResult(e.webhookRoutineToolResult(cR, d0 && dH !== undefined, true));
    }
    if (al.a === D(167)) {
      const cT = this.#I<{
        i: db;
      }>("tup", {
        a: av,
        g: A,
        s: B,
      });
      if (this.#i(cT.i.agentId, cT.i.routineId).trigger.kind === D(159))
        throw new j(
          this.#l<string>("wrm", {
            m: D(167),
            r: cT.i.routineId,
          }),
        );
      return c.openBotToolResult(this.update(cT.i, this.#k(cT.i.agentId, B, ax)));
    }
    if (al.a === D(168)) {
      const am = this.#j(av);
      if (this.#i(A, am).trigger.kind === D(159))
        yield* this.#z(L).delete({
          agentId: A,
          routineId: am,
        });
      else
        yield* this.delete(
          {
            agentId: A,
            routineId: am,
          },
          A === B
            ? {
                turnId: aR,
              }
            : {},
        );
      return c.openBotToolResult({
        deleted: true,
        agentId: A,
        routineId: am,
      });
    }
    const aG = this.#j(av);
    if (this.#i(A, aG).trigger.kind === D(159))
      throw new j(
        this.#l<string>("wrm", {
          m: "test",
          r: aG,
        }),
      );
    return c.openBotToolResult(
      yield* this.test({
        agentId: A,
        routineId: aG,
      }),
    );
  });
  readonly resumePendingRuns = q.fn(D(53))(function* (this: RoutineScheduler) {
    const eE = yield* b(() => this.#a.pendingRuns());
    for (const gn of eE) yield* this.#E(gn, D(54));
  });
  reconcileDelivery(X: d8): boolean {
    if (X.sender.kind !== "routine") return false;
    const cU = this.#a.runForDelivery(X.id);
    if (!cU) return false;
    const aS = rules<RoutineDelivery>("routineDelivery", {
      runStatus: cU.status,
      runError: cU.error,
      deliveryStatus: X.status,
      deliveryError: X.error,
      noReason: C("error.backend.routineRunFailedNoReason"),
    });
    if (aS.action === "none") return false;
    if (aS.action === "requeue") this.#a.updateRunStatus(cU.id, aS.status, aS.error);
    else this.#d(cU, aS.status, aS.error);
    return true;
  }
  markNeedsAttention(dI: string | null): void {
    if (!dI) return;
    const b_ = this.#c.findDeliveryByTurn(dI);
    if (b_?.delivery.sender.kind !== D(125)) return;
    const fQ = this.#a.runForDelivery(b_.delivery.id);
    if (!fQ || fQ.status === D(55)) return;
    this.#g(fQ, "needs-attention");
  }
  runsTurn(fd: string): boolean {
    return this.#c.findDeliveryByTurn(fd)?.delivery.sender.kind === D(125);
  }
  markRunningForTurn(dJ: string | null): void {
    if (!dJ) return;
    const b0 = this.#c.findDeliveryByTurn(dJ);
    if (b0?.delivery.sender.kind !== D(125)) return;
    const gc = this.#a.runForDelivery(b0.delivery.id);
    if (gc?.status !== D(55)) return;
    this.#g(gc, "running");
  }
  stateChanged(eF: string): void {
    this.#e.emit({
      type: "routines-changed",
      agentId: eF,
    });
  }
  arm(): void {
    this.#M.arm();
  }
  nextDueAt(): string | null {
    return this.#a.nextDueAt([...this.#e.excludedAgents()]);
  }
  readonly processDue = q.fn(D(57))(function* (
    this: RoutineScheduler,
    fR = new Date(),
    fe: () => boolean = () => true,
  ) {
    const Y = new Set<string>();
    const V = new Set<string>();
    yield* q
      .gen(
        {
          self: this,
        },
        function* () {
          const cf = yield* b(() => this.#a.due(fR, [...this.#e.excludedAgents()]));
          for (const eG of cf) {
            if (!fe()) break;
            if (this.#e.excludedAgents().has(eG.routine.agentId)) continue;
            const fS = yield* b(() => {
              const Z = this.#a.get(eG.routine.agentId, eG.routine.id);
              if (!Z) return null;
              const { agentId: aw, id, trigger: $, limitPolicy: cg } = Z;
              const bl = this.#l<"stale" | "once" | "open" | "inspect">(D(169), {
                c: Z,
                d: {
                  triggerId: eG.triggerId,
                  nextRunAt: eG.nextRunAt,
                },
              });
              if (bl === D(170)) return null;
              if (bl === "once") {
                const fg = this.#a.createRun(Z, $.id, "scheduled", $.nextRunAt);
                this.#a.completeTrigger(id, $.id, fR);
                Y.add(aw);
                return fg;
              }
              const eH = new Date($.nextRunAt);
              const { scheduledFor: aA, nextRunAt: bJ } = gp.collapseMissedOccurrencesNative(
                $.schedule,
                Z.timezone,
                eH,
                fR,
              );
              const aI =
                bl === "open"
                  ? bl
                  : this.#l<"open" | "checkLimit" | "run">("recurringAction", {
                      limitPolicy: cg,
                      deliveries: this.#a
                        .activeRuns(aw, id)
                        .map(({ deliveryId: ba }) => (ba ? (this.#c.getDelivery(ba)?.delivery.status ?? null) : null)),
                    });
              const a9 =
                aI === "open"
                  ? C("status.agent.routineSkippedRunOpen")
                  : aI === D(171) && this.#e.usageLimited(aw)
                    ? C("status.agent.routineSkippedUsageLimit")
                    : null;
              Y.add(aw);
              if (a9) {
                this.#a.skipOccurrences(Z, eH, aA, bJ, a9);
                if (aI === "open") V.add(aw);
                return null;
              }
              const ff = this.#a.createRun(Z, $.id, "scheduled", aA.toISOString());
              this.#a.advanceTrigger(id, $.id, bJ.toISOString());
              return ff;
            });
            if (fS && !fS.deliveryId) yield* this.#E(fS, D(46));
          }
        },
      )
      .pipe(
        q.catch((eI) => q.sync(() => this.#e.emitError(D(58), eI.cause))),
        q.ensuring(
          q.sync(() => {
            for (const eJ of Y) this.stateChanged(eJ);
            for (const eK of V) this.#e.scheduleDrain(eK);
          }),
        ),
      );
  });
  readonly #E = q.fn("RoutineScheduler.dispatchRun")(function* (this: RoutineScheduler, fh: k, ch: string) {
    const bm = fh.agentId;
    const ci = fh.routineId;
    const cV = this.#m(fh).pipe(
      q.asVoid,
      q.catch((eL) => q.sync(() => this.#e.emitError(ch, eL.cause, bm))),
    );
    const a1 = yield* b(() => fh.kind === D(152) && Boolean(this.#a.getRecord(bm, ci)?.checkScript)).pipe(
      q.catch(() => q.succeed(false)),
    );
    if (!a1) return yield* cV;
    this.#B(bm, ci);
    this.#e.forkRun(cV.pipe(q.ensuring(q.sync(() => this.#w(bm, ci)))));
  });
  readonly enqueueHandoff = q.fn(D(59))(function* (
    this: RoutineScheduler,
    a2: {
      run: Pick<k, "id" | "routineId" | "routineName" | "scheduledFor">;
      agentId: string;
      text: string;
      sourcePaths?: readonly string[];
      idempotencyKey: string;
    },
  ) {
    const a3 = yield* b(() => {
      const eN = this.#e.listAgents().find((ds) => ds.id === a2.agentId);
      if (!eN)
        throw new Error(
          C("error.agent.unknown", {
            id: a2.agentId,
          }),
        );
      return eN;
    });
    const aJ = yield* b(() => this.#c.prepareDelivery([a3.id]));
    yield* b(aJ);
    const bT = this.#l<EnqueueInput>("eni", {
      m: D(172),
      g: a3.id,
      r: a2.run,
      t: a2.text,
      sp: [...(a2.sourcePaths ?? [])],
      k: a2.idempotencyKey,
    });
    const eM = yield* this.#c.enqueue(bT).pipe(
      q.mapError(
        (eO) =>
          new RoutineOperationFailed({
            cause: eO.cause,
          }),
      ),
    );
    const bb = eM.deliveries[0]?.id;
    if (!bb)
      return yield* new RoutineOperationFailed({
        cause: new Error(D(60)),
      });
    yield* b(() => {
      const b1 = this.#b.ensureSnapshot(a3.id, a3.threadId);
      this.#e.syncMailboxMessages(b1);
      this.#e.emit({
        type: "agents-changed",
        agents: this.#e.listAgents(),
      });
      this.#b.emitConversation(b1);
      this.#e.emitQueue(a3.id);
      this.#e.scheduleDrain(a3.id);
    });
    return bb;
  }, q.uninterruptible);
  readonly #m = q.fn("RoutineScheduler.enqueueRun")(function* (
    this: RoutineScheduler,
    a4: k,
    cj: string | null = null,
  ) {
    const H = a4.agentId;
    const W = a4.routineId;
    const ad = a4.id;
    const bn = yield* b(() => this.#a.getRecord(H, W));
    const cW = yield* b(() => {
      if (bn?.limitPolicy !== "skip" || !this.#e.usageLimited(H)) return null;
      const dt = this.#d(a4, "cancelled");
      this.stateChanged(H);
      return dt;
    });
    if (cW) return cW;
    if (bn?.checkScript && a4.kind === D(152)) {
      const fT = yield* this.#e.checkScriptSkips(a4, bn.checkScript).pipe(q.interruptible);
      const cX = yield* b(() => {
        const dK = this.#a.activeRuns(H, W).some((fU) => fU.id === ad);
        const ck = this.#l<"list" | "cancel" | "succeed" | "none">("csa", {
          a: dK,
          g: dK ? this.#q(H) : false,
          s: fT,
        });
        if (ck === "list")
          return (
            this.#a.listRuns(H, W).find((fV) => fV.id === ad) ?? {
              ...a4,
              status: "cancelled" as const,
            }
          );
        if (ck === "cancel") return this.#a.updateRunStatus(ad, "cancelled", null);
        if (ck === "succeed") return this.#a.updateRunStatus(ad, "succeeded", null);
        return null;
      });
      if (cX) {
        this.stateChanged(H);
        return cX;
      }
    }
    s();
    const aK = yield* b(() => this.#c.prepareDelivery([H]));
    const O = yield* this.#G.getOrCreate(H).pipe(toRoutineOperationFailed);
    return yield* q
      .gen(
        {
          self: this,
        },
        function* () {
          yield* b(aK);
          const cl = yield* b(() => {
            const bc = cj ? this.#H.sideThreadOfWait(O.id, cj) : null;
            const bd = bc ? this.#e.waitThread(O.id, bc) : null;
            if (bd) return bd;
            return bn?.runIn === D(176) ? this.#e.routineThread(O.id, W, a4.routineName) : null;
          });
          const bU = this.#l<EnqueueInput>("eni", {
            m: "run",
            g: O.id,
            r: a4,
            tid: cl?.taskId ?? null,
          });
          const eP = yield* this.#c.enqueue(bU).pipe(toRoutineOperationFailed);
          const E = eP.deliveries[0]?.id;
          if (!E)
            return yield* new RoutineOperationFailed({
              cause: new Error(D(62)),
            });
          const bo = yield* b(() => {
            if (!this.#a.activeRuns(H, W).some((fW) => fW.id === ad)) {
              if (this.#c.getDelivery(E)?.delivery.status === D(148)) this.#c.cancelNow(O.id, E);
              return this.#a.listRuns(H, W).find((fX) => fX.id === ad) ?? null;
            }
            try {
              return this.#a.attachDelivery(ad, E);
            } catch (fY) {
              if (this.#c.getDelivery(E)?.delivery.status === D(148)) this.#c.cancelNow(O.id, E);
              if (!this.#a.getRecord(H, W)) throw new j(C("error.backend.routineGone"));
              throw fY;
            }
          });
          if (bo?.deliveryId !== E) {
            yield* b(() => this.#e.emitQueue(O.id));
            return (
              bo ?? {
                ...a4,
                status: "cancelled" as const,
              }
            );
          }
          const bh = yield* b(() => this.#H.wakeForRun(a4, E, cj, cl?.taskId ?? null));
          for (const [fi, eQ] of bh) yield* this.#C(a4, O, fi, eQ, E);
          if (cl) {
            yield* b(() => {
              this.#e.emitQueue(O.id);
              this.#e.scheduleDrain(O.id);
            });
            return bo;
          }
          const d1 = yield* b(() => {
            const cY = this.#b.ensureSnapshot(O.id, O.threadId);
            this.#e.syncMailboxMessages(cY);
            return cY;
          });
          yield* b(() => {
            this.#b.emitConversation(d1, D(63), {
              routineId: W,
              runId: ad,
            });
            this.#e.emitQueue(O.id);
            this.#e.scheduleDrain(O.id);
          });
          return bo;
        },
      )
      .pipe(
        q.tapError((eR) =>
          b(() => {
            const du = eR.cause;
            if (this.#a.getRecord(H, W)) this.#d(a4, "failed", du instanceof Error ? du.message : String(du));
            this.stateChanged(H);
          }),
        ),
      );
  }, q.uninterruptible);
  readonly #C = q.fn("RoutineScheduler.wakeInRequestChat")(function* (
    this: RoutineScheduler,
    go: k,
    eS: {
      id: string;
      threadId: string | null;
    },
    aT: string | null,
    eT: readonly string[],
    I: string,
  ) {
    const _ = eS.id;
    const bK = (eU: { cause: unknown }) =>
      q.sync(() => {
        f.warn(D(64), {
          agentId: _,
          error: eU.cause,
        });
        return I;
      });
    const cZ = yield* q
      .gen(
        {
          self: this,
        },
        function* () {
          const c$ = aT === null ? null : yield* b(() => this.#e.waitThread(_, aT));
          if (aT !== null && !c$) return I;
          const bV = this.#l<EnqueueInput>("eni", {
            m: "wake",
            g: _,
            r: go,
            tid: aT,
            rid: I,
          });
          const eV = yield* this.#c.enqueue(bV);
          return eV.deliveries[0]?.id ?? I;
        },
      )
      .pipe(q.catch(bK));
    yield* b(() => {
      this.#H.markWoken(_, eT, cZ);
      if (cZ === I) return;
      if (aT === null) {
        const b2 = this.#b.ensureSnapshot(_, eS.threadId);
        this.#e.syncMailboxMessages(b2);
        this.#b.emitConversation(b2);
      }
      this.#e.emitQueue(_);
      this.#e.scheduleDrain(_);
    }).pipe(q.catch(bK));
  });
  #u(eW: string, dv: string, a5: k[]): k[] {
    const eX = this.#a.activeRuns(eW, dv).map((fZ) => ({
      r: fZ,
      s: fZ.deliveryId ? (this.#c.getDelivery(fZ.deliveryId)?.delivery.status ?? null) : null,
    }));
    return this.#l<k[]>("rcd", {
      c: eX,
      i: a5,
    });
  }
  #h(c_: string, dw: string): void {
    for (const be of this.#c.queuedDeliveryIds(c_)) {
      const dL = this.#c.getDelivery(be)?.delivery.sender;
      if (dL?.kind === "routine" && dL.routineId === dw) this.#c.cancelNow(c_, be);
    }
  }
  readonly #n = q.fn("RoutineScheduler.interruptRuns")(function* (this: RoutineScheduler, aU: string, eY: k[]) {
    const fy = eY.map((gd) => {
      if (!gd.deliveryId) return [false, null, null];
      const b3 = this.#c.getDelivery(gd.deliveryId)?.delivery;
      return [true, b3?.status ?? null, b3?.turnId ?? null];
    });
    const dM = this.#l<InterruptPlan>("inp", {
      r: fy,
    });
    if (dM.awaitDrain) {
      const eZ = this.#e.awaitDrain(aU);
      if (eZ) yield* eZ;
    }
    const dx = dM.awaitDrain
      ? eY.map((ge) => {
          if (!ge.deliveryId) return [false, null, null];
          const b4 = this.#c.getDelivery(ge.deliveryId)?.delivery;
          return [true, b4?.status ?? null, b4?.turnId ?? null];
        })
      : fy;
    const an = dM.awaitDrain
      ? this.#l<InterruptPlan>("inp", {
          r: dx,
        })
      : dM;
    if (an.startError)
      return yield* new RoutineOperationFailed({
        cause: new Error(C("error.backend.routineRunStarting")),
      });
    const ak = an.indices.flatMap((f$) => {
      const gf = eY[f$];
      return gf ? [gf] : [];
    });
    if (an.turns.length === 0) return ak;
    if (!this.#G.activeProviderSession(aU) && !this.#b.hasRoutineSession(aU))
      return yield* new RoutineOperationFailed({
        cause: new Error(C("error.backend.routineRunNoSession")),
      });
    for (const fj of an.turns) yield* this.#e.interrupt(aU, fj);
    return ak;
  });
  #g(fk: k, cm: "needs-attention" | "running"): void {
    const cn = fk.deliveryId;
    try {
      this.#d(fk, cm);
      this.stateChanged(fk.agentId);
    } catch (f_) {
      this.#e.emitError(D(22), f_, fk.agentId);
      queueMicrotask(() => {
        const aa = cn ? this.#a.runForDelivery(cn) : undefined;
        const e$ = this.#l<boolean>("ird", {
          d: Boolean(cn),
          c: aa !== undefined && aa !== null,
          s: aa?.status ?? null,
          t: cm,
        });
        if (!e$ || !aa) return;
        try {
          this.#d(aa, cm);
          this.stateChanged(aa.agentId);
        } catch (c0) {
          this.#e.emitError(D(22), c0, aa.agentId);
        }
      });
    }
  }
  #d(c1: k, bp: aC, e_: string | null = null): k {
    if (c1.status === bp && c1.error === e_) return c1;
    const d2 = this.#G.database;
    return this.#b.withConversationTransaction(c1.agentId, ({ threadId: d3, snapshot: K }) => {
      const bf = this.#o(K, c1, bp, e_);
      M(K.messages);
      K.revision = d2.appendConversationMessage({
        agentId: c1.agentId,
        threadId: d3,
        activeTurnId: K.activeTurnId,
        message: bf.message,
        eventType: `routine.run-${bp}`,
        detail: {
          routineId: c1.routineId,
          runId: c1.id,
          status: bp,
        },
      });
      return {
        result: bf.run,
        snapshot: K,
      };
    });
  }
  #o(
    d4: cr,
    fl: k,
    dN: aC,
    f0: string | null = null,
  ): {
    run: k;
    message: Q;
  } {
    const c2 = this.#a.updateRunStatus(fl.id, dN, f0);
    const c3 = this.#l<Q>("rmsg", {
      i: g(),
      x: fl.routineName,
      a: c2.updatedAt,
      y: N(dN, fl.routineId, fl.id),
    });
    d4.messages.push(c3);
    return {
      run: c2,
      message: c3,
    };
  }
  #K(c4: string, dy: string): LastRunView | null {
    const c5 = this.#a.listRuns(c4, dy, 1, true)[0];
    if (!c5) return null;
    const bq: dc | undefined = c5.missed;
    const e0 = c5.error ? h(c5.error) : null;
    const gg = e0 || bq ? null : this.#F(c4, c5);
    return this.#l<LastRunView>("lrv", {
      s: c5.status,
      a: c5.updatedAt,
      m: Boolean(bq),
      f: c5.scheduledFor,
      u: bq?.until ?? null,
      c: bq?.count ?? 0,
      e: e0,
      h: gg,
    });
  }
  #F(e1: string, gh: k): string | null {
    const co = gh.deliveryId;
    if (gh.status !== D(148) || !co) return null;
    if (this.#c.getDelivery(co)?.delivery.status !== D(148)) return null;
    return this.#e.queueHold(e1, this.#c.taskIdForDelivery(co));
  }
  #i(bL: string, aL: string): n0.OwnedRoutineRecord {
    const c6 = this.#a.getRecord(bL, aL);
    if (c6) return c6;
    const dz = this.#a.list(bL).find((dA) => dA.trigger.id === aL);
    throw new j(
      this.#l<string>("trm", {
        g: bL,
        r: aL,
        o: dz
          ? {
              n: dz.name,
              i: dz.id,
            }
          : null,
      }),
    );
  }
  #z(aM: () => boolean): e.WebhookRoutineWriter {
    const b5 = this.#v?.();
    if (!b5)
      throw new j(
        this.#l<string>("wtm", {
          m: D(157),
        }),
      );
    if (!aM())
      throw new j(
        this.#l<string>("wtm", {
          m: D(177),
        }),
      );
    return b5;
  }
  #r(c7: string, fm: "created" | "updated", e2: e4, fo: string | undefined): boolean {
    try {
      this.#f(
        c7,
        fm,
        () => e2,
        (f1) => f1,
        fo,
      );
      return true;
    } catch (f2) {
      this.#e.emitError(D(65), f2, c7);
      return false;
    }
  }
  #f<T>(
    bM: string,
    cp: aX,
    fp: () => T,
    bW: (result: T) => Pick<f3, "id" | "name">,
    fq?: string,
    ae?: {
      beforeMutate?: (snapshot: cr) => readonly Q[];
      onRollback?: () => void;
    },
    aB?: string,
  ): T {
    const d5 = this.#G.database;
    const dO = ({ threadId: d6, snapshot: G }: n1.ConversationTransaction) => {
      const a6 = ae?.beforeMutate?.(G) ?? [];
      const dP = fp();
      const aV = bW(dP);
      const bN = this.#l<Q>("cmsg", {
        i: g(),
        t: fq ?? null,
        x: aV.name,
        a: new Date().toISOString(),
        y: P(cp, aV.id),
      });
      G.messages.push(bN);
      M(G.messages);
      G.revision = d5.persistConversationChanges({
        agentId: bM,
        threadId: d6,
        activeTurnId: G.activeTurnId,
        changedMessages: [...a6, bN],
        eventType: `routine.${cp}`,
        detail: {
          action: cp,
          routineId: aV.id,
          routineName: aV.name,
          messageId: bN.id,
        },
      });
      return {
        result: dP,
        snapshot: G,
      };
    };
    return aB ? this.#b.withThreadTransaction(bM, aB, dO) : this.#b.withConversationTransaction(bM, dO, ae?.onRollback);
  }
}
export class RoutineOperationFailed extends i.TaggedError<RoutineOperationFailed>()("RoutineOperationFailed", {
  cause: i.Defect(),
}) {}
const { sync: b, rewrap: toRoutineOperationFailed } = n(RoutineOperationFailed);

export { toRoutineOperationFailed };
