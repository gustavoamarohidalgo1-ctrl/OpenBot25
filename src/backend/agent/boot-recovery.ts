import * as n0 from "@openbot/contracts/ipc";
import { type DynamicRecord as d, isDynamicRecord as k, isString as O } from "@openbot/contracts/runtime-values";
import { sourceText as p } from "@openbot/i18n/source";
import { createOpenBotLogger as m, toLogValue as q } from "@openbot/logging";
import { Clock as aa, Effect as b, Cause, Duration as g, Result as Y, Schema as Z } from "effect";
import { RequestTimeoutError as C, type AgentProvider as P, MissingPiSessionError as x } from "../agent-client";
import type { AgentStore as X } from "../agent-store";
import { mergeConversationSnapshots as u } from "../conversation-snapshots";
import { type RetentionPruneCursor as l, FIRST_RETENTION_PRUNE_CURSOR as s } from "../database/retention-pruner";
import { causeHelpers as R, reportOriginalFailure as y } from "../effect-boundary";
import { LineTooLongError as I } from "../jsonl";
import type { DeliveryContext as K, MailboxStore as S } from "../mailbox-store";
import { nativeDocument as v, requireNative as w } from "../native-request";
import { providerSync as U } from "../provider-client-effects";
import type { ProviderHistoryFragment as b0 } from "../provider-history";
import * as n1 from "../provider-history-import";
import { bridgeValue as j, type BridgeValue as V } from "../rust-backend";
import { StoredStateFailure as n } from "../stored-state-effects";
import { compactThreadEvents as D } from "../thread-event-compaction-run";
import type { BootRecoveryOptions as E, BootRecoveryHooks as G, UnresolvedDelivery as o } from "./boot-recovery-types";
import type { ConversationRuntime as F } from "./conversation-runtime";
import { conversationContentSignature as h } from "./delivery-content";
import { markIncompleteMediaGeneration as f } from "./image-generation";
import type { MailboxSync as W } from "./mailbox-sync";
import { nearPaymentText as L } from "./near-payment-message";
import { type PlanContinuation as J, earlierPlanOf as Q } from "./plan-continuation";
import type { ProviderRuntime as M } from "./provider-runtime";
import { answeredRequestId as H } from "./routine-quiet-runs";
import { stopRunningSubagents as B } from "./subagent-updates";
import { isCodexRolloutPending as A, providerForAgent as r, isCodexMissingRollout as z } from "./thread-items";
import type { ThreadLifecycle as N } from "./thread-lifecycle";

const bL = m("provider-history");
const an = m("thread-event-compaction");
const aw = g.hours(6);
const av = g.minutes(1);
const aT = g.millis(5);
const aX = 9;
const aJ = 100;
const aI = g.seconds(10);

const bc = new FinalizationRegistry<number>((cD) => {
  try {
    j({ op: "bootRecovery.drop", instance: cD });
  } catch {
    return;
  }
});

function ab<T>(op: string, cZ: d): T {
  return w(v<T>("json", JSON.stringify(j({ op, ...cZ }))));
}

function ah<T>(op: string, da: d): T {
  return w(v<T>("json", JSON.stringify(j({ op: `backendMediumLogic.${op}`, ...da }))));
}

function aP(dO: BootRecovery): number {
  const bg = j({ op: "bootRecovery.create" });
  if (!k(bg) || typeof bg.instance !== "number") {
    throw new Error(z0);
  }
  bc.register(dO, bg.instance);
  return bg.instance;
}

function cE(op: string, dx: d): V {
  return j({ op: `orchestrationFlow.${op}`, ...dx });
}

function cg(op: string, dy: d): d {
  const cV = cE(op, dy);
  if (!k(cV)) {
    throw new Error(z0);
  }
  return cV;
}

function aB(op: string, dz: d): boolean {
  return cE(op, dz) === true;
}

function al(aU: K | null | undefined): d | null {
  if (!aU) return null;
  if (aU.channelId === undefined) {
    return { delivery: aU.delivery };
  }
  return { delivery: aU.delivery, channelId: aU.channelId };
}

interface aK {
  lineTooLong: boolean;
  codexMissing: boolean;
  missingPi: boolean;
  timeout: boolean;
  codexPending: boolean;
}

export class BootRecovery {
  #c: X;
  #b: S;
  #n: M;
  #a: F;
  #o: W;
  #t: N;
  #j: J;
  #e: G;
  #k = aP(this);

  #f(dV: readonly string[], dA: boolean) {
    if (dV.length) ab("bootRecovery.orphanDeliveries", { instance: this.#k, ids: dV, exited: dA });
  }

  #v(ch: string) {
    return ab<boolean>("bootRecovery.orphanHas", { instance: this.#k, deliveryId: ch });
  }

  #s(ci: string) {
    return ab<boolean>("bootRecovery.orphanDelete", { instance: this.#k, deliveryId: ci });
  }

  #u(): string[] {
    return ab("bootRecovery.orphanKeys", { instance: this.#k });
  }

  #w(cj: string) {
    return ab<boolean>("bootRecovery.lostHas", { instance: this.#k, deliveryId: cj });
  }

  #p(eb: string) {
    return ab<boolean>("bootRecovery.unreadableHas", { instance: this.#k, key: eb });
  }

  #q(ec: string) {
    ab("bootRecovery.unreadableAdd", { instance: this.#k, key: ec });
  }

  #g(ed: "history" | "events" | "search", dB: boolean) {
    return ab<boolean>("bootRecovery.maintenance", { instance: this.#k, job: ed, active: dB });
  }

  constructor(ax: E) {
    this.#c = ax.store;
    this.#b = ax.mailbox;
    this.#n = ax.providers;
    this.#a = ax.conversation;
    this.#o = ax.mailboxSync;
    this.#t = ax.threads;
    this.#j = ax.planContinuation;
    this.#e = ax.hooks;
  }

  private threads(): n0.AgentSummary[] {
    const dC = ah<{
      a: { a: "c" | "e" | "t"; i: string; t: string; c?: string }[];
      e: n0.AgentSummary[];
    }>("bootThreadsPlan", {
      a: this.#c.list(),
      e: this.#e.executionThreads?.() ?? [],
      t: this.#e.taskThreads?.() ?? [],
    });
    for (const at of dC.a) {
      if (at.a === "c" && at.c) {
        this.#a.registerChannelThread(at.i, at.t, at.c);
      } else if (at.a === "e") {
        this.#a.registerExecutionThread(at.i, at.t);
      } else if (at.a === "t") {
        this.#a.registerTaskThread(at.i, at.t);
      }
    }
    return dC.e;
  }

  orphanDeliveriesOf(cF: P, bn: (ea: string) => boolean) {
    const dD = this.#c.list();
    const ee = ah<string[]>("bootOrphanProvider", {
      contexts: this.#b.unresolvedDeliveries(),
      agents: dD.map((cW) => ({ id: cW.id, provider: r(cW) })),
      provider: cF,
      ownProcess: dD.filter((dP) => bn(dP.id)).map((dQ) => dQ.id),
    });
    this.#f(ee, true);
  }

  orphanDeliveriesOfAgent(db: string) {
    const ef = ah<string[]>("bootOrphanAgent", {
      contexts: this.#b.unresolvedDeliveries(),
      agentId: db,
    });
    this.#f(ef, true);
  }

  #l(cG: o, bY: string, cH: string, cv: string, cI: ReadonlySet<string> | null) {
    const bZ = al(this.#b.getDelivery(cG.id));
    if (!aB("fromPerson", { context: bZ })) return false;
    const dX = this.#b.findDeliveriesByTurn(bY, cv).map((dc) => al(dc));
    const dR = [...(cI ?? [])].map((id) => al(this.#b.getDelivery(id)));
    if (!aB("personTurnRest", { current: bZ, turn: dX, batch: dR })) return false;
    return !aB("hasAgentAnswer", {
      messages: this.#a.ensureSnapshot(bY, cH).messages,
      turnId: cv,
    });
  }

  isOrphanedDelivery(ck: string): boolean {
    return this.#v(ck);
  }

  hasOrphanedOwnChatDelivery(dd: string): boolean {
    const de = this.#u().map((id) => ({
      context: al(this.#b.getDelivery(id)),
      laneId: this.#b.laneIdForDelivery(id),
    }));
    return aB("orphanOwnChat", { agentId: dd, entries: de });
  }

  readonly reconcileUnresolvedDeliveries = b.fn("BootRecovery.reconcileUnresolvedDeliveries")(function* (
    this: BootRecovery,
    by?,
  ) {
    const aY = yield* ad(() => this.#b.unresolvedDeliveries());
    const dS = aY.map(({ delivery: cJ }) => this.#b.laneIdForDelivery(cJ.id));
    const bM = ah<{ e: d[]; c: { i: number; b: string[] | null }[] }>("bootReconcilePrepare", {
      unresolved: aY,
      lanes: dS,
      ownChatAgentId: by ?? null,
    });
    ab("bootRecovery.prepare", { instance: this.#k, entries: bM.e });
    for (const aM of bM.c) {
      const dE = aY[aM.i];
      if (!dE) continue;
      const { delivery: aZ } = dE;
      if (!this.#s(aZ.id)) continue;
      const cK = aM.b ? new Set(aM.b) : null;
      yield* this.#i(aZ, cK).pipe(
        b.catchCause((cl) =>
          Cause.hasInterruptsOnly(cl)
            ? b.failCause(cl)
            : y(cl, (df) => {
                this.#f([aZ.id], false);
                this.#e.emitError("delivery_reconcile_failed", df, aZ.recipientAgentId);
              }),
        ),
      );
    }
  });

  #i = b.fn("BootRecovery.reconcileOrphanedDelivery")(function* (
    this: BootRecovery,
    ae: o,
    ba: ReadonlySet<string> | null,
  ) {
    const aQ = ah<{ t: "completed" | "failed" | "interrupted"; r: string | null }>("bootRecoveredOutcome", {
      recovered: null,
      deliveryTurnId: ae.turnId,
    });
    const aH = { terminal: aQ.t, reason: aQ.r };
    const bD = yield* b
      .gen({ self: this }, function* () {
        const {
          agent: cX,
          client: bN,
          session: bh,
        } = yield* ad(() => {
          const dF = this.#c.list();
          const bO = ah<{ i: number | null; t: string | null }>("bootTargetPick", {
            agents: dF,
            agentId: ae.recipientAgentId,
            hookThreadId: this.#e.deliveryThreadId?.(ae.id) ?? null,
          });
          const br = bO.i !== null ? dF[bO.i] : undefined;
          const bP = bO.t;
          const dG = br ? this.#n.clientForAgent(br) : null;
          const dg = br && bP ? this.#c.database.activeProviderSession(bP, br.provider) : null;
          return { agent: br, client: dG, session: dg };
        });
        if (cX && bh && bN) {
          const bs = `${bh.provider}:${bh.externalSessionId}`;
          if (this.#p(bs)) return aH;
          if (!bN.readHistory) return aH;
          let ca: { turnId?: string; status?: string } | null = null;
          yield* bN
            .readHistory(
              { threadId: bh.externalSessionId, cwd: cX.workspacePath, items: ae.turnId ? "none" : "full" },
              (cL: b0) =>
                U(() => {
                  const cw = cE("historyFragment", {
                    fragment: cL,
                    deliveryId: ae.id,
                    deliveryTurnId: ae.turnId,
                    batchIds: ba ? [...ba] : null,
                  });
                  if (k(cw)) {
                    ca = {
                      ...(O(cw.turnId) ? { turnId: cw.turnId } : {}),
                      ...(O(cw.status) ? { status: cw.status } : {}),
                    };
                    return false;
                  }
                  return true;
                }),
            )
            .pipe(
              b.tapError((dh) =>
                b.sync(() => {
                  if (bk(dh)) this.#q(bs);
                }),
              ),
              ac,
            );
          const bi = ah<{ t: "completed" | "failed" | "interrupted"; r: string | null; m: string | null }>(
            "bootRecoveredOutcome",
            { recovered: ca, deliveryTurnId: ae.turnId },
          );
          if (bi.m !== null) {
            yield* this.#b.markRunning(ae.id, bi.m).pipe(ac);
          }
          return { terminal: bi.t, reason: bi.r };
        }
        return aH;
      })
      .pipe(b.catch(() => b.succeed(aH)));

    const ai = yield* ad(() => {
      const dH = this.#c.list();
      const bQ = ah<{ i: number | null; t: string | null }>("bootTargetPick", {
        agents: dH,
        agentId: ae.recipientAgentId,
        hookThreadId: this.#e.deliveryThreadId?.(ae.id) ?? null,
      });
      const bI = bQ.i !== null ? dH[bQ.i] : undefined;
      const bb = bQ.t;
      if (!bI || !bb) return null;
      const aC = ae.turnId ?? this.#c.database.readConversationRuntime(bI.id, bb).activeTurnId;
      const cx = this.#c.database
        .readConversationRecoveryMessages(bI.id, bb, aC)
        .filter((cb) => cb.turnId === aC && cb.status === "streaming");
      return { agent: bI, threadId: bb, turnId: aC, streaming: cx };
    });

    const cc = cg("reconcileCut", { recovered: bD, target: ai });
    const dI = cc.cut === true;
    const aq = yield* ad(() =>
      cc.stoppedCandidate === true &&
      ai?.turnId &&
      this.#w(ae.id) &&
      this.#l(ae, ai.agent.id, ai.threadId, ai.turnId, ba)
        ? p("error.provider.acpProcessStopped", {
            provider: n0.agentProviderDescriptor(r(ai.agent)).displayName,
          })
        : null,
    );
    const cY = dI || aq !== null;
    const bd = yield* ad(() =>
      ah<{ o: boolean; d: string[] }>("bootReconcileDeliveries", {
        deliveryId: ae.id,
        ended: cY,
        target: ai,
        turnDeliveryIds:
          cY && ai?.turnId ? this.#b.findDeliveriesByTurn(ai.agent.id, ai.turnId).map((di) => di.delivery.id) : [],
        batch: [...(ba ?? [])].map((id) => ({
          id,
          status: this.#b.getDelivery(id)?.delivery.status ?? null,
        })),
      }),
    );
    const ag = bd.o ? ai : null;
    const ao = bd.d;

    const ak = yield* ad(() => {
      if (!dI || !ag?.turnId || !this.#e.continuesAfterProviderExit?.(ag.agent.id, ag.turnId, ao)) {
        return null;
      }
      const { messages: bR } = this.#a.ensureSnapshot(ag.agent.id, ag.threadId);
      return this.#j.afterProviderExit({
        agentId: ag.agent.id,
        taskId: null,
        deliveryIds: ao,
        plan: bR.find((dj) => dj.id === `${ag.turnId}:plan`)?.plan ?? null,
        earlierPlan: Q(bR, ag.turnId),
      });
    });

    const ay = ah<{ t: "completed" | "failed" | "interrupted"; k: string | null; r: string | null }>(
      "bootReconcileTerminal",
      { recovered: bD, cut: dI, hasContinuation: ak !== null, stopped: aq !== null },
    );
    const aD = ay.t;
    const cy = ay.k === "answerCutOff" ? p("error.agent.answerCutOff") : ay.k === "stopped" ? aq : ay.r;
    const bz = yield* ad(() => new Set(ao.filter((id) => this.#e.retriesAfterRestart?.(id) === true)));
    const bX = ah<{ i: string; k: string; r: boolean }[]>("bootRequeuePlan", {
      deliveryIds: ao,
      continuation: ak !== null,
      turnId: ag?.turnId ?? null,
      terminal: aD,
      target: ai !== null,
      retries: [...bz],
    });
    const bo = new Set<string>();
    for (const aR of bX) {
      const id = aR.i;
      if (aR.k === "plan" && ag?.turnId) {
        yield* this.#b.requeueForPlan(id, ag.turnId).pipe(ac);
      } else if (aR.k === "restart" && (yield* this.#b.requeueAfterRestart(id, aR.r).pipe(ac))) {
        bo.add(id);
      } else {
        yield* this.#b.markTerminal(id, aD, cy).pipe(ac);
      }
      ab("bootRecovery.settled", { instance: this.#k, deliveryId: id, current: ae.id });
    }
    if (!ak) {
      for (const id of ao) {
        if (bo.has(id)) continue;
        const bm = yield* this.#b
          .answerFailedRequest(
            id,
            (dJ) => this.#e.taskOpen(dJ),
            (dk) => this.#c.list().some((dT) => dT.id === dk),
            true,
          )
          .pipe(
            b.catch((dl) =>
              b.sync(() => {
                this.#e.emitError("failed_request_answer_failed", dl.cause, ae.recipientAgentId);
                return null;
              }),
            ),
          );
        if (bm) this.#o.emitQueue(bm);
      }
    }
    if (ag && !ak) {
      this.#e.emitError("agent_error", cy, ag.agent.id);
      if (ag.turnId) this.#e.turnFailed?.(ag.agent.id, ag.turnId);
    }
    const am = yield* ad(() => {
      if (!ai) return null;
      const { agent: dU, threadId: cM } = ai;
      const cm = ah<{
        m: n0.ConversationMessage[];
        c: number;
        l: n0.ConversationMessage | null;
      }>("bootReconcileMessages", {
        streaming: ai.streaming,
        terminal: aD,
        continuation:
          ak && ai.turnId
            ? {
                turnId: ai.turnId,
                createdAt: new Date().toISOString(),
                itemType: n0.PLAN_CONTINUATION_ITEM_TYPE,
                text: p("status.agent.providerExitContinues"),
              }
            : null,
      });
      const aS = cm.m;
      for (let cn = 0; cn < cm.c; cn += 1) {
        const cd = aS[cn];
        if (cd) f(cd, aD);
      }
      return { agent: dU, threadId: cM, changedMessages: aS, continuationLine: cm.l };
    });
    if (am) {
      const aE = yield* b.result(
        this.#c.database.persistConversationChangesAsync({
          agentId: am.agent.id,
          threadId: am.threadId,
          activeTurnId: null,
          changedMessages: am.changedMessages,
          eventType: "turn.reconciled-after-restart",
          detail: { turnId: ae.turnId, status: aD },
        }),
      );
      if (Y.isFailure(aE)) return yield* new au({ cause: aE.failure });
      const cN = aE.success;
      yield* ad(() => {
        const aF = structuredClone(this.#a.ensureSnapshot(am.agent.id, am.threadId));
        aF.messages = ah<n0.ConversationMessage[]>("bootMergeMessages", {
          messages: aF.messages,
          changed: am.changedMessages,
          append: am.continuationLine,
        });
        aF.activeTurnId = null;
        aF.revision = cN;
        this.#a.setSnapshot(am.agent.id, aF);
        this.#a.publishConversation(aF);
      });
    }
    yield* ad(() => {
      this.#o.emitQueue(ae.recipientAgentId);
      if (!ak) {
        for (const id of ao) {
          if (!bo.has(id)) this.#e.deliverySettled?.(id, aD);
        }
      }
    });
  });

  readonly recoverPersistedTurns = b
    .fn("BootRecovery.recoverPersistedTurns")(function* (this: BootRecovery): b.fn.Return<void, n> {
      this.#f(
        this.#b.unresolvedDeliveries().map(({ delivery: cO }) => cO.id),
        false,
      );
      const bS = this.#c.database.readRunningTurnIds();
      for (const az of this.threads()) {
        if (!az.threadId) continue;
        const bt = this.#c.database.readConversationRuntime(az.id, az.threadId).activeTurnId;
        const aV = ah<{
          m: n0.ConversationMessage[];
          p: boolean[];
          i: boolean[];
          n: boolean[];
          s: boolean;
        }>("bootRecoverTurn", {
          messages: this.#c.database.readConversationRecoveryMessages(az.id, az.threadId, bt),
          turnId: bt,
          uncertainDetail: p("error.connector.nearUncertain"),
          runningTurns: bS.get(az.threadId) ?? [],
        });
        const aA = aV.m.flatMap((aL, co) => {
          if (aV.p[co] && aL.nearPayment) aL.text = L(aL.nearPayment);
          if (aV.i[co]) f(aL, "interrupted");
          const dm = B(aL.subagents, new Date().toISOString(), { background: true });
          return dm || aV.n[co] ? [aL] : [];
        });
        const dn = bt !== null || aA.length > 0 || aV.s;
        if (!dn) continue;
        const aG = yield* b.result(
          this.#c.database.persistConversationChangesAsync({
            agentId: az.id,
            threadId: az.threadId,
            activeTurnId: null,
            changedMessages: aA,
            eventType: "turn.interrupted-by-restart",
            detail: { turnId: bt },
          }),
        );
        if (Y.isFailure(aG)) return yield* new n({ cause: aG.failure });
        const cP = aG.success;
        const aN = structuredClone(this.#a.ensureSnapshot(az.id, az.threadId));
        aN.messages = ah<n0.ConversationMessage[]>("bootMergeMessages", {
          messages: aN.messages,
          changed: aA,
        });
        aN.activeTurnId = null;
        aN.revision = cP;
        this.#a.setSnapshot(az.id, aN);
      }
    })
    .bind(this);

  readonly backfillProviderHistory = b.fn("BootRecovery.backfillProviderHistory")(function* (this: BootRecovery) {
    for (const ar of yield* ad(() => this.threads())) {
      const af = ar.threadId;
      if (!af) continue;
      const dK = this.#c.database.activeProviderSession(af, ar.provider);
      const bp = this.#c.database.listProviderSessions(af);
      const dp = bp.map((dq) => this.#c.database.providerHistoryImport(dq.id));
      const cQ = ah<{ i: number; k: string; a: boolean }[]>("bootBackfillSessions", {
        sessions: bp,
        imports: dp,
        activeExternalSessionId: dK?.externalSessionId ?? null,
      });
      for (const bA of cQ) {
        const ap = bp[bA.i];
        if (!ap) continue;
        const bT = bA.a;
        const be = bT ? this.#n.historyClientForAgent(ar) : this.#n.clientFor(ap.provider);
        if (!be) continue;
        const bu = bA.k;
        if (this.#p(bu)) continue;
        yield* b
          .gen({ self: this }, function* () {
            const cz = bT
              ? yield* this.#t.threadParams(ar, be, ap.externalSessionId).pipe(ac)
              : { threadId: ap.externalSessionId };
            if (!be.readHistory) return;
            yield* n1
              .importProviderHistory({
                database: this.#c.database,
                readHistory: be.readHistory.bind(be),
                sessionId: ap.id,
                provider: ap.provider,
                externalSessionId: ap.externalSessionId,
                agentId: ar.id,
                publicThreadId: af,
                cwd: typeof cz.cwd === "string" ? cz.cwd : ar.workspacePath,
                retired: ap.state === "inactive",
                findDelivery: (cp) => this.#b.deliveryForProviderMessage(ar.id, cp),
                findMessageDelivery: (cA) => this.#b.deliveryForMessage(cA, ar.id),
                redactModelText: (dY) => this.#e.redactModelText(dY),
                quietRoutineDelivery: (cq) => this.#e.quietRoutineDelivery(cq),
                quietTeammateThread: !this.#a.isExecutionThread(af) || this.#e.isRoutineThread(af),
                continuesQuietRun: (cR) => {
                  const bE = H(cR);
                  const dW = bE ? this.#b.routineDeliveryOfRequest(ar.id, bE) : null;
                  return dW !== null && this.#e.quietRunDelivery(dW.delivery.id);
                },
                requestAnswered: (bv) => this.#b.hasOwnReplyFrom(bv) || this.#b.hasSentResultFor(bv),
                requestReplied: (cr) => this.#b.hasOwnReplyFrom(cr),
                followsUpOwnAnswer: (cS) => this.#b.followsUpOwnAnswer(cS),
              })
              .pipe(ac);
            yield* ad(() => this.#d(ar.id, af));
          })
          .pipe(
            b.catch((ce) =>
              b.sync(() => {
                const bq = ah<{ a: boolean; w: boolean; e: boolean }>("bootBackfillFailure", {
                  inactive: ap.state === "inactive",
                  entries: aW(ce),
                });
                if (bq.a) this.#q(bu);
                try {
                  this.#d(ar.id, af);
                } catch (bB) {
                  this.#e.emitError("provider_history_backfill_pending", bB, ar.id);
                }
                if (bq.w) {
                  bL.warn("A provider history read timed out.", { provider: ap.provider, agentId: ar.id });
                  return;
                }
                if (bq.e) {
                  this.#e.emitError("provider_history_backfill_pending", ce.cause, ar.id);
                }
              }),
            ),
          );
      }
    }
    if (!this.#g("history", true)) return;
    yield* n1.compactImportedProviderHistory(this.#c.database).pipe(
      b.tap((cB) =>
        b.sync(() => {
          if (cB.rows > 0) bL.info("Compacted imported provider history.", q(cB));
        }),
      ),
      b.catch((dr) =>
        b.sync(() => {
          this.#g("history", false);
          bL.warn("Could not compact imported provider history.", q(dr.cause));
        }),
      ),
    );
  });

  compactThreadEvents(): b.Effect<void> {
    return b.suspend(() => {
      if (!this.#g("events", true)) return b.void;
      return b.sleep(av).pipe(
        b.andThen(this.#m().pipe(b.andThen(b.sleep(aw)), b.forever)),
        b.ensuring(
          b.sync(() => {
            this.#g("events", false);
          }),
        ),
      );
    });
  }

  backfillMessageSearch(): b.Effect<void> {
    return b.suspend(() => {
      if (!this.#g("search", true)) return b.void;
      return b.sleep(aI).pipe(
        b.andThen(this.#h()),
        b.ensuring(
          b.sync(() => {
            this.#g("search", false);
          }),
        ),
      );
    });
  }

  #h = b.fn("BootRecovery.backfillMessageSearch")(function* (this: BootRecovery) {
    let aO = 0;
    let bC = 1_000;
    for (;;) {
      const bU = performance.now();
      const bJ = yield* this.#c.database.runMessageSearchBatch(aJ).pipe(
        b.catch((cs) =>
          b.sync(() => {
            an.warn("Could not backfill message search index.", {
              name: cs instanceof Error ? cs.name : typeof cs,
              retryMs: bC,
            });
            return null;
          }),
        ),
      );
      const cT = ah<{ n: number; w: number; d: boolean }>("bootSearchWait", {
        failed: bJ === null,
        ready: bJ?.ready === true,
        retryMs: bC,
        elapsedMs: performance.now() - bU,
      });
      bC = cT.n;
      const cC = cT.w;
      if (bJ === null) {
        yield* b.sleep(g.millis(cC));
        continue;
      }
      aO += bJ.indexed;
      if (cT.d) break;
      yield* b.sleep(g.millis(cC));
    }
    if (aO > 0) an.info("Backfilled message search index.", { totalIndexed: aO });
  });

  #r = b.fn("BootRecovery.pruneRetention")(function* (this: BootRecovery) {
    const bf = { threadActivitiesRemoved: 0, syncTombstonesRemoved: 0 };
    let bw: l | null = s;
    while (bw) {
      const dZ: l = bw;
      const ds = yield* aa.monotonicTimeNanos;
      const bK = yield* this.#c.database.runRetentionBatch(dZ).pipe(
        b.catch((ct) =>
          b.sync(() => {
            an.warn("Could not prune old database retention records.", {
              name: ct instanceof Error ? ct.name : typeof ct,
            });
            return null;
          }),
        ),
      );
      if (!bK) return;
      bf.threadActivitiesRemoved += bK.threadActivitiesRemoved;
      bf.syncTombstonesRemoved += bK.syncTombstonesRemoved;
      bw = bK.next;
      const dL = g.nanos((yield* aa.monotonicTimeNanos) - ds);
      if (bw) {
        yield* b.sleep(g.max(aT, g.times(dL, aX)));
      }
    }
    if (bf.threadActivitiesRemoved > 0 || bf.syncTombstonesRemoved > 0) {
      an.info("Pruned old database retention records.", q(bf));
    }
  });

  #m = b.fn("BootRecovery.compactThreadEvents")(function* (this: BootRecovery) {
    yield* this.#r();
    yield* D(this.#c.database).pipe(
      b.tap((bx) =>
        b.sync(() => {
          if (bx.rewritten > 0 || bx.deleted > 0 || Object.keys(bx.failedThreads).length > 0) {
            an.info("Compacted old thread events.", q(bx));
          }
        }),
      ),
      b.catch((dt) =>
        b.sync(() => {
          const cu = dt.cause;
          an.warn("Could not compact old thread events.", {
            name: cu instanceof Error ? cu.name : typeof cu,
          });
        }),
      ),
    );
  });

  #d(bj: string, cU: string) {
    const bV = this.#c.database.readConversationPage(bj, cU, { type: "latest" }, 100);
    const bF = {
      agentId: bV.agentId,
      threadId: bV.threadId,
      activeTurnId: bV.activeTurnId,
      revision: bV.revision,
      messages: bV.messages,
    };
    const bW = this.#a.loadedSnapshot(bj);
    const dM = bW?.activeTurnId ? u(bF, bW) : bF;
    const bl = bW ? h(bW) : null;
    this.#a.setSnapshot(bj, dM);
    const bG = this.#a.loadedSnapshot(bj) ?? dM;
    const bH = h(bG);
    const du = bH !== bl;
    if (aB("refreshPublish", { live: bW !== undefined, changed: du })) {
      this.#a.publishConversation(bG, bH);
    }
  }
}

class au extends Z.TaggedError<au>()("BootRecoveryFailed", {
  cause: Z.Defect(),
}) {}

const { sync: ad, rewrap: ac } = R(au);

function aW(dv: unknown): aK[] {
  const cf: aK[] = [];
  const dN = new Set<unknown>();
  let aj = dv;
  while (aj && (typeof aj === "object" || typeof aj === "function") && !dN.has(aj)) {
    dN.add(aj);
    cf.push({
      lineTooLong: aj instanceof I,
      codexMissing: z(aj),
      missingPi: aj instanceof x,
      timeout: aj instanceof C,
      codexPending: A(aj),
    });
    aj = "cause" in aj && typeof aj === "object" ? aj.cause : undefined;
  }
  return cf;
}

function bk(dw: unknown): boolean {
  return aB("unreadableHistory", { entries: aW(dw) });
}

const z0 = "Native operation is unavailable.";
