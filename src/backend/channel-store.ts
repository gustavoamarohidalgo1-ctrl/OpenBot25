import type {
  ChannelAssignment,
  ChannelChange,
  ChannelContext,
  ChannelHistorySummary,
  MemberFolderSource,
  TaskCounts,
} from "./channel-store-types";

export type { ChannelAssignment, ChannelContext } from "./channel-store-types";

import { randomUUID } from "node:crypto";
import type { DatabaseSync } from "node:sqlite";
import * as n0 from "@openbot/contracts/ipc";
import { markdownPreviewText } from "@openbot/contracts/markdown-preview-text";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { changesModelContent } from "./channel-history";
import { deleteAggregateHistory, deleteReceiptsOf, deleteThreadAttachments } from "./database/database-core";
import * as n1 from "./database/database-rows";
import { currentConversationMessage } from "./database/legacy-conversation-message";
import { prepareMutation } from "./database/mutation";
import { cachedRead, readQuery, readSql } from "./database/read-query";
import { withTransaction } from "./database/sqlite-transaction";
import { cachedStatement } from "./database/statement-cache";
import { nativeDocument, nativeInlineAdapter, requireNative } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { bridgeValue } from "./rust-backend";
import { parseWellFormed } from "./rust-logic";
import { revokeRoutineWebhooks } from "./webhook-route-store";
import { wholeTextSlice } from "./whole-text-slice";

type CA = ChannelAssignment;
type CC = ChannelChange;
type CX = ChannelContext;
type HS = ChannelHistorySummary;
type MF = MemberFolderSource;
type TC = TaskCounts;
type CS = n0.ChannelSummary;
type CP = n0.ChannelPage;
type CT = n0.ChannelTask;
type CM = n0.ChannelMessage;
type CTh = n0.ChannelThread;
type DB = DatabaseSync;
type OD = OpenBotDatabase;
type DR = DynamicRecord;
type CH = n0.Channel;

const ac = new FinalizationRegistry<number>((gp) => {
  try {
    bridgeValue({ op: "channelStoreState.drop", instance: gp });
  } catch {
    return;
  }
});

function l(op: string, hb: DR = {}) {
  return bridgeValue({ op: `channelStoreState.${op}`, ...hb });
}

function ag(iz: ChannelStore): number {
  const bo = l("create");
  if (!isDynamicRecord(bo) || typeof bo.instance !== "number") throw new Error("Native operation is unavailable.");
  ac.register(iz, bo.instance);
  return bo.instance;
}

function be(...ic: readonly (readonly string[])[]): string[] {
  const ev = l("dedupStrings", { groups: ic.map((ja) => [...ja]) });
  if (!Array.isArray(ev) || !ev.every(isString)) throw new Error("Native operation is unavailable.");
  return ev;
}

function f<T>(op: string, hc: DR = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `channelLogic.${op}`, ...hc }))));
}
const native = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1");
const pm = prepareMutation;
const r = readQuery;
const cr = cachedRead;
const st = sourceText;
const cb = randomUUID;

function s(ie: readonly string[]): { placeholders: string; ranking: string } {
  return f<{ placeholders: string; ranking: string }>("stateSql", { states: [...ie] });
}

const a = n1.requiredStringColumn;
const bp = n1.requiredNumberColumn;

const ad = (ky: DR): CM => {
  const hd = parseWellFormed(a(ky, "message_json"));
  if (!n0.isChannelMessage(hd)) throw new Error("Invalid stored channel message.");
  return hd;
};

const v = (js: DR[], he = false): CM[] => {
  const gi = js.map(ad);
  return he ? gi.reverse() : gi;
};

const ar = (kz: DR): CT => {
  const hf = parseWellFormed(a(kz, "task_json"));
  if (!n0.isChannelTask(hf)) throw new Error("Invalid stored channel task.");
  return hf;
};

const bq = (jt: DR[]): CT[] => jt.map(ar);

const d = (la: DR): CA => decodeAssignment(JSON.parse(a(la, "assignment_json")));

const m = (ju: DR[]): CA[] => ju.map(d);

const h = (lb: DR): CH => n0.decodeChannel(JSON.parse(a(lb, "channel_json")));

const {
  shownMessageSql: ee,
  channelSummaryRowsSql: jv,
  taskCountsSql: lc,
  channelThreadsSql: ld,
  unreadCountSql: le,
  messagesAfterReadSql: jw,
  memberFolderColumns: jx,
} = f<{
  shownMessageSql: string;
  channelSummaryRowsSql: string;
  taskCountsSql: string;
  channelThreadsSql: string;
  unreadCountSql: string;
  messagesAfterReadSql: string;
  memberFolderColumns: string;
}>("storeSql");
const cc = f<{ deleteProjectionTables: string[]; rebuildTables: string[] }>("storePlans");

export const deletedChannelMessage = (jb: CM): CM & { deleted: true } => {
  const { message, ...fields } = requireNative(native.decode("channelDeletedMessageNative", { op: "deletedMessage", entry: jb }));
  return { ...fields, deleted: true, message };
};

const j = (ew: CM): boolean => isDynamicRecord(ew) && ew.deleted === true;

export const memberFolderSource = (ci: readonly string[] | undefined, gq: readonly string[], gr: boolean): MF | null =>
  f<MF | null>("memberFolderSource", {
    foldersPresent: ci !== undefined,
    folders: ci ? [...ci] : [],
    agentIds: [...gq],
    archived: gr,
  });

function br<T>(hg: DR[string], jc: (jy: unknown) => T, dh: T): T {
  const gj = f<{ kind: "fallback" } | { kind: "value"; value: unknown }>("parsedJsonColumn", {
    text: isString(hg) ? hg : null,
  });
  if (gj.kind !== "value") return dh;
  try {
    return jc(gj.value);
  } catch {
    return dh;
  }
}

function ah(ai: unknown): CM | undefined {
  if (n0.isChannelMessage(ai)) return ai;
  if (!isDynamicRecord(ai)) return undefined;
  const ef = currentConversationMessage(ai.message);
  const di = ef ? { ...ai, message: ef } : ai;
  return n0.isChannelMessage(di) ? di : undefined;
}

function i(row: DR): MF | null {
  return f<MF | null>("storedMemberFolderSource", { row });
}

export class ChannelStore {
  readonly #state = ag(this);
  #countsConnection: DB | null = null;
  #memberFoldersConnection: DB | null = null;

  constructor(
    readonly database: OD,
    private readonly memberFoldersChanged: (jq: readonly string[]) => void = () => {},
  ) {}

  get #db(): DB {
    return this.database.connection;
  }

  #call(op: string, hh: DR = {}) {
    return l(op, { instance: this.#state, ...hh });
  }

  #callStrings(op: string, hi: DR = {}): string[] {
    const ex = this.#call(op, hi);
    if (!Array.isArray(ex) || !ex.every(isString)) throw new Error("Native operation is unavailable.");
    return ex;
  }

  memberFolders(agentId: string): readonly string[] {
    const u = this.#db;
    if (u.isTransaction)
      return this.#callStrings("memberFoldersSet", {
        sources: this.#memberFolderSources(u),
        agentId,
        store: false,
      });
    if (this.#memberFoldersConnection !== u) {
      const gs = this.#callStrings("memberFoldersSet", {
        sources: this.#memberFolderSources(u),
        agentId,
        store: true,
      });
      this.#memberFoldersConnection = u;
      return gs;
    }
    return this.#callStrings("memberFoldersGet", { agentId });
  }

  #memberFolderSources(eg: DB): Array<{ agentIds: string[]; folders: string[] }> {
    const jz = r(eg, "channelStore.readMemberFolders", jx).rows();
    const eh: Array<{ agentIds: string[]; folders: string[] }> = [];
    for (const lf of jz) {
      const dn = i(lf);
      if (dn) eh.push({ agentIds: [...dn.agentIds], folders: [...dn.folders] });
    }
    return eh;
  }

  #replaceMemberFolders(db: DB, ey: string, iv: MF | null): void {
    const ka = r(db, "channelStore.replaceMemberFolders", jx).row(ey);
    const dj = ka ? i(ka) : null;
    if (dj?.key === iv?.key) return;
    this.#memberFoldersConnection = null;
    this.memberFoldersChanged(be(dj?.agentIds ?? [], iv?.agentIds ?? []));
  }

  #forgetCounts(ez: string): void {
    this.#call("forgetCounts", { channelId: ez });
  }

  #keepsCounts(): boolean {
    const db = this.#db;
    if (db.isTransaction) return false;
    const o = n1.databaseRow(cachedStatement(db, "PRAGMA data_version").get())?.data_version;
    const dp = o === null || isString(o) || isNumber(o) || typeof o === "boolean" ? o : String(o ?? "");
    const bf = db !== this.#countsConnection;
    this.#call("syncCountsVersion", { connectionChanged: bf, dataVersion: dp });
    this.#countsConnection = db;
    return true;
  }

  messagesAfterRead(cj: string, gt: string, jd: number): number {
    const lg = n1.databaseRow(cachedStatement(this.#db, jw).get(cj, cj, gt, jd));
    return Number(lg?.messages ?? 0);
  }

  #unreadCount(an: string, bv: string, cd: string, keep: boolean): number {
    const key = `${bv}\n${cd}`;
    const ei = keep ? this.#call("unreadGet", { channelId: an, key }) : null;
    const kept = isNumber(ei) ? ei : null;
    const bs =
      kept !== null
        ? null
        : Number(
            n1.databaseRow(
              cachedStatement(this.#db, le).get(
                an,
                an,
                bv,
                bv,
                cd,
                `${n0.CHANNEL_ROUTING_EVENT_ITEM_TYPE_PREFIX}%`,
                `${n0.MCP_SIGN_IN_ITEM_TYPE_PREFIX}%`,
                `${n0.SETTING_LINK_ITEM_TYPE_PREFIX}%`,
              ),
            )?.unread ?? 0,
          );
    const aj = f<{ count: number; cacheStore: boolean }>("storeUnreadDecision", {
      kept,
      dbCount: bs,
      keep,
    });
    if (typeof aj.count !== "number" || !Number.isFinite(aj.count)) throw new Error("Native operation is unavailable.");
    if (aj.cacheStore) this.#call("unreadSet", { channelId: an, key, count: aj.count });
    return aj.count;
  }

  #taskCountsOf(bg: string, iw: boolean): TC {
    const au = iw ? this.#call("taskCountsGet", { channelId: bg }) : null;
    if (isDynamicRecord(au) && isNumber(au.running) && isNumber(au.open)) return { running: au.running, open: au.open };
    const je = n1.databaseRow(cachedStatement(this.#db, lc).get(bg));
    const dq = {
      running: Number(je?.running ?? 0),
      open: Number(je?.open ?? 0),
    };
    if (iw) this.#call("taskCountsSet", { channelId: bg, running: dq.running, open: dq.open });
    return dq;
  }

  completedMessageChanges(fa: string): number {
    const hj = this.#call("completedChangesGet", { channelId: fa });
    return isNumber(hj) ? hj : 0;
  }

  get(fb: string): CH {
    const kb = r(this.#db, "channelStore.get").row(fb);
    if (!kb) throw new Error(st("error.backend.channelNotFound"));
    return h(kb);
  }

  ids(): string[] {
    return r(this.#db, "channelStore.ids")
      .rows()
      .map((lh) => a(lh, "channel_id"));
  }

  archivedIds(): ReadonlySet<string> {
    return new Set(
      r(this.#db, "channelStore.archivedIds")
        .rows()
        .map((li) => a(li, "channel_id")),
    );
  }

  list(gu: string, z = false): CS[] {
    return this.#channelSummaries(gu, z);
  }

  #channelSummaries(dk: string, aa: boolean): CS[] {
    const ej = aa ? n0.SIGNED_OUT_CHANNEL_MEMBER_ID : dk;
    const kc = n1.databaseRows(cachedStatement(this.#db, jv).all());
    const bt = this.#keepsCounts();
    const ck = new Map<string, CTh[]>();
    for (const kd of n1.databaseRows(cachedStatement(this.#db, ld).all())) {
      const ao = n1.readColumns(kd, "columns.decodeChannelThreadRef");
      const ig = { agentId: ao.agentId, threadId: ao.threadId };
      ck.set(ao.channelId, [...(ck.get(ao.channelId) ?? []), ig]);
    }
    const gk = kc.map((ke) => {
      const av = h(ke);
      const ap = br(ke.latest_json, ah, undefined);
      const hk = this.#taskCountsOf(av.id, bt);
      return {
        channel: av,
        unreadCount: this.#unreadCount(av.id, dk, ej, bt),
        activeTasks: hk.running,
        openTasks: hk.open,
        latest: ap
          ? {
              authorName: ap.author.name,
              authorKind: ap.author.kind,
              authorId: ap.author.id,
              status: ap.message.status,
              text: previewText(ap),
              at: ap.message.createdAt,
            }
          : null,
        memberAgentIds: av.members.map((ih) => ih.agentId),
        threads: ck.get(av.id) ?? [],
      };
    });
    return f<CS[]>("summaryOutput", { inputs: gk });
  }

  create(fd: string, jf: n0.ChannelDraft): CH {
    return { ...jf, id: fd, archived: false, revision: 0, createdAt: new Date().toISOString() };
  }

  exists(fe: string): boolean {
    return this.#db.prepare(readSql("channelStore.exists")).get(fe) !== undefined;
  }

  messages(ff: string, ii = Number.MAX_SAFE_INTEGER, jg?: number): CM[] {
    const kf = cr(this.#db, "channelStore.messages", ee).rows(ff, ii, jg ?? -1);
    return v(kf, true);
  }

  messagesAfter(fg: string, gv: number): CM[] {
    return this.#messagesWhere("sequence > ?", [fg, gv]);
  }

  messagesMentioning(fh: string, cl: number, gl: readonly string[]): CM[] {
    if (!gl.length) return [];
    const ix = f<{ condition: string; params: (string | number)[] }>("storeMentionPlan", {
      channelId: fh,
      afterSequence: cl,
      values: [...gl],
    });
    return this.#messagesWhere(ix.condition, ix.params);
  }

  #messagesWhere(fi: string, ek: readonly (string | number)[]): CM[] {
    return v(cr(this.#db, "channelStore.messagesWhere", fi, ee).rows(...ek));
  }

  message(fj: string, fk: string): CM | null {
    const kg = cr(this.#db, "channelStore.message", ee).row(fj, fk);
    return kg ? ad(kg) : null;
  }

  messagesById(fl: string, ce: readonly string[]): CM[] {
    if (!ce.length) return [];
    return v(cr(this.#db, "channelStore.messagesById", ee).rows(fl, JSON.stringify(ce)));
  }

  task(fm: string, ij: string): CT | null {
    const kh = cr(this.#db, "channelStore.task").row(fm, ij);
    return kh ? ar(kh) : null;
  }

  tasks(fn: string): CT[] {
    return bq(r(this.#db, "channelStore.tasks").rows(fn));
  }

  tasksInStates(fo: string, ds: readonly CT["state"][]): CT[] {
    if (!ds.length) return [];
    const { placeholders: cw } = s(ds);
    return bq(cr(this.#db, "channelStore.tasksInStates", cw).rows(fo, ...ds));
  }

  assignments(fp: string): CA[] {
    return m(r(this.#db, "channelStore.assignments").rows(fp));
  }

  agentAssignments(fq: string, hl: string): CA[] {
    return m(cr(this.#db, "channelStore.agentAssignments").rows(fq, hl));
  }

  assignment(fr: string, cx: string): CA | null {
    const ki = cr(this.#db, "channelStore.assignment").row(fr, cx);
    return ki ? d(ki) : null;
  }

  assignmentsInStates(fs: string, dt: readonly CA["state"][]): CA[] {
    if (!dt.length) return [];
    const { placeholders: cy } = s(dt);
    return m(cr(this.#db, "channelStore.assignmentsInStates", cy).rows(fs, ...dt));
  }

  hasTaskInState(du: readonly CT["state"][]): boolean {
    if (!du.length) return false;
    const { placeholders: cz } = s(du);
    return this.#db.prepare(readSql("channelStore.hasTaskInState", cz)).get(...du) !== undefined;
  }

  hasAssignmentInState(dv: readonly CA["state"][]): boolean {
    if (!dv.length) return false;
    const { placeholders: da } = s(dv);
    return this.#db.prepare(readSql("channelStore.hasAssignmentInState", da)).get(...dv) !== undefined;
  }

  hasAgentAssignmentInState(hm: string, dw: readonly CA["state"][]): boolean {
    if (!dw.length) return false;
    const { placeholders: dc } = s(dw);
    return this.#db.prepare(readSql("channelStore.hasAgentAssignmentInState", dc)).get(hm, ...dw) !== undefined;
  }

  agentWork(hn: string, ch: readonly CA["state"][]): Array<{ assignment: CA; channel: CH }> {
    if (!ch.length) return [];
    const { placeholders: dd, ranking: ho } = s(ch);
    return r(this.#db, "channelStore.agentWork", dd, ho)
      .rows(hn, ...ch, ...ch)
      .map((kj) => ({ assignment: d(kj), channel: h(kj) }));
  }

  assignmentForDelivery(el: string): CA | null {
    const kk = r(this.#db, "channelStore.assignmentForDelivery").row(el);
    return kk ? d(kk) : null;
  }

  page(cm: string, ik?: number, jh = 100): CP {
    const gm = this.pageWithoutExtent(cm, ik, jh);
    return gm.olderCursor === null ? gm : { ...gm, ...this.olderExtent(cm, gm.olderCursor) };
  }

  pageWithoutExtent(aq: string, il?: number, hp = 100): CP {
    const ae = this.messages(aq, il, hp + 1);
    const dl = ae.length > hp;
    if (dl) ae.shift();
    return {
      channel: this.get(aq),
      tasks: this.tasks(aq),
      messages: ae,
      olderCursor: dl ? (ae[0]?.sequence ?? null) : null,
      throughSequence: this.latestSequence(aq),
    };
  }

  private latestSequence(ft: string): number {
    return this.messages(ft, undefined, 1)[0]?.sequence ?? 0;
  }

  private storedSequence(fu: string): number {
    const ji = r(this.#db, "channelStore.storedSequence").row(fu);
    return ji && typeof ji.sequence === "number" ? ji.sequence : 0;
  }

  withSeenDependencies(fv: string, fw: CT[]): CT[] {
    if (fw.some((kl) => kl.state === "waiting")) {
      return native.request<{ value: CT[] }>("withSeenDependencies", { assignments: this.assignments(fv), tasks: fw }).value;
    }
    return fw;
  }

  olderExtent(cn: string, io: number): { olderCount: number; oldestAt?: string } {
    const row = r(this.#db, "channelStore.olderExtent", ee, ee).row(cn, cn, io);
    return f<{ olderCount: number; oldestAt?: string }>("olderExtent", { row });
  }

  commit(dx: string, bu: CC, em?: (db: DB, jr: number) => void): CH {
    const co = `channels:${dx}`;
    const dm = this.database.commandResult(co);
    if (dm !== undefined) return n0.decodeChannel(dm);
    if (!bu.tasks.every(n0.isChannelTask)) throw new Error("Invalid channel task.");
    const ak = { ...n0.withBrowserMember(bu.channel), revision: bu.channel.revision + 1 };
    const hq = this.#db.prepare(readSql("channelStore.commit"));
    const gw = bu.messages.filter((en) => j(en) || hq.get(ak.id, en.id) === undefined);
    const aw = { ...bu, channel: ak, messages: gw };
    return this.database.dispatch(
      co,
      [{ aggregateType: "channel", aggregateId: ak.id, eventType: "channel.changed", payload: aw }],
      (db, fx) => {
        this.project(db, aw);
        const bb = fx[0];
        if (bb !== undefined && aw.messages.length === 0 && aw.tasks.length === 0 && aw.assignments.length === 0)
          pm(db, "channelStore.deleteOrchestrationEvents").run(ak.id, bb, ak.id);
        if (em && bb !== undefined) em(db, bb);
        return ak;
      },
    );
  }

  captureMessage(eo: CH, ep: CM): CH {
    const eq = f<{ operationId: string; commandPrefix: string; range: [string, string] }>("storeCaptureMessagePlan", {
      channelId: eo.id,
      messageId: ep.id,
      uuid: cb(),
    });
    return this.commit(eq.operationId, { channel: eo, messages: [ep], tasks: [], assignments: [] }, (db, gx) => {
      const hr = "command_id > ? AND command_id < ?";
      const er = n1
        .databaseRows(
          pm(db, "channelStore.deleteOrchestrationEventsForCaptureMessage", hr, hr).all(
            eq.range[0],
            eq.range[1],
            gx,
            eq.range[0],
            eq.range[1],
          ),
        )
        .map((lj) => a(lj, "command_id"));
      deleteReceiptsOf(db, er);
    });
  }

  deleteMessage(cp: CH, fy: CM): CH {
    const deleted = deletedChannelMessage(fy);
    const gn = f<{ updated: CH; payload: CC; operationId: string }>("storeDeleteMessagePlan", {
      channel: cp,
      deleted,
      uuid: cb(),
    });
    return this.database.dispatch(
      gn.operationId,
      [{ aggregateType: "channel", aggregateId: cp.id, eventType: "channel.changed", payload: gn.payload }],
      (db) => {
        this.project(db, gn.payload);
        const events = r(db, "channelStore.deleteMessage")
          .rows(cp.id, JSON.stringify(fy.id))
          .map((km) => ({ sequence: bp(km, "sequence"), payloadJson: a(km, "payload_json") }));
        const ip = f<{ sequence: number; payloadJson: string }[]>("storeDeleteMessageEventWrites", {
          events,
          entryId: fy.id,
          deleted,
        });
        const iq = pm(db, "channelStore.updateOrchestrationEvents");
        for (const hs of ip) iq.run(hs.payloadJson, hs.sequence);
        return gn.updated;
      },
    );
  }

  deleteHistory(k: CH): boolean {
    const al = this.storedSequence(k.id);
    if (al === 0) return false;
    const cf = f<{ updated: CH; change: CC; summary: HS; operationId: string }>("storeDeleteHistoryPlan", {
      channel: k,
      throughSequence: al,
      summaryVersion: this.summary(k.id).version,
      uuid: cb(),
    });
    this.database.dispatch(
      cf.operationId,
      [
        { aggregateType: "channel", aggregateId: k.id, eventType: "channel.changed", payload: cf.change },
        { aggregateType: "channel", aggregateId: k.id, eventType: "channel.summarized", payload: cf.summary },
      ],
      (tx, cq) => {
        this.project(tx, cf.change);
        const lk = r(tx, "channelStore.deleteHistory", ee)
          .rows(k.id)
          .map((ll) => a(ll, "message_id"));
        const dy = tx.prepare(readSql("channelStore.deleteHistoryProjectionChannelMessages"));
        const de = pm(tx, "channelStore.updateChannelMessages");
        for (const id of lk) {
          const kn = n1.databaseRow(dy.get(k.id, id));
          const ht = kn ? JSON.parse(a(kn, "message_json")) : null;
          if (n0.isChannelMessage(ht)) de.run(JSON.stringify(deletedChannelMessage(ht)), k.id, id);
        }
        pm(tx, "channelStore.upsertChannelSummaries").run(
          k.id,
          cf.summary.version,
          cf.summary.throughSequence,
          cf.summary.text,
        );
        const lm = new Set(cq);
        const fz = tx.prepare(readSql("channelStore.deleteHistoryOrchestrationEvents2"));
        const events = r(tx, "channelStore.deleteHistoryOrchestrationEvents")
          .rows(k.id)
          .flatMap((ln) => {
            const bw = bp(ln, "sequence");
            if (lm.has(bw)) return [];
            const bx = n1.databaseRow(fz.get(bw));
            return bx
              ? [
                  {
                    sequence: bw,
                    eventType: a(bx, "event_type"),
                    payloadJson: a(bx, "payload_json"),
                  },
                ]
              : [];
          });
        const ir = f<{ sequence: number; payloadJson: string }[]>("storeDeleteHistoryEventWrites", {
          events,
          ownSequences: cq,
        });
        const es = pm(tx, "channelStore.updateOrchestrationEvents");
        for (const hu of ir) es.run(hu.payloadJson, hu.sequence);
        return cf.updated;
      },
    );
    return true;
  }

  private project(db: DB, c: CC): void {
    this.#forgetCounts(c.channel.id);
    this.#replaceMemberFolders(
      db,
      c.channel.id,
      memberFolderSource(
        c.channel.folders,
        c.channel.members.map((it) => it.agentId),
        c.channel.archived === true,
      ),
    );
    pm(db, "channelStore.upsertChannels").run(c.channel.id, JSON.stringify(c.channel));
    for (const ax of c.messages) {
      const am = r(db, "channelStore.project").row(c.channel.id, ax.id);
      const ko = r(db, "channelStore.projectProjectionChannelMessages").row(c.channel.id);
      const hv = f<{ skip: boolean; assigned?: number; payloadJson?: string }>("storeProjectMessage", {
        message: ax,
        existing: am ?? null,
        last: ko ?? null,
        isDeleted: j(ax),
      });
      if (hv.skip) continue;
      const by = hv.assigned ?? 1;
      pm(db, "channelStore.upsertChannelMessages").run(c.channel.id, ax.id, by, hv.payloadJson ?? "");
      const go = am ? JSON.parse(a(am, "message_json")) : null;
      if (am && (!n0.isChannelMessage(go) || changesModelContent(go, ax))) {
        if (am.status !== "streaming") this.#call("completedChangesIncrement", { channelId: c.channel.id });
        pm(db, "channelStore.updateChannelSummaries").run(c.channel.id, by);
        pm(db, "channelStore.updateChannelContexts").run(c.channel.id, by);
      }
    }
    for (const iy of c.tasks) pm(db, "channelStore.upsertChannelTasks").run(iy.id, c.channel.id, JSON.stringify(iy));
    for (const af of c.assignments)
      pm(db, "channelStore.upsertChannelAssignments").run(
        af.id,
        c.channel.id,
        af.taskId,
        af.deliveryId,
        JSON.stringify(af),
      );
  }

  update(hw: CH, hx: Partial<Omit<CC, "channel">> = {}, dz: string = cb()): CH {
    return this.commit(dz, { channel: hw, messages: [], tasks: [], assignments: [], ...hx });
  }

  context(ab: string, ay: string): CX {
    const kp = r(this.#db, "channelStore.context").row(ab, ay);
    if (kp) return native.required.channelContextNative(kp);
    const bc = `openbot-thread-${cb()}`;
    return this.database.dispatch(
      `channel-context:${ab}:${ay}`,
      [
        {
          aggregateType: "channel",
          aggregateId: ab,
          eventType: "channel.context-created",
          payload: { agentId: ay, threadId: bc },
        },
      ],
      (db, ga) => {
        const kq = new Date().toISOString();
        pm(db, "channelStore.insertThreads").run(bc, ay, this.get(ab).name, kq, kq, ga[0] ?? 0);
        pm(db, "channelStore.insertChannelContexts").run(ab, ay, bc);
        return { threadId: bc, sessionId: null, throughSequence: 0, summaryVersion: 0 };
      },
    );
  }

  executionThreads(): Array<{ id: string; threadId: string; channelId: string }> {
    return r(this.#db, "channelStore.executionThreads")
      .rows()
      .map((kr) => n1.readColumns(kr, "columns.decodeExecutionThread"));
  }

  contextThreads(gb: string): string[] {
    return r(this.#db, "channelStore.contextThreads")
      .rows(gb)
      .map((lo) => a(lo, "thread_id"));
  }

  contexts(gc: string): Array<{ agentId: string; threadId: string }> {
    return r(this.#db, "channelStore.contexts")
      .rows(gc)
      .map((lp) => n1.readColumns(lp, "columns.contexts"));
  }

  contextResetSequence(gd: string): number {
    const jj = r(this.#db, "channelStore.contextResetSequence", ee).row(gd, n0.CONTEXT_RESET_ITEM_TYPE);
    return jj && typeof jj.sequence === "number" ? jj.sequence : 0;
  }

  contextThreadsForAgent(hy: string): string[] {
    return r(this.#db, "channelStore.contextThreadsForAgent")
      .rows(hy)
      .map((lq) => a(lq, "thread_id"));
  }

  clearAgentContexts(az: string): void {
    const bh = this.contextThreadsForAgent(az);
    if (bh.length === 0) return;
    this.database.dispatch(
      `channel-agent-contexts-cleared:${az}:${cb()}`,
      [
        {
          aggregateType: "channel-agent",
          aggregateId: az,
          eventType: "channel.agent-contexts-cleared",
          payload: { threadIds: bh },
        },
      ],
      (db, ge) => {
        const lr = new Date().toISOString();
        for (const p of bh) {
          const et = r(db, "channelStore.clearAgentContexts").row(p);
          const ea = r(db, "channelStore.clearAgentContextsProjectionThreads").row(p);
          if (!et || !ea) continue;
          deleteAggregateHistory(db, "thread", [p]);
          deleteThreadAttachments(db, p);
          pm(db, "channelStore.deleteChannelContexts").run(p);
          pm(db, "channelStore.deleteThreads").run(p);
          pm(db, "channelStore.insertThreads").run(p, az, a(ea, "title"), a(ea, "created_at"), lr, ge[0] ?? 0);
          pm(db, "channelStore.insertChannelContexts").run(a(et, "channel_id"), az, p);
        }
        return null;
      },
    );
  }

  allContextThreads(): string[] {
    return r(this.#db, "channelStore.allContextThreads")
      .rows()
      .map((ls) => a(ls, "thread_id"));
  }

  delete(e: string, eb: string = cb()): void {
    if (!this.exists(e)) throw new Error(st("error.backend.channelNotFound"));
    const cs = this.contextThreads(e);
    this.database.dispatch(
      `channel-delete:${eb}`,
      [{ aggregateType: "channel", aggregateId: e, eventType: "channel.deleted", payload: { threadIds: cs } }],
      (db) => {
        this.#forgetCounts(e);
        this.#replaceMemberFolders(db, e, null);
        const gf = r(db, "channelStore.delete")
          .rows(e)
          .map((lt) => a(lt, "memory_id"));
        const q = bi(db, e);
        revokeRoutineWebhooks(db, "channel", q, { forget: true });
        deleteAggregateHistory(db, "channel", [e]);
        deleteAggregateHistory(db, "channel-memory", gf);
        deleteAggregateHistory(db, "channel-routine", q);
        deleteAggregateHistory(db, "channel-routine-run", q);
        if (q.length) {
          const { placeholders: df } = s(q);
          pm(db, "channelStore.deleteChannelRoutineTriggers", df).run(...q);
        }
        for (const jk of cc.deleteProjectionTables) db.prepare(`DELETE FROM ${jk} WHERE channel_id = ?`).run(e);
        pm(db, "channelStore.deleteChannels").run(e);
        for (const bz of cs) {
          deleteAggregateHistory(db, "thread", [bz]);
          deleteThreadAttachments(db, bz);
          pm(db, "channelStore.deleteThreads").run(bz);
        }
        return null;
      },
    );
  }

  channelForThread(gy: string): string | null {
    const ks = cr(this.#db, "channelStore.clearAgentContexts").row(gy);
    return ks ? a(ks, "channel_id") : null;
  }

  acceptContext(bj: string, ct: string, bk: string, t: number, w: number): void {
    const hz = r(this.#db, "channelStore.acceptContext").row(bj, ct);
    if (
      f<boolean>("acceptContextSkip", {
        current: hz ?? null,
        sessionId: bk,
        throughSequence: t,
        summaryVersion: w,
      })
    )
      return;
    this.database.dispatch(
      `channel-context-accepted:${cb()}`,
      [
        {
          aggregateType: "channel",
          aggregateId: bj,
          eventType: "channel.context-accepted",
          payload: { agentId: ct, sessionId: bk, throughSequence: t, summaryVersion: w },
        },
      ],
      (db) => {
        pm(db, "channelStore.updateChannelContextsForAcceptContext").run(bk, t, w, bj, ct);
      },
    );
  }

  resetContextsForSession(cu: string): void {
    const kt = r(this.#db, "channelStore.resetContextsForSession").rows(cu);
    for (const ku of kt) this.acceptContext(a(ku, "channel_id"), a(ku, "agent_id"), cu, 0, 0);
  }

  summary(gg: string): HS {
    const jl = r(this.#db, "channelStore.summary").row(gg);
    return jl
      ? n1.readColumns(jl, "columns.decodeHistorySummary")
      : { version: 0, throughSequence: 0, text: "" };
  }

  saveSummary(bl: string, ba: HS): void {
    this.database.dispatch(
      `channel-summary:${bl}:${ba.version}`,
      [{ aggregateType: "channel", aggregateId: bl, eventType: "channel.summarized", payload: ba }],
      (db) => {
        pm(db, "channelStore.upsertChannelSummaries").run(bl, ba.version, ba.throughSequence, ba.text);
      },
    );
  }

  adoptReads(x: string, y: string): void {
    if (x === y) return;
    const kv = r(this.#db, "channelStore.adoptReads").rows(x);
    for (const kw of kv) {
      const bm = a(kw, "channel_id");
      if (this.#hasReadCursor(bm, y)) continue;
      const ca = bp(kw, "through_sequence");
      this.markRead(bm, y, ca, `adopt:${x}:${bm}`);
    }
  }

  markRead(n: string, bd: string, bn: number, ec: string): CH {
    const cg = this.storedSequence(n);
    const eu = r(this.#db, "channelStore.markRead").row(n, bd);
    const ia = f<{ throughSequence: number; skip: boolean }>("markReadPlan", {
      requestedSequence: bn,
      storedSequence: cg,
      currentThrough: eu ? bp(eu, "through_sequence") : null,
    });
    if (ia.skip) return this.get(n);
    return this.database.dispatch(
      `channel-read:${bd}:${ec}`,
      [
        {
          aggregateType: "channel",
          aggregateId: n,
          eventType: "channel.read",
          payload: { memberId: bd, throughSequence: ia.throughSequence },
        },
      ],
      (db) => {
        this.#call("unreadClearChannel", { channelId: n });
        pm(db, "channelStore.upsertChannelReads").run(n, bd, ia.throughSequence);
        return this.get(n);
      },
    );
  }

  rebuild(g: string): void {
    const db = this.#db;
    this.#forgetCounts(g);
    withTransaction(db, () => {
      const iu = r(db, "channelStore.rebuild").rows(g);
      for (const jm of cc.rebuildTables) pm(db, "channelStore.deleteChannel", jm).run(g);
      pm(db, "channelStore.deleteChannels").run(g);
      for (const ed of iu) {
        const ib = JSON.parse(a(ed, "payload_json"));
        const b = f<
          | { error: string }
          | { kind: "changed"; channel: unknown; messages: unknown[]; tasks: unknown[]; assignments: unknown[] }
          | { kind: "context-created"; agentId: string; threadId: string }
          | {
              kind: "context-accepted";
              agentId: string;
              sessionId: string;
              throughSequence: number;
              summaryVersion: number;
            }
          | { kind: "summarized"; text: string; version: number; throughSequence: number }
          | { kind: "read"; memberId: string; throughSequence: number }
        >("rebuildEvent", { eventType: String(ed.event_type), payload: ib });
        if ("error" in b) throw new Error(b.error);
        if (b.kind === "changed") {
          if (!b.messages.every(n0.isChannelMessage) || !b.tasks.every(n0.isChannelTask))
            throw new Error("Invalid channel change event.");
          this.project(db, {
            channel: n0.decodeChannel(b.channel),
            messages: b.messages,
            tasks: b.tasks,
            assignments: b.assignments.map(decodeAssignment),
          });
        } else if (b.kind === "context-created") {
          const kx = a(ed, "occurred_at");
          pm(db, "channelStore.insertThreadsForRebuild").run(
            b.threadId,
            b.agentId,
            this.get(g).name,
            kx,
            kx,
            bp(ed, "sequence"),
          );
          pm(db, "channelStore.insertChannelContexts").run(g, b.agentId, b.threadId);
        } else if (b.kind === "context-accepted") {
          pm(db, "channelStore.updateChannelContextsForAcceptContext").run(
            b.sessionId,
            b.throughSequence,
            b.summaryVersion,
            g,
            b.agentId,
          );
        } else if (b.kind === "summarized") {
          pm(db, "channelStore.insertChannelSummaries").run(g, b.version, b.throughSequence, b.text);
        } else {
          pm(db, "channelStore.upsertChannelReads").run(g, b.memberId, b.throughSequence);
        }
      }
    });
  }

  #hasReadCursor(gh: string, gz: string): boolean {
    return this.#db.prepare(readSql("channelStore.hasReadCursor")).get(gh, gz) !== undefined;
  }
}

function bi(db: DB, cv: string): string[] {
  const dg = r(db, "channelStore.channelRoutineIds")
    .rows(cv)
    .map((lu) => a(lu, "aggregate_id"));
  const ha = ["projection_channel_routines", "projection_channel_routine_runs"].flatMap((jn) =>
    r(db, "channelStore.channelRoutineIdsWHERE", jn)
      .rows(cv)
      .map((lv) => a(lv, "routine_id")),
  );
  return be(dg, ha);
}

export const previewText = (entry: CM): string => {
  const { text, questionPrompt, attachments } = entry.message;
  const limit = n0.CHANNEL_PREVIEW_LIMIT;
  const preview = {
    op: "preview",
    markdownText: markdownPreviewText(wholeTextSlice(text, limit * 16)),
    hasQuestion: questionPrompt !== undefined,
    hasAttachments: Boolean(attachments?.length),
    limit,
  };
  return requireNative(native.select("text", preview, "text"));
};
const states = ["queued", "starting", "running", "completed", "failed", "interrupted"];
export const decodeAssignment = (value: unknown): CA =>
  requireNative(native.decode("channelAssignmentNative", { op: "assignment", value, states }));
