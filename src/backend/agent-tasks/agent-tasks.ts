import { createHash as ai, randomUUID as ar } from "node:crypto";
import { agentProviderDescriptor as N } from "@openbot/contracts/agent-providers";
import { sortConversationMessages as M } from "@openbot/contracts/conversation-order";
import { INPUT_LIMITS as p } from "@openbot/contracts/input-limits";
import * as n0 from "@openbot/contracts/ipc";
import { isString as an, type DynamicRecord as D, isDynamicRecord as J } from "@openbot/contracts/runtime-values";
import { sourceText as x } from "@openbot/i18n/source";
import { createOpenBotLogger as af } from "@openbot/logging";
import { Semaphore as al, Schema as ao, Deferred as I, Effect as w } from "effect";
import { z } from "zod";
import type { ConversationRuntime as ag } from "../agent/conversation-runtime";
import { type TaskReportState as K, TASK_REPORT_CUT_MARK as X } from "../agent/delivery-content";
import type { TaskLanes as au } from "../agent/drain-scheduler";
import {
  openBotToolResult as aj,
  type OpenBotToolResponse as C,
  openBotToolFailure as u,
} from "../agent/routine-tools";
import * as n1 from "../agent-threads/agent-thread-store";
import { decodeConversationMessageJson } from "../database/database-rows";
import type { MailboxStore as ap } from "../mailbox-store";
import type { EnqueueInput as W } from "../mailbox-store-types";
import { requireTruthyNative as ah, requireNative as F, nativeDocument as L } from "../native-request";
import { type BridgeValue as aq, bridgeValue as E } from "../rust-backend";
import { rustRules } from "../rust-logic";
import { storedSync as at } from "../stored-state-effects";
import type { AgentTasksOptions as ak, AgentTasksHooks as am } from "./agent-tasks-types";

const O = af("agent-tasks");
const rules = rustRules("coordinationRules");
const P = 150;
const Q = 8;
const R = "start_task";

export { R as START_TASK_TOOL };

const S = "message_task";

export { S as MESSAGE_TASK_TOOL };

const U = "close_task";

export { U as CLOSE_TASK_TOOL };

const V: ReadonlySet<string> = new Set([R, S, U]);
const Y = 8;
const Z = z.strictObject({
  title: z.string().trim().min(1).max(p.agentTaskTitle),
  brief: z.string().trim().min(1).max(p.messageText),
});

export { Z as startTaskToolSchema };

const _ = z.string().trim().min(1).max(p.identifier);
const $ = z.strictObject({ taskId: _, text: z.string().trim().min(1).max(p.messageText) });

export { $ as messageTaskToolSchema };

const aa = z.strictObject({ taskId: _ });

export { aa as closeTaskToolSchema };

export class AgentTaskBranchFailed extends ao.TaggedError<AgentTaskBranchFailed>()("AgentTaskBranchFailed", {
  reason: ao.Literals(["source-not-found", "source-busy", "message-not-found", "thread-limit", "storage"]),
  cause: ao.Defect(),
}) {}

type aK = AgentTaskBranchFailed["reason"];

export class AgentThreadLimitError extends Error {
  constructor() {
    super(x("error.backend.threadOpenLimitReached", { count: p.agentTasks }));
  }
}

const ab = <A>(b: aK, c: () => A): w.Effect<A, AgentTaskBranchFailed> =>
  w.try({ try: c, catch: (a) => new AgentTaskBranchFailed({ reason: b, cause: a }) });

const ac = new FinalizationRegistry<number>((a) => {
  try {
    E({ op: "agentTasks.drop", instance: a });
  } catch {
    return;
  }
});

function ad<T>(a: string, b: D): T {
  return F(L<T>("json", JSON.stringify(E({ op: a, ...b }))));
}

function aw<T>(a: string, b: D): T {
  return F(L<T>("json", JSON.stringify(E({ op: `backendMediumLogic.${a}`, ...b }))));
}

function ae(a: AgentTasks): number {
  const b = E({ op: "agentTasks.create" });
  if (!J(b) || typeof b.instance !== "number") {
    throw new Error(z0);
  }
  ac.register(a, b.instance);
  return b.instance;
}

function ba(op: string, bl: D): aq {
  return E({ op: `orchestrationFlow.${op}`, ...bl });
}

function aF(op: string, bm: D): D {
  const bf = ba(op, bm);
  if (!J(bf)) {
    throw new Error(z0);
  }
  return bf;
}

function aU(op: string, bn: D): string {
  const bg = ba(op, bn);
  if (!an(bg)) {
    throw new Error(z0);
  }
  return bg;
}

function av(bx: n1.AgentThreadRecord | null, bh: string | null) {
  return aw<{ o: boolean; m: boolean; s: boolean; p: boolean; a: boolean; g: boolean; b: boolean; r: boolean }>(
    "agentTaskFlags",
    { task: bx, agentId: bh },
  );
}

interface aC {
  i: string;
  a: string;
  t: string;
  m?: string;
}

const aQ = (bb: readonly n0.ConversationMessage[]): n0.AttachmentSummary[] =>
  aw<n0.AttachmentSummary[]>("agentBranchFiles", { messages: bb });

const aG = (by: string): string => aw<string>("agentNormalizeTitle", { text: by, limit: p.agentTaskTitle });

const aR = (aS: string | null, bc: readonly n0.ConversationMessage[], bo: readonly string[]): string =>
  aw<string>("agentBranchTitle", {
    sourceTitle: aS,
    messages: bc,
    titles: bo,
    limit: p.agentTaskTitle,
    fallback: x("status.agent.branchTitle"),
  });

const aD = (bp: Pick<n1.AgentThreadRecord, "taskId" | "title">, bi: readonly string[]) =>
  aw<C>("agentStartedTaskResult", {
    taskId: bp.taskId,
    title: bp.title,
    waiting: [...bi],
  });

const ax = (bq: Pick<n1.AgentThreadRecord, "taskId" | "title">, bj: boolean) =>
  aw<C>("agentMessagedTaskResult", {
    taskId: bq.taskId,
    title: bq.title,
    running: bj,
  });

const aH = (br: n1.AgentThreadRecord, bs: string, bt: string | null): string =>
  aw<string>("agentTaskReportText", {
    title: br.title,
    status: bs,
    cutMark: X,
    answer: bt,
    error: br.error,
  });

const aV = (bu: string | null): n0.AgentTaskHold | null =>
  aw<n0.AgentTaskHold | null>("agentPublicHold", { reason: bu });

export class AgentTasks implements au {
  #h = ae(this);
  #a: n1.AgentThreadStore;
  #c: ap;
  #b: ag;
  #f: am;
  #d = new Map<string, NodeJS.Timeout>();
  #e = new Map<string, Set<I.Deferred<void>>>();
  #K = al.makeUnsafe(1);
  #J = al.makeUnsafe(1);

  #D(a: string, b: string) {
    ad("agentTasks.progressSet", { instance: this.#h, taskId: a, detail: b });
  }

  #E(a: string) {
    return ad<string | null>("agentTasks.progressGet", { instance: this.#h, taskId: a });
  }

  #F(a: string, b: string) {
    ad("agentTasks.turnStarted", { instance: this.#h, taskId: a, turnId: b });
  }

  #G(a: string, b: string, c: boolean) {
    ad("agentTasks.markStopped", { instance: this.#h, taskId: a, turnId: b, byUser: c });
  }

  #H(a: string) {
    return ad<string | null>("agentTasks.stoppedTurnGet", { instance: this.#h, taskId: a });
  }

  #k(a: string) {
    ad("agentTasks.forgetTask", { instance: this.#h, taskId: a });
  }

  #z(a: string) {
    return ad<boolean>("agentTasks.reportingHas", { instance: this.#h, taskId: a });
  }

  #n(a: string) {
    ad("agentTasks.pendingReportBegin", { instance: this.#h, taskId: a });
  }

  #t(a: string) {
    ad("agentTasks.pendingReportEnd", { instance: this.#h, taskId: a });
  }

  constructor(d: ak) {
    this.#a = d.store;
    this.#c = d.mailbox;
    this.#b = d.conversation;
    this.#f = d.hooks;
  }

  threadId(b: string): string | null {
    const c = this.#a.task(b);
    return c && av(c, null).o ? c.threadId : null;
  }

  reporting(a: string): boolean {
    return this.#z(a);
  }

  openTaskIds(b: string): readonly string[] {
    return this.#a.openTaskIds(b);
  }

  limit(a: string): number {
    const b = this.#f.agent(a);
    return b ? n0.agentTaskLimit(b, this.#f.defaultTaskLimit()) : 1;
  }

  oneTurnAtATime(a: string): boolean {
    const b = this.#f.agent(a);
    return b !== undefined && !N(b.provider).concurrentTurns;
  }

  failed(b: string, c: string) {
    const d = this.#a.task(b);
    if (!d) return;
    this.#a.setError(b, c.slice(0, p.agentTaskError));
    this.changed(d.agentId);
  }

  snapshot(b: string): n0.AgentTasksSnapshot {
    return { agentId: b, tasks: this.#i(b, this.#a.list(b)), limit: this.limit(b) };
  }

  archivedPage(b: string, c: n0.ArchivedAgentTasksCursor | null): n0.ArchivedAgentTasksPage {
    const d = this.#a.archivedPage(b, c, p.agentTasks + 1);
    const bd = aF("archivePage", { rows: d, limit: p.agentTasks });
    const bz = Array.isArray(bd.rows) ? d.slice(0, bd.rows.length) : [];
    return { tasks: this.#i(b, bz), hasMore: bd.hasMore === true };
  }

  #s(bk: string, bv: string, bA: boolean) {
    const be = this.#a.task(bv);
    const aZ = aU("taskAccess", { agentId: bk, open: bA, task: be });
    if (aZ === "missing" || !be) {
      throw new Error(x("error.backend.threadNotFound"));
    }
    if (aZ === "archived") {
      throw new Error(x("error.backend.threadArchived"));
    }
    return be;
  }

  read(c: string, d: string): n0.ConversationSnapshot {
    const e = this.#s(c, d, false);
    this.#b.registerTaskThread(c, e.threadId);
    return this.#b.ensureSnapshot(c, e.threadId);
  }

  requireOpen(c: string, d: string): n1.AgentThreadRecord {
    const e = this.#s(c, d, true);
    this.#b.registerTaskThread(c, e.threadId);
    return e;
  }

  recent(b: string, c: string | null, d: number, e?: n1.ThreadListPosition | null): n1.AgentThreadRecord[] {
    return this.#a.recent(b, c, d, e);
  }

  has(b: string, c: string): boolean {
    return av(this.#a.task(c), b).m;
  }

  require(b: string, c: string): n1.AgentThreadRecord {
    return this.#s(b, c, false);
  }

  create(c: string, d: string, e: n1.AgentThreadOrigin): n1.AgentThreadRecord {
    const f = aG(d);
    if (!f) throw new Error(x("error.backend.threadTitleRequired"));
    this.#j(c);
    const g = this.#a.create({ agentId: c, origin: e, title: f, titleSource: e === "agent" ? "agent" : "auto" });
    this.#b.registerTaskThread(c, g.threadId);
    return g;
  }

  routineThread(c: string, d: string, e: string): n1.AgentThreadRecord | null {
    const aA = this.#a.threadForRoutine(c, d);
    const aI = aw<{ a: "none" | "existing" | "create"; o: boolean; r: boolean; t: string }>("agentRoutineThread", {
      existing: aA,
      text: e,
      titleLimit: p.agentTaskTitle,
      openLimit: p.agentTasks,
      openCount: this.#a.openTaskIds(c).length,
    });
    if (aI.a === "none") return null;
    const aL = aI.t;
    if (aI.a === "existing" && aA) {
      if (aI.o) {
        this.reopen(aA);
      } else {
        this.#b.registerTaskThread(c, aA.threadId);
      }
      const az = this.#a.task(aA.taskId);
      if (!az) return null;
      if (aI.r && aL) {
        this.#a.retitle(az.threadId, aL);
        this.changed(az.agentId);
        return this.#a.task(az.taskId) ?? az;
      }
      return az;
    }
    if (aI.a === "create" && aL) {
      const aT = this.#a.create({ agentId: c, origin: "agent", title: aL, titleSource: "agent", routineId: d });
      this.#b.registerTaskThread(c, aT.threadId);
      this.changed(c);
      return aT;
    }
    return null;
  }

  isSideThread(b: string, c: string): boolean {
    return av(this.#a.task(c), b).s;
  }

  waitThread(b: string, c: string): n1.AgentThreadRecord | null {
    const d = this.#a.task(c);
    if (!d || !av(d, b).s) return null;
    return this.#o(b, d);
  }

  #o(c: string, d: n1.AgentThreadRecord) {
    if (av(d, null).o) {
      this.#b.registerTaskThread(c, d.threadId);
      return d;
    }
    if (this.#a.openTaskIds(c).length >= p.agentTasks) return null;
    this.reopen(d);
    return this.#a.task(d.taskId);
  }

  taskReport(b: string): K | null {
    const c = this.#a.task(b);
    if (!c) return null;
    return ad<K | null>("agentTasks.reportState", {
      instance: this.#h,
      task: c,
      limit: Y,
      open: this.#w(this.#a.openTaskIds(c.agentId)).map((a) => ({ ...a, finished: a.taskId === b || this.#u(a) })),
    });
  }

  isRoutineThread(b: string): boolean {
    return av(this.#a.task(b), null).r;
  }

  threadOfRoutine(b: string, c: string): n1.AgentThreadRecord | null {
    return this.#a.threadForRoutine(b, c);
  }

  branch(a: n0.BranchAgentTaskInput): w.Effect<n1.AgentThreadRecord, AgentTaskBranchFailed> {
    return this.#K.withPermit(this.#L(a));
  }

  #L = w.fn("AgentTasks.branch")(function* (
    this: AgentTasks,
    f,
  ): w.fn.Return<n1.AgentThreadRecord, AgentTaskBranchFailed> {
    const g = this.#a.branchFor(f.agentId, f.requestId);
    if (g) {
      this.#b.registerTaskThread(g.agentId, g.threadId);
      return g;
    }
    const h = yield* ab("source-not-found", () => this.#A(f));
    yield* ab("source-busy", () => {
      if (h.running) throw new Error(x("error.backend.branchSourceBusy"));
    });
    yield* ab("thread-limit", () => this.#j(f.agentId));
    const i = yield* ab("message-not-found", () => {
      const b = this.#a.branchSource(h.threadId, f.messageId);
      if (!b) throw new Error(x("error.backend.branchMessageNotFound"));
      return b.map(decodeConversationMessageJson);
    });
    const k = aR(h.title, i, h.title === null ? [] : this.#a.titles(f.agentId));
    const l = `openbot-thread-${ar()}`;
    const m: string[] = [];
    const n = yield* w
      .gen({ self: this }, function* () {
        const e = new Map<string, n0.AttachmentSummary>();
        for (const d of aQ(i)) {
          if (e.has(d.id)) continue;
          const a = yield* this.#c.resolveAttachment(d.id);
          if (!a) continue;
          const b = yield* this.#c.stageGeneratedCopy({
            sourcePath: a.path,
            name: a.name,
            mimeType: a.mimeType,
            ownerAgentId: f.agentId,
            ownerThreadId: l,
          });
          m.push(b.id);
          e.set(d.id, b);
        }
        return yield* ab("storage", () =>
          this.#c.persistGeneratedAttachmentsWith(m, "attachment.branch-copied", () =>
            this.#a.branch({
              agentId: f.agentId,
              requestId: f.requestId,
              threadId: l,
              title: k,
              sourceThreadId: h.threadId,
              sourceMessageId: f.messageId,
              messages: n1.messageCopies.copiedMessages(i, Object.fromEntries(e)),
            }),
          ),
        );
      })
      .pipe(
        w.mapError((a) =>
          a instanceof AgentTaskBranchFailed ? a : new AgentTaskBranchFailed({ reason: "storage", cause: a.cause }),
        ),
        w.onError(() => this.#c.discardStagedGeneratedAttachments(m).pipe(w.ignore)),
      );
    this.#b.registerTaskThread(n.agentId, n.threadId);
    return n;
  });

  #A(d: n0.BranchAgentTaskInput) {
    const aJ = d.taskId === null ? null : this.#a.task(d.taskId);
    const aE = d.taskId === null ? this.#b.loadedSnapshot(d.agentId) : null;
    const aW = aw<{ o: false } | { o: true; i: string; t: string | null; r: boolean }>("agentBranchSource", {
      agentId: d.agentId,
      taskId: d.taskId,
      mainThreadId: d.taskId === null ? (this.#f.agent(d.agentId)?.threadId ?? null) : null,
      snapshot: aE ? { threadId: aE.threadId, activeTurnId: aE.activeTurnId ?? null } : null,
      task: aJ,
      executionActive: aJ ? Boolean(this.#b.loadedExecutionSnapshot(aJ.threadId)?.activeTurnId) : false,
      laneActive: aJ ? this.#c.laneActive(aJ.agentId, aJ.taskId) : false,
    });
    if (!aW.o) {
      throw new Error(x("error.backend.threadNotFound"));
    }
    return { threadId: aW.i, title: aW.t, running: aW.r };
  }

  #j(b: string) {
    if (this.#a.openTaskIds(b).length >= p.agentTasks) throw new AgentThreadLimitError();
  }

  discard(c: n1.AgentThreadRecord) {
    this.#b.forgetExecutionThread(c.threadId);
    this.#a.delete(c.taskId);
  }

  rename(b: n1.AgentThreadRecord, c: string) {
    const aX = aF("renameTitle", { text: c, limit: p.agentTaskTitle });
    if (aX.ok !== true || !an(aX.title)) {
      throw new Error(x("error.backend.threadTitleRequired"));
    }
    this.#a.rename(b.threadId, aX.title);
    this.changed(b.agentId);
  }

  delete(b: n1.AgentThreadRecord) {
    this.#k(b.taskId);
    this.#e.delete(b.taskId);
    this.#a.delete(b.taskId);
    this.changed(b.agentId);
  }

  publicTask(a: n1.AgentThreadRecord): n0.AgentTask {
    return F(this.#i(a.agentId, [a])[0]);
  }

  close(a: n1.AgentThreadRecord) {
    this.#p(a);
    this.changed(a.agentId);
  }

  #p(b: n1.AgentThreadRecord) {
    this.#a.close(b.taskId);
    this.#k(b.taskId);
  }

  reopen(c: n1.AgentThreadRecord) {
    if (!av(c, null).o) this.#j(c.agentId);
    this.#a.reopen(c.taskId);
    this.#b.registerTaskThread(c.agentId, c.threadId);
    this.changed(c.agentId);
  }

  turnEnd(a: string): w.Effect<void> {
    const b = I.makeUnsafe<void>();
    const c = this.#e.get(a) ?? new Set<I.Deferred<void>>();
    this.#e.set(a, c.add(b));
    return I.await(b).pipe(
      w.ensuring(
        w.sync(() => {
          c.delete(b);
          if (c.size === 0 && this.#e.get(a) === c) this.#e.delete(a);
        }),
      ),
    );
  }

  markStopped(a: string, b: string, c: boolean) {
    this.#G(a, b, c);
  }

  stoppedTurn(a: string): string | null {
    return this.#H(a);
  }

  executionThreads(): Array<{ id: string; threadId: string }> {
    return this.#a.executionThreads();
  }

  openExecutionThreads(): Array<{ id: string; threadId: string }> {
    return this.#a.openExecutionThreads();
  }

  threadForDelivery(b: string): string | null {
    const d = this.#c.taskIdForDelivery(b);
    return d ? (this.#a.task(d)?.threadId ?? null) : null;
  }

  deliveryTaskGone(b: string): boolean {
    const d = this.#c.taskIdForDelivery(b);
    return d !== null && this.#a.task(d) === null;
  }

  readonly endWorkOfGoneTasks = w.fn("AgentTasks.endWorkOfGoneTasks")(function* (this: AgentTasks) {
    const d = new Set<string>();
    for (const b of this.#c.unfinishedTaskDeliveries()) {
      if (this.#a.task(b.taskId)) continue;
      if (b.queued) yield* at(() => this.#c.cancelNow(b.agentId, b.deliveryId));
      else yield* this.#c.markTerminal(b.deliveryId, "interrupted", x("error.backend.threadNotFound"));
      d.add(b.agentId);
    }
    return [...d];
  });

  isPersonThread(b: string, c: string): boolean {
    return av(this.#a.taskForThread(c), b).p;
  }

  isStartedTaskThread(b: string, c: string): boolean {
    return av(this.#a.taskForThread(c), b).g;
  }

  isBranchThread(b: string): boolean {
    return av(this.#a.taskForThread(b), null).b;
  }

  isRoutineThreadId(b: string): boolean {
    return av(this.#a.taskForThread(b), null).r;
  }

  taskForThread(b: string): string | null {
    return this.#a.taskForThread(b)?.taskId ?? null;
  }

  threadIdsForAgent(b: string): string[] {
    return this.#a.threadIdsForAgent(b);
  }

  deleteForAgent(c: string) {
    this.#g(c);
    for (const b of this.#a.taskIdsForAgent(c)) {
      this.#k(b);
    }
    this.#a.deleteForAgent(c);
  }

  readonly handleTool = w.fn("AgentTasks.handleTool")(function* (this: AgentTasks, b, c): w.fn.Return<C | null> {
    if (!V.has(b.tool)) return null;
    if (b.tool === S) {
      const a = $.safeParse(b.arguments);
      if (!a.success) return u(x("error.backend.taskControlInvalid"));
      if (c.inExecutionThread) return u(x("error.backend.taskOwnChatOnly"));
      return yield* this.#J.withPermit(this.#B(b, c, a.data));
    }
    if (b.tool === U) {
      const a = aa.safeParse(b.arguments);
      if (!a.success) return u(x("error.backend.taskControlInvalid"));
      if (c.inExecutionThread) return u(x("error.backend.taskOwnChatOnly"));
      return yield* this.#N(c, a.data.taskId);
    }
    const d = Z.safeParse(b.arguments);
    if (!d.success) return u(x("error.backend.taskToolInvalid"));
    if (c.inExecutionThread) return u(x("error.backend.taskOwnChatOnly"));
    return yield* this.#J.withPermit(this.#B(b, c, d.data));
  });

  #x(b: string, c: string) {
    const d = this.#a.task(c);
    return d && av(d, b).g ? d : null;
  }

  #N = w.fn("AgentTasks.close")(function* (this: AgentTasks, c, d): w.fn.Return<C> {
    const e = this.#x(c.agentId, d);
    if (!e) return u(x("error.backend.taskNotFound"));
    if (av(e, null).o) {
      const b = yield* this.#f.closeTask(c.agentId, e.taskId).pipe(
        w.as(true),
        w.catch((a) =>
          w.sync(() => {
            O.warn("Could not close a task for its agent.", { agentId: c.agentId, error: a });
            return false;
          }),
        ),
      );
      if (!b) return u(x("error.backend.taskStillRunning"));
    }
    return aj({ taskId: e.taskId, title: e.title, state: "closed" });
  });

  #B = w.fn("AgentTasks.dispatch")(function* (this: AgentTasks, e, g, h): w.fn.Return<C> {
    const { agentId: i } = g;
    const j = "brief" in h;
    const k = j ? null : this.#x(i, h.taskId);
    if (!j && !k) return u(x("error.backend.taskNotFound"));
    const m = `${j ? "start" : "message"}-task:${ai("sha256")
      .update(JSON.stringify([i, e.turnId, e.callId]))
      .digest("hex")}`;
    const n = this.#c.deliveryForKey(m);
    if (n) {
      if (k) return ax(k, false);
      const b = this.#c.taskIdForDelivery(n.delivery.id);
      const d = b ? this.#a.task(b) : null;
      if (d) return this.#l(d);
    }
    const o = k !== null && av(k, null).o && !this.#u(k);
    const q = o ? [] : this.#a.openTaskIds(i);
    const r = this.#w(q);
    const s = j && r.length >= p.agentTasks - 1;
    const t = s ? this.#a.threadIdsWithUserMessages(r.map((a) => a.threadId)) : undefined;
    const v = aw<{ a: string; r: number[] }>("agentAdmission", {
      open: r,
      finished: r.map((a) => a.routineId !== null || this.#u(a)),
      held: r.map((a) => s && this.#c.openRequestsHeldByTask(i, a.taskId).length > 0),
      userWritten: r.map((a) => t?.includes(a.threadId) ?? false),
      limit: p.agentTasks,
      unfinishedLimit: Q,
      openCount: q.length,
      starting: j,
      running: o,
      reopening: Boolean(k?.closedAt),
    });
    if (v.a === "unfinished") {
      return u(x("error.backend.taskUnfinishedLimit", { count: Q }));
    }
    if (v.a === "full") {
      return u(x("error.backend.threadOpenLimitReached", { count: p.agentTasks }));
    }
    if (v.a === "reopen" && k) this.reopen(k);
    const y = v.r.map((bw) => F(r[bw]));
    for (const a of y) this.#p(a);
    const A = j ? this.create(i, h.title, "agent") : ah(k);
    if (y.length) yield* this.#f.archived(i, y);
    const aM = aw<W>("agentDispatchEnqueue", {
      agentId: i,
      requesterIds: g.requesterIds,
      starting: j,
      taskId: A.taskId,
      ...(j ? { heldRequestIds: this.#c.openTeammateRequestIds(i, e.turnId) } : {}),
      text: j ? h.brief : h.text,
      key: m,
    });
    const B = yield* this.#c.enqueue(aM).pipe(
      w.as(true),
      w.catch((a) =>
        w.sync(() => {
          O.warn(j ? "Could not queue the brief of a new task." : "Could not queue a message for a task.", {
            agentId: i,
            error: a.cause,
          });
          return false;
        }),
      ),
    );
    for (const a of y) yield* this.releaseHeldRequests(a);
    if (!B) {
      if (j) this.discard(A);
      if (y.length) this.changed(i);
      return u(x(j ? "error.backend.taskStartFailed" : "error.backend.taskMessageFailed"));
    }
    this.changed(i);
    this.#f.queued(i);
    return j ? this.#l(A) : ax(A, o);
  });

  #l(b: n1.AgentThreadRecord) {
    const d = [
      ...new Set(
        this.#c.openRequestsHeldByTask(b.agentId, b.taskId).flatMap((a) => this.#c.requestSenderAgentId(a) ?? []),
      ),
    ].map((a) => this.#f.agent(a)?.name ?? a);
    return aD(b, d);
  }

  readonly releaseHeldRequests = w.fn("AgentTasks.releaseHeldRequests")(function* (
    this: AgentTasks,
    a,
  ): w.fn.Return<void> {
    const b = this.#q(a);
    if (b.length === 0) return;
    const c = `task-release:${ai("sha256")
      .update(JSON.stringify([a.taskId, b]))
      .digest("hex")}`;
    yield* this.#m(a, b, a.title, c, "Could not queue the report of a closed task.");
  });

  readonly releaseAfterLostWork = w.fn("AgentTasks.releaseAfterLostWork")(function* (
    this: AgentTasks,
    b,
  ): w.fn.Return<void> {
    const d = this.#a.task(b);
    if (!d || !av(d, null).o || this.#c.taskAwaitsTeammate(d.agentId, b) || this.#q(d).length === 0) {
      return;
    }
    this.#a.setOutcome(b, "interrupted");
    this.changed(d.agentId);
    yield* this.releaseHeldRequests(d);
  });

  #q(d: n1.AgentThreadRecord) {
    return this.#c.requestsLeftByTask(d.agentId, d.taskId).filter((a) => {
      const b = this.#c.requestSenderAgentId(a);
      return b !== null && this.#f.agent(b) !== undefined;
    });
  }

  changed(a: string) {
    this.#g(a);
    this.#f.emit({ type: "agent-tasks-changed", snapshot: this.snapshot(a) });
  }

  #v(b: string) {
    if (this.#d.has(b)) return;
    this.#d.set(
      b,
      setTimeout(() => {
        this.#d.delete(b);
        try {
          this.changed(b);
        } catch (a) {
          O.warn("Could not send the task list with its progress.", { agentId: b, error: a });
        }
      }, P),
    );
  }

  #g(a: string) {
    const b = this.#d.get(a);
    if (!b) return;
    clearTimeout(b);
    this.#d.delete(a);
  }

  dispose() {
    for (const a of this.#d.values()) clearTimeout(a);
    this.#d.clear();
  }

  event(k: n0.AgentEvent): boolean {
    switch (k.type) {
      case "conversation": {
        const a = this.#r(k.snapshot.threadId);
        if (!a) return false;
        this.#f.emit({ type: "agent-task-conversation", taskId: a.taskId, snapshot: k.snapshot });
        return true;
      }
      case "conversation-delta": {
        const a = this.#r(k.threadId);
        if (!a) return false;
        this.#f.emit({ ...k, type: "agent-task-conversation-delta", taskId: a.taskId });
        return true;
      }
      case "turn-progress": {
        const a = this.#r(k.threadId);
        if (!a) return false;
        this.#D(a.taskId, k.detail.slice(0, p.agentTaskProgress));
        this.#v(a.agentId);
        return true;
      }
      case "turn-started": {
        const b = this.#r(k.threadId);
        if (!b) return false;
        this.#F(b.taskId, k.turnId);
        if (b.error !== null) this.#a.setError(b.taskId, null);
        this.#a.touch(b.taskId);
        this.changed(b.agentId);
        return true;
      }
      case "turn-completed": {
        const b = this.#r(k.threadId);
        if (!b) return false;
        const {
          announced: d,
          reports: g,
          outcome: i,
        } = ad<{ announced: boolean; reports: boolean; outcome: n0.AgentTaskOutcome }>("agentTasks.turnCompleted", {
          instance: this.#h,
          task: b,
          turnId: k.turnId,
          status: k.status,
          quiet: k.quiet,
          continues: k.continues,
          user: k.origin === "user",
          held: k.origin === "user" && this.#c.openRequestsHeldByTask(b.agentId, b.taskId).length > 0,
          waiting: this.#c.taskAwaitsAgent(b.agentId, b.taskId),
        });
        this.#a.setOutcome(b.taskId, i);
        this.changed(b.agentId);
        const j = this.#e.get(b.taskId);
        this.#e.delete(b.taskId);
        for (const a of j ?? []) I.doneUnsafe(a, w.void);
        if (d) {
          this.#f.emit({ type: "thread-turn-completed", taskId: b.taskId, routine: b.routineId !== null, turn: k });
          if (g) this.#f.fork(this.#I(b, k));
        }
        return true;
      }
      case "queue-changed":
        if (this.#a.openTaskIds(k.snapshot.agentId).length > 0) this.changed(k.snapshot.agentId);
        return false;
      default:
        return false;
    }
  }

  #I(a: n1.AgentThreadRecord, b: n0.AgentTurnCompletedEvent) {
    this.#n(a.taskId);
    return this.#M(a, b).pipe(
      w.ensuring(
        w.sync(() => {
          this.#t(a.taskId);
        }),
      ),
    );
  }

  #M = w.fn("AgentTasks.report")(function* (this: AgentTasks, b, d): w.fn.Return<void> {
    const e = this.#a.task(b.taskId) ?? b;
    if (d.status === "completed") {
      yield* this.#y(e, d.turnId).pipe(
        w.catchCause((a) =>
          w.sync(() => O.warn("Could not show task pages in the main chat.", { agentId: e.agentId, cause: a })),
        ),
      );
    }
    const g = aH(e, d.status, this.#f.turnAnswer(e.agentId, e.threadId, d.turnId));
    yield* this.#m(
      e,
      this.#c.openRequestsHeldByTask(e.agentId, e.taskId),
      g,
      `task-report:${d.turnId}`,
      "Could not queue a task report.",
    );
  });

  #m = w.fn("AgentTasks.enqueueReport")(function* (this: AgentTasks, b, d, e, g, h) {
    const aN = aw<W>("agentReportEnqueue", {
      agentId: b.agentId,
      taskId: b.taskId,
      requesterIds: this.#c.taskRequesterIds(b.taskId),
      heldRequestIds: d,
      text: e,
      key: g,
    });
    const i = yield* this.#c.enqueue(aN).pipe(
      w.as(true),
      w.catch((a) =>
        w.sync(() => {
          O.warn(h, { agentId: b.agentId, error: a.cause });
          return false;
        }),
      ),
    );
    if (i) this.#f.queued(b.agentId);
  });

  #y = w.fn("AgentTasks.showTaskPages")(function* (this: AgentTasks, i, j) {
    const k = this.#f.agent(i.agentId)?.threadId;
    if (!k) return;
    const aO = this.#b.ensureSnapshot(i.agentId, k).messages;
    const aP = this.#b.ensureSnapshot(i.agentId, i.threadId).messages;
    const aY = aw<aC[]>("agentTaskPages", {
      mainThreadId: k,
      taskThreadId: i.threadId,
      mainMessages: aO,
      taskMessages: aP,
    });
    const m: string[] = [];
    yield* w
      .gen({ self: this }, function* () {
        const g: n0.ConversationMessage[] = [];
        for (const ay of aY) {
          const d = yield* this.#c.resolveAttachment(ay.a);
          if (!d) continue;
          const e = yield* this.#c.stageGeneratedCopy({
            sourcePath: d.path,
            name: d.name,
            mimeType: d.mimeType,
            ownerAgentId: i.agentId,
            ownerThreadId: k,
          });
          m.push(e.id);
          g.push({
            id: ay.i,
            author: "assistant",
            source: "assistant",
            text: ay.t,
            createdAt: new Date().toISOString(),
            status: "completed",
            ...(ay.m === undefined ? {} : { itemType: ay.m }),
            attachments: [e],
          });
        }
        if (g.length === 0) return;
        const h = this.#b.ensureSnapshot(i.agentId, k);
        h.messages.push(...g);
        M(h.messages);
        try {
          h.revision = this.#c.persistGeneratedAttachmentsWithConversation(
            h,
            "attachment.task-pages-shown",
            { taskId: i.taskId, turnId: j },
            m,
          ).revision;
        } catch (b) {
          for (const a of g) h.messages.splice(h.messages.indexOf(a), 1);
          throw b;
        }
        this.#b.publishConversation(h);
      })
      .pipe(w.onError(() => this.#c.discardStagedGeneratedAttachments(m).pipe(w.ignore)));
  });

  #w(c: readonly string[]) {
    return c.flatMap((b) => this.#a.task(b) ?? []);
  }

  #u(a: n1.AgentThreadRecord) {
    return (
      !this.#b.loadedExecutionSnapshot(a.threadId)?.activeTurnId &&
      !this.#f.turnActive(a.agentId, a.threadId) &&
      !this.#c.taskBusy(a.agentId, a.taskId)
    );
  }

  #r(c: string | null) {
    if (!c || !this.#b.isTaskThread(c)) return null;
    return this.#a.taskForThread(c);
  }

  #i(e: string, g: readonly n1.AgentThreadRecord[]) {
    if (!g.length) return [];
    const f = rules<boolean[]>("openTasks", { tasks: g.map(({ closedAt }) => ({ closedAt })) });
    const h = f.includes(true) ? this.#c.taskWork(e) : undefined;
    const aB = this.#f.agent(e)?.threadId ?? null;
    const j = ba("publicTasks", {
      preview: n0.AGENT_TASK_QUEUED_PREVIEW,
      titleLimit: p.agentTaskTitle,
      awaited: h ? this.#c.awaitedThreadRequests() : [],
      tasks: g,
      activeTurnIds: g.map((c, a) =>
        f[a] ? (this.#b.loadedExecutionSnapshot(c.threadId)?.activeTurnId ?? null) : null,
      ),
      branchSources: g.map((c) =>
        c.branch && aB !== c.branch.sourceThreadId ? (this.#a.taskForThread(c.branch.sourceThreadId) ?? null) : null,
      ),
      mainThreadId: aB,
      work: h ? [...h.entries()] : null,
    });
    if (!Array.isArray(j) || !j.every(n0.isAgentTask)) {
      throw new Error(z0);
    }
    for (const a of j) {
      if (a.state === "queued") a.hold = aV(this.#f.hold(a.agentId, a.id));
      if (a.activeTurnId) a.progress = this.#E(a.id);
    }
    return j;
  }
}

const z0 = "Native operation is unavailable.";
