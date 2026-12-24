import type { QueueControlsHooks as Hooks, QueueControlsOptions as Options } from "./queue-controls-types";

import { agentSteersTurns as st } from "@openbot/contracts/agent-providers";
import type * as n0 from "@openbot/contracts/ipc";
import type { DynamicRecord as R } from "@openbot/contracts/runtime-values";
import {
  type QueueEditRequest as QE,
  QueueEditRejectedError as QR,
} from "@openbot/contracts/team-protocol/queue-edit-v1";
import { sourceText as T } from "@openbot/i18n/source";
import { Effect as E, Schema as S } from "effect";
import type { AgentStore as AS } from "../agent-store";
import { promptMessage as pm } from "../conversation-snapshots";
import { causeHelpers } from "../effect-boundary";
import { type MailboxStore as MS, QUEUE_EDIT_HOLD_MS as QH } from "../mailbox-store";
import { nativeDocument as nd, requireNative as rn } from "../native-request";
import { decodeRecordResponse as dr } from "../protocol";
import { bridgeValue as bv } from "../rust-backend";
import type { ConversationRuntime as CR } from "./conversation-runtime";
import type { CustomEndpoints as CE } from "./custom-endpoints";
import { agentNamesById as an, type DeliveryPromptSources as DPS, deliveryPromptInput as di } from "./delivery-content";
import { steerNote as sn } from "./developer-instructions";
import { type DrainScheduler as DS, REMOVED_ENDPOINT_MESSAGE as RE } from "./drain-scheduler";
import type { MailboxSync as MX } from "./mailbox-sync";
import type { ProviderRuntime as PR } from "./provider-runtime";
import type { SteerNoteKind as SK } from "./queue-controls-native-types";
import { quietTeammateTurnDelivery as qt } from "./routine-quiet-runs";
import type { RoutineScheduler as RS } from "./routine-scheduler";
import { providerForAgent as pf } from "./thread-items";

type EP = { o: "apply" | "replay" | "verifySave" | "finished" | "saved" | "cancelled"; d: boolean };
type SP =
  | { f: "steer-failed" | "provider-unsupported" }
  | { f: null; w: "ifAskingUser" | "always" | "never"; n: SK; r: boolean };
const p = <X>(a: $s, b: R = {}): X => rn(nd<X>("json", JSON.stringify(bv({ op: `agentPromptLogic.${a}`, ...b }))));

export class QueueControls {
  readonly #s: AS;
  readonly #m: MS;
  readonly #y: MX;
  readonly #c: CR;
  readonly #p: PR;
  readonly #e: CE;
  readonly #d: DS;
  readonly #r: RS;
  readonly #h: Hooks;
  readonly #w = new Set<ReturnType<typeof setTimeout>>();

  constructor(o: Options) {
    this.#s = o.store;
    this.#m = o.mailbox;
    this.#y = o.mailboxSync;
    this.#c = o.conversation;
    this.#p = o.providers;
    this.#e = o.endpoints;
    this.#d = o.drain;
    this.#r = o.routines;
    this.#h = o.hooks;
  }

  readonly cancel = E.fn("QueueControls.cancel")(function* (
    this: QueueControls,
    a: $s,
    id: $s,
  ): E.fn.Return<$v, QueueOperationFailed> {
    if (this.#h.channelAssignment(id)) return yield* E2("error.backend.useChannelTaskControls");
    const s = this.#m.getDelivery(id)?.delivery.sender;
    yield* this.#m.cancel(a, id).pipe(H);
    this.#y.emitQueue(a);
    this.#d.scheduleDrain(a);
    if (s?.kind === "agent") this.#d.scheduleDrain(s.agentId);
  }, E.uninterruptible);

  wakeAfterEditHold(a: $s) {
    const t = setTimeout(() => {
      this.#w.delete(t);
      this.#d.scheduleDrain(a);
    }, QH + 1_000);
    t.unref();
    this.#w.add(t);
  }

  dispose() {
    for (const t of this.#w) clearTimeout(t);
    this.#w.clear();
  }

  readonly edit = E.fn("QueueControls.edit")(function* (
    this: QueueControls,
    a: $s,
    i: QE,
    s?: n0.ConversationMessageSender,
  ): E.fn.Return<n0.QueueSnapshot, QueueOperationFailed> {
    const pl = yield* q(() =>
      p<EP>("x99", { a: i.action, f: this.#m.finishedQueueEditAction(a, i.deliveryId, i.editId) ?? null }),
    );
    if (pl.d && i.action === "save")
      yield* E.forEach(i.attachmentDraftIds, (id) => this.#m.discardDraft(id).pipe(H), {
        concurrency: "unbounded",
        discard: true,
      });
    if (pl.o !== "apply") {
      if (pl.o === "finished" || pl.o === "saved" || pl.o === "cancelled") {
        const r = {
          finished: "error.backend.editFinished",
          saved: "error.backend.editSaved",
          cancelled: "error.backend.editCancelled",
        } as const;
        return yield* E1(r[pl.o]);
      }
      if (
        pl.o === "verifySave" &&
        i.action === "save" &&
        !this.#m.matchesFinishedQueueSave(a, i.deliveryId, i.editId, i.text, i.keepAttachmentIds, i.attachmentDraftIds)
      )
        return yield* E1("error.backend.editSavedDifferent");
      this.#d.scheduleDrain(a);
      this.#y.emitQueue(a);
      return this.#y.queueSnapshot(a);
    }
    if (this.#h.channelAssignment(i.deliveryId)) return yield* E2("error.backend.useChannelTaskControls");
    if (i.action === "begin") {
      yield* q(() => this.#m.beginQueueEdit(a, i.deliveryId, i.editId));
      this.wakeAfterEditHold(a);
    } else {
      if (i.action === "retain-attachments")
        yield* q(() => this.#m.retainQueueEditAttachments(a, i.deliveryId, i.editId, i.attachmentDraftIds));
      if (i.action === "save") {
        yield* this.#m
          .updateQueuedMessage(a, i.deliveryId, i.text, i.keepAttachmentIds, i.attachmentDraftIds, i.editId, s)
          .pipe(H);
        const snap = this.#c.snapshotToUpdate(a);
        if (snap) {
          this.#y.syncMailboxMessages(snap);
          this.#c.emitConversation(snap, "queue.message-updated");
        }
      }
      if (i.action === "cancel") yield* q(() => this.#m.finishQueueEdit(a, i.deliveryId, i.editId));
      this.#d.scheduleDrain(a);
    }
    this.#y.emitQueue(a);
    return this.#m.listQueue(a);
  }, E.uninterruptible);

  readonly update = E.fn("QueueControls.update")(function* (
    this: QueueControls,
    i: n0.UpdateQueuedMessageInput,
    s?: n0.ConversationMessageSender,
  ): E.fn.Return<$v, QueueOperationFailed> {
    if (this.#h.channelAssignment(i.deliveryId)) return yield* E2("error.backend.useChannelTaskControls");
    yield* this.#m
      .updateQueuedMessage(i.agentId, i.deliveryId, i.text, i.keepAttachmentIds, i.attachmentDraftIds, undefined, s)
      .pipe(H);
    const snap = this.#c.snapshotToUpdate(i.agentId);
    if (snap) this.#y.syncMailboxMessages(snap);
    this.#y.emitQueue(i.agentId);
    if (snap) this.#c.emitConversation(snap, "queue.message-updated");
    this.#d.scheduleDrain(i.agentId);
  }, E.uninterruptible);

  readonly reorder = E.fn("QueueControls.reorder")(function* (
    this: QueueControls,
    i: n0.ReorderQueueInput,
  ): E.fn.Return<$v, QueueOperationFailed> {
    if (i.deliveryIds.some((id) => this.#h.channelAssignment(id)))
      return yield* E2("error.backend.useChannelTaskControlsWork");
    const { taskId } = i;
    const order = yield* q(() => {
      if (taskId === undefined) return [...this.#m.queuedExecutionDeliveryIds(i.agentId), ...i.deliveryIds];
      const lane = this.#m.laneQueuedIds(i.agentId, taskId);
      const moved = new Set(i.deliveryIds);
      const editing = lane.filter((id) => !moved.has(id) && this.#m.getDelivery(id)?.delivery.editing);
      return p<$s[] | null>("x100", {
        q: [...this.#m.queuedDeliveryIds(i.agentId)],
        l: [...lane],
        r: [...i.deliveryIds],
        e: editing,
      });
    });
    if (order === null) return yield* E2("error.backend.queueOrderStale");
    yield* this.#m.reorderQueue(i.agentId, order).pipe(H);
    this.#y.emitQueue(i.agentId);
  }, E.uninterruptible);

  readonly steer = E.fn("QueueControls.steer")(function* (
    this: QueueControls,
    i: n0.SteerQueuedMessageInput,
    b = false,
  ) {
    const a = yield* this.#s.existing(i.agentId).pipe(H);
    const {
      client: cl,
      session: se,
      snapshot: sp,
      context: cx,
      turnId: ti,
      routineTurn: rt,
      publicThreadId: pt,
      turnModel: tm,
    } = yield* q(() => {
      const cl = this.#p.requireReadyClientForAgent(a);
      const tt = this.#h.taskThreadId(i.deliveryId);
      const pt = tt ?? a.threadId;
      const rs = pt ? this.#c.routineSession(a.id, pt) : undefined;
      const sp = this.#c.ensureSnapshot(a.id, pt);
      const ats = sp.activeTurnId ? this.#h.turnSession(sp.activeTurnId) : undefined;
      const route = p<"turnChanged" | "routine" | "task" | "agent">("x101", {
        a: sp.activeTurnId,
        e: i.expectedTurnId,
        t: Boolean(tt),
        r: rs !== undefined,
        s: rs === undefined || ats === undefined ? null : this.#c.isRoutineSession(ats),
      });
      const rt = route === "routine";
      const se = rt
        ? rs
        : route === "agent"
          ? this.#s.activeProviderSession(a.id)?.externalSessionId
          : route === "task" && tt
            ? this.#s.database.activeProviderSession(tt, a.provider)?.externalSessionId
            : undefined;
      if (!se) throw new Error(T("error.backend.steerTurnChanged"));
      const ca = Boolean(this.#h.channelAssignment(i.deliveryId));
      const cx = ca ? null : this.#m.getDelivery(i.deliveryId);
      const ac = p<"channel" | "queued" | "unavailable">("x102", {
        a: a.id,
        c: ca,
        r: cx?.delivery.recipientAgentId ?? null,
        s: cx?.delivery.status ?? null,
      });
      if (ac === "channel") throw new Error(T("error.backend.useChannelTaskControls"));
      if (ac !== "queued" || !cx) throw new Error(T("error.backend.steerQueuedOnly"));
      const ti = i.expectedTurnId;
      const tm = this.#d.modelForTurn(a.id, ti) ?? a.model;
      if (!this.#e.servesClient(tm, cl.provider, this.#p.configRevision(cl))) throw new Error(RE);
      return {
        client: cl,
        session: se,
        snapshot: sp,
        context: cx,
        turnId: ti,
        routineTurn: rt,
        publicThreadId: pt,
        turnModel: tm,
      };
    });
    const pr = pf(a);
    const pl = yield* q(() =>
      p<SP>("x103", {
        p: pr,
        k: cx.delivery.sender.kind,
        s: cx.delivery.text.startsWith("/"),
        b,
        r: rt,
        u: !rt && st({ provider: pr, model: tm }, this.#e.available()),
      }),
    );
    if (pl.f !== null) {
      yield* this.#m.markSteerFallback(i.deliveryId, pl.f).pipe(H);
      this.#y.emitQueue(a.id);
      return yield* new QueueOperationFailed({
        cause: new SteerUnsupportedError(pl.f === "steer-failed" ? T("error.backend.steerRoutineRun") : undefined),
      });
    }
    const ls = () => this.#c.ensureSnapshot(a.id, pt);
    yield* this.#m.markSteering(i.deliveryId, ti).pipe(H);
    this.#y.emitQueue(a.id);
    const note = pl.n === "none" ? null : sn(pl.n);
    const rr = cx.delivery.sender.kind === "routine" ? this.#r.runForDelivery(i.deliveryId) : null;
    const td = this.#m.findDeliveriesByTurn(a.id, ti).filter(({ delivery: d }) => d.id !== i.deliveryId);
    const sq =
      td.length > 0 &&
      td.every(({ delivery: d }) =>
        qt(
          d,
          (r) => this.#m.hasOwnReplyFrom(r.id),
          (f) => this.#m.followsUpOwnAnswer(f),
        ),
      );
    yield* cl
      .request(
        "turn/steer",
        {
          threadId: se,
          expectedTurnId: ti,
          clientUserMessageId: i.deliveryId,
          ...(pl.w === "always" || (pl.w === "ifAskingUser" && pt !== null && this.#h.asksUserInTurn(a.id, pt, ti))
            ? { waitsForRunningTools: true }
            : {}),
          input: [
            ...(note ? [{ type: "text" as const, text: note }] : []),
            ...di(cx, {
              agentNames: an(this.#s.list()),
              snapshot: sp,
              ...p<Omit<DPS, "agentNames" | "snapshot">>("x120", {
                rr: rr ?? this.#r.linkedRunForDelivery(i.deliveryId),
                sk: rr ? this.#r.skippedBefore(rr) : null,
                wr: cx.delivery.sender.kind === "routine" ? this.#r.workflowRunSource(i.deliveryId) : null,
                wf: cx.delivery.sender.kind === "routine" && this.#r.workflowStepFeedsWork(i.deliveryId),
                ww: cx.delivery.sender.kind === "routine" ? this.#r.wokenWaits(i.deliveryId) : [],
                cw: cx.delivery.sender.kind === "routine" && this.#r.continuesWait(i.deliveryId),
                rt: cx.delivery.sender.kind === "routine" ? this.#r.timezoneForDelivery(i.deliveryId) : undefined,
                ar: this.#d.answeredRoutine(cx.delivery),
                fo: this.#m.followsUpOwnAnswer(cx.delivery),
                rh: this.#m.answersHandledRequest(i.deliveryId),
                tr: this.#d.taskReport(cx),
                tw: this.#d.taskReportWaiting(cx),
                tg: this.#h.tagReferences(a.id, pt),
                lv: this.#h.liveVoiceRelayed(i.deliveryId),
                fc: this.#h.fromChrome(i.deliveryId),
                sf: pl.r,
                sq,
              }),
            }),
          ],
        },
        dr,
      )
      .pipe(
        H,
        E.tapError(() =>
          this.#m.restoreUnsteered(i.deliveryId, ti).pipe(
            H,
            E.andThen(
              q(() => {
                this.#y.syncMailboxMessages(ls());
                this.#y.emitQueue(a.id);
                this.#d.scheduleDrain(a.id);
              }),
            ),
          ),
        ),
      );
    const steering = this.#m.getDelivery(i.deliveryId)?.delivery;
    const jt = steering?.status === "starting" && steering.turnId === ti;
    if (jt) yield* this.#m.markRunning(i.deliveryId, ti).pipe(H);
    yield* q(() => {
      const cur = ls();
      if (jt && this.#c.isExecutionThread(cur.threadId) && !cur.messages.some((m) => m.id === i.deliveryId)) {
        cur.messages.push({ ...pm(cx, { ...cx.delivery, turnId: ti }), steered: true });
        this.#y.syncDeliveryMessage(cur, i.deliveryId);
      }
      this.#y.syncMailboxMessages(cur);
      this.#y.emitQueue(a.id);
      if (jt) this.#c.emitConversation(cur, "queue.message-steered", { deliveryId: i.deliveryId });
      else this.#c.emitConversation(cur);
    });
  }, E.uninterruptible);
}

export class SteerUnsupportedError extends Error {
  constructor(message = T("error.backend.steerUnsupported")) {
    super(message);
  }
}

export class QueueOperationFailed extends S.TaggedError<QueueOperationFailed>()("QueueOperationFailed", {
  cause: S.Defect(),
}) {}

type K1 =
  | "error.backend.editFinished"
  | "error.backend.editSaved"
  | "error.backend.editCancelled"
  | "error.backend.editSavedDifferent";
type K2 =
  | "error.backend.useChannelTaskControls"
  | "error.backend.useChannelTaskControlsWork"
  | "error.backend.queueOrderStale";
const E1 = (k: K1) => new QueueOperationFailed({ cause: new QR(T(k)) });
const E2 = (k: K2) => new QueueOperationFailed({ cause: new Error(T(k)) });
const { sync: q, rewrap: H } = causeHelpers(QueueOperationFailed);
type $s = string;
type $v = void;
