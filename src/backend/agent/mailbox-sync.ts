import { sortConversationMessages as so } from "@openbot/contracts/conversation-order";
import * as n0 from "@openbot/contracts/ipc";
import { isDynamicRecord as ir, type DynamicRecord as R } from "@openbot/contracts/runtime-values";
import type { Scope as Sc } from "effect";
import { Effect as E } from "effect";
import { isMailboxMessageCopy as ic } from "../conversation-snapshots";
import { withoutQueuePositions as wq } from "../database/conversation-writer-keys-native";
import type { MailboxStore as Ms } from "../mailbox-store";
import { nativeDocument as nd, requireNative as rn } from "../native-request";
import type { OpenBotDatabase as Db } from "../openbot-database";
import { bridgeValue as bv } from "../rust-backend";
import type { ConversationRuntime as Cr } from "./conversation-runtime";
import { conversationContentSignature as cs } from "./delivery-content";
import type { MailboxSyncHooks as Hooks, MailboxSyncOptions as Options } from "./mailbox-sync-types";
import type { RoutineScheduler as Rs } from "./routine-scheduler";

type S = n0.ConversationSnapshot;
type M = n0.ConversationMessage;
type A = n0.AgentSummary;
type Qn = n0.QueueSnapshot;
type Plan = { k: "skip" | "delete" | "set"; r: $s | null; u: $b };
type Key = { t: $s; r: $n; s: $n | null; g: $n; v: $n | null; c: $n | null };
const O = ["queued", "starting", "running"];
const p = <T>(a: $s, b: R = {}): T => rn(nd<T>("json", JSON.stringify(bv({ op: `agentPromptLogic.${a}`, ...b }))));

const rel = new FinalizationRegistry<$n>((a) => {
  try {
    bv({ op: "mailboxSyncState.drop", instance: a });
  } catch {
    return;
  }
});

function mk(o: MailboxSync) {
  const c = bv({ op: "mailboxSyncState.create" });
  if (!ir(c) || typeof c.instance !== "number") throw new Error("Native operation is unavailable.");
  rel.register(o, c.instance);
  return c.instance;
}

export class MailboxSync {
  readonly #s = mk(this);
  readonly #d: Db;
  readonly #m: Ms;
  readonly #c: Cr;
  readonly #r: Rs;
  readonly #o: () => Sc.Scope;
  readonly #h: Hooks;
  readonly #l = new Map<$s, WeakRef<S>>();

  constructor(o: Options) {
    this.#d = o.database;
    this.#m = o.mailbox;
    this.#c = o.conversation;
    this.#r = o.routines;
    this.#o = o.scope;
    this.#h = o.hooks;
  }

  syncDeliveryMessage(s: S, i: $s) {
    const c = this.#m.getDelivery(i);
    const m = s.messages.find((e) => e.id === i);
    const d = p<Plan>("x110", {
      c: c !== undefined,
      m: m !== undefined,
      p: c?.planContinuation?.turnIds[0] ?? null,
      r: c?.resumeAfterUsageLimit?.previousTurnIds[0] ?? null,
      d: c?.delivery.turnId ?? null,
      i,
    });
    if (d.k === "skip" || !m || !c) return;
    if (d.k === "delete") delete m.turnId;
    else m.turnId = d.r ?? undefined;
    if (d.u && d.r !== null)
      for (const e of s.messages) if (e.turnId === i && n0.modelSwitchReason(e) !== null) e.turnId = d.r;
    m.delivery = { id: c.delivery.id, status: c.delivery.status, position: c.delivery.position };
  }

  syncMailboxMessages(s: S, q?: readonly M[]) {
    if (this.#c.isExecutionThread(s.threadId)) return;
    const f = s.messages[0]?.createdAt;
    const c = q ?? this.#m.conversationMessages(s.agentId, f === undefined ? {} : { fromCreatedAt: f });
    const x = s.threadId ? this.#d.deletedConversationMessageIds(s.threadId) : new Set<$s>();
    const n = x.size === 0 ? c : c.filter((e) => !x.has(e.id));
    const b = new Map(
      c.flatMap((m) => (m.exchange?.direction === "incoming" ? [[m.exchange.messageId, m] as const] : [])),
    );
    const a = this.#m.reactionsFor(s.agentId);
    const r = p<{ messages: M[]; refreshIds: $s[] }>("x105", {
      a: s.messages,
      b: c,
      c: n,
      d: s.messages.map((m) => ic(m, b)),
      e: [...a].map(([id, list]) => ({ id, list })),
    });
    s.messages = r.messages;
    for (const m of s.messages) if (r.refreshIds.includes(m.id)) this.#f(m);
    so(s.messages);
  }

  #f(m: M) {
    const x = m.exchange;
    const go = p<$b>("mailboxSyncRefreshDecision", {
      o: x?.direction === "outgoing",
      s: x?.deliveries.some(({ status }) => O.includes(status)) ?? false,
    });
    if (!go || !x) return;
    m.exchange = {
      ...x,
      deliveries: x.deliveries.map((e) => {
        const d = this.#m.getDelivery(e.id)?.delivery;
        if (!d) return e;
        return {
          ...e,
          status: this.#m.outgoingRequestStatus(d, x.expectsReply !== false),
          position: d.position,
          error: d.error,
        };
      }),
    };
  }

  #g() {
    const e = this.#m.awaitedThreadRequests().map((x) => ({
      s: x.senderAgentId,
      d: x.deliveryId,
      t: x.status,
    }));
    const ch = p<$s[]>("x115", { instance: this.#s, entries: e });
    for (const a of ch) this.#h.threadRequestsChanged(a);
  }

  refreshQueuePositions(ms: readonly M[]) {
    const iq = (e: { status: $s } | undefined) => e?.status === "queued";
    if (!ms.some((m) => iq(m.delivery) || m.exchange?.deliveries.some(iq))) return;
    const ps = this.#m.queuedPositions();
    for (const m of ms) {
      if (m.delivery && iq(m.delivery)) m.delivery.position = ps.get(m.delivery.id) ?? m.delivery.position;
      for (const d of m.exchange?.deliveries ?? []) if (iq(d)) d.position = ps.get(d.id) ?? d.position;
    }
  }

  reconcilePersistedMailboxMessages(a: A) {
    if (!a.threadId) return;
    const c = this.#k(a.id, a.threadId);
    const same = c ? c.live === this.#l.get(a.id)?.deref() : false;
    if (c && p<$b>("x112", { instance: this.#s, agentId: a.id, key: c.k, same })) return;
    p("x114", { instance: this.#s, agentId: a.id });
    this.#l.delete(a.id);
    const st = this.#t(a, a.threadId);
    const u = st ? this.#k(a.id, a.threadId) : null;
    if (u) {
      p("x113", { instance: this.#s, agentId: a.id, key: u.k });
      if (u.live) this.#l.set(a.id, new WeakRef(u.live));
    }
  }

  #k(a: $s, t: $s): { k: Key; live: S | undefined } | null {
    if (this.#d.connection.isTransaction) return null;
    const g = this.#m.savedStateGeneration();
    if (g === null) return null;
    const live = this.#c.loadedSnapshot(a);
    return {
      k: {
        t,
        r: this.#d.readConversationRevision(a, t),
        s: this.#d.threadMessageChangeSequence(t),
        g,
        v: live?.revision ?? null,
        c: live?.messages.length ?? null,
      },
      live,
    };
  }

  #t(a: A, t: $s) {
    const pg = this.#d.readConversationPage(a.id, a.threadId, { type: "latest" }, 100);
    const nx: S = {
      agentId: pg.agentId,
      threadId: pg.threadId,
      activeTurnId: pg.activeTurnId,
      revision: pg.revision,
      messages: pg.messages.map((m) => ({ ...m })),
    };
    const f = nx.messages[0]?.createdAt;
    this.syncMailboxMessages(nx, this.#m.conversationMessages(a.id, f === undefined ? {} : { fromCreatedAt: f }));
    if (p<$b>("x106", { c: this.#w(nx.messages, pg.messages) })) this.#y(t, pg, nx);
    const live = this.#c.snapshot(a.id);
    if (live) {
      const lf = live.messages[0]?.createdAt;
      this.syncMailboxMessages(live, this.#m.conversationMessages(a.id, lf === undefined ? {} : { fromCreatedAt: lf }));
    }
    return !this.#z(nx.messages) && !(live && this.#z(live.messages));
  }

  #y(t: $s, prev: S, nx: S) {
    const pm = new Map(prev.messages.map((m) => [m.id, m]));
    const ch = this.#d.changedConversationMessages(t, nx.messages, pm);
    const ids = new Set(nx.messages.map((m) => m.id));
    const rm = [...pm.keys()].filter((id) => !ids.has(id));
    if (!p<$b>("x107", { c: ch.length, r: rm.length })) return;
    this.#d.persistConversationChanges({
      agentId: prev.agentId,
      threadId: t,
      activeTurnId: nx.activeTurnId,
      changedMessages: ch,
      removedMessageIds: rm,
      eventType: "conversation.mailbox-reconciled",
      detail: { messageCount: ch.length },
    });
  }

  queueSnapshot(a: $s): Qn {
    return this.withHold(this.#m.listQueue(a));
  }

  withHold(s: Qn): Qn {
    if (!s.deliveries.some((e) => e.status === "queued")) return s;
    const h = this.#h.queueHold(s.agentId);
    return h ? { ...s, hold: h } : s;
  }

  emitQueue(a: $s) {
    const s = this.queueSnapshot(a);
    let rec = false;
    for (const e of [...s.deliveries, ...this.#m.taskRoutineDeliveries(a)])
      if (this.#r.reconcileDelivery(e)) rec = true;
    this.#h.emit({ type: "queue-changed", snapshot: s });
    if (rec) this.#r.stateChanged(a);
    this.#g();
    const ts = new Set([a, ...this.#m.senderAgentIdsForRecipient(a)]);
    for (const id of ts) {
      const t = this.#c.snapshotToUpdate(id);
      if (!t) continue;
      const b = cs(t);
      this.syncMailboxMessages(t);
      const af = cs(t);
      const dc = p<"emit" | "publish" | "none">("x108", {
        c: af !== b,
        p: this.#c.hasPublishedConversation(id),
      });
      if (dc === "emit") this.#c.emitConversation(t);
      else if (dc === "publish") this.#c.publishConversation(t, af);
    }
  }

  retryDeliveryReconciliation(a: $s, t?: $s, ds: readonly $s[] = []) {
    queueMicrotask(() => {
      E.runFork(
        E.gen({ self: this }, function* () {
          if (t && this.#c.snapshotWithTurn(a, t)) {
            const u = new Set(ds);
            for (const id of u) {
              const d = this.#m.getDelivery(id)?.delivery;
              if (d?.recipientAgentId !== a || d.status !== "starting" || d.turnId !== null) continue;
              yield* this.#m.markRunning(id, t);
            }
          }
          yield* E.sync(() => {
            this.emitQueue(a);
            const s = this.#c.snapshotToUpdate(a);
            if (s) this.#c.emitConversation(s);
          });
        })
          .pipe(
            E.catch((e) =>
              E.sync(() => {
                this.#h.emitError("delivery_reconciliation_pending", e, a);
              }),
            ),
          )
          .pipe(E.forkIn(this.#o(), { startImmediately: true })),
      );
    });
  }

  #z(ms: readonly M[]) {
    return p<$b>("x111", {
      m: ms.map((m) => ({
        d: m.exchange?.direction ?? null,
        s: (m.exchange?.deliveries ?? []).map((e) => e.status),
      })),
    });
  }

  #w(l: readonly M[], r: readonly M[]) {
    return p<$b>("x109", {
      l: JSON.stringify(l.map(wq)),
      r: JSON.stringify(r.map(wq)),
    });
  }
}
type $s = string;
type $b = boolean;
type $n = number;
