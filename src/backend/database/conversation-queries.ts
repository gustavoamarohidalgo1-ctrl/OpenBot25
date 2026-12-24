import type {
  ConversationMarkerExclusions as b,
  ConversationPageCursor as d,
  ConversationFileSearchPlan as n,
  ConversationQueriesOptions as x,
  ConversationPageCursorV1 as z,
} from "./conversation-queries-types";

export type { ConversationMarkerExclusions } from "./conversation-queries-types";

import { CHAT_VISUAL_ITEM_TYPE_PREFIX as u } from "@openbot/contracts/chat-visual";
import { sortConversationMessages as A } from "@openbot/contracts/conversation-order";
import {
  type ConversationSearchPage as B,
  type ConversationMessage as c,
  type SentMessageStats as F,
  type ConversationPageAnchor as l,
  type ConversationSnapshot as m,
  type ConversationFileSearchPage as o,
  ROUTINE_QUIET_ANSWER_ITEM_TYPE as r,
  type ConversationPage as s,
} from "@openbot/contracts/ipc";
import { type DynamicRecord as h, isDynamicRecord as w } from "@openbot/contracts/runtime-values";
import { requireNative as j, nativeDocument as y } from "../native-request";
import { bridgeValue as t } from "../rust-backend";
import * as g from "./conversation-message-search";
import type { DatabaseCore as H } from "./database-core";
import * as a from "./database-rows";
import { prepareMutation as p } from "./mutation";
import { readSql as E, readQuery as e, orderedRead as f, coreRead as q } from "./read-query";
import { withTransaction as G } from "./sqlite-transaction";
import { LOWERCASE_FUNCTION as D, COLLAPSE_WHITESPACE_FUNCTION as v } from "./text-functions";

const { conversationQuery: request, queryOperations: operations } = g;
const X = () =>
  process.env.OPENBOT_READ_QUERY_DISABLED !== "1" && process.env.OPENBOT_CONVERSATION_QUERIES_DISABLED !== "1";
function ae<T>(op: string, cn: h): T {
  return j(y<T>("json", JSON.stringify(t({ op: `backendMediumLogic.${op}`, ...cn }))));
}
const L = (dH: h): c => a.decodeConversationMessageJson(a.requiredStringColumn(dH, "message_json"));
function bV(bW: readonly c[]): string[] {
  if (!X()) throw new Error(z0);
  return ae<string[]>("conversationReplyIds", { m: bW });
}
const Q = new FinalizationRegistry<number>((bX) => {
  try {
    t({ op: "conversationQueriesState.drop", instance: bX });
  } catch {
    return;
  }
});

type al = { hit: boolean; message?: c | null };
type M = {
  instance?: number;
  backfilled?: boolean;
  afterRowid?: number;
  threadId?: string;
  agentId?: string;
  revision?: number;
  message?: c | null;
};

function bq(op: string, co: M = {}) {
  const br = JSON.parse(JSON.stringify({ op: `conversationQueriesState.${op}`, ...co }));
  if (!w(br)) throw new Error(z0);
  return t(br);
}

function R(cV: ConversationQueries): number {
  const ak = bq("create");
  if (!w(ak) || typeof ak.instance !== "number") throw new Error(z0);
  Q.register(cV, ak.instance);
  return ak.instance;
}

export class ConversationQueries {
  #l = R(this);
  #a: H;
  constructor(cp: x) {
    this.#a = cp.core;
  }
  #h(op: string, cq: M = {}) {
    return bq(op, { instance: this.#l, ...cq });
  }
  #j() {
    return JSON.parse(JSON.stringify(this.#h("searchState")));
  }
  invalidateSearchState() {
    this.#h("invalidateSearchState");
  }
  #b() {
    const bs = this.#j();
    if (bs.loaded) return bs;
    const ck = e(this.#a.connection, "conversationQueries.ensureSearchStateLoaded").row();
    const av = ck ? a.requiredNumberColumn(ck, "backfilled") === 1 : false;
    const aw = ck ? a.requiredNumberColumn(ck, "after_rowid") : 0;
    this.#h("saveSearchState", { backfilled: av, afterRowid: aw });
    return { loaded: true, backfilled: av, afterRowid: aw };
  }
  #d(ax: boolean, ay: number) {
    p(this.#a.connection, "conversationQueries.upsertThreadMessageSearchState").run(ax ? 1 : 0, ay);
    this.#h("saveSearchState", { backfilled: ax, afterRowid: ay });
  }
  isMessageSearchReady(): boolean {
    const bx = this.#b();
    if (bx.backfilled) return true;
    const cr = this.#a.connection.prepare(E("conversationQueries.isMessageSearchReady")).get(bx.afterRowid);
    if (!cr) {
      this.#d(true, bx.afterRowid);
      return true;
    }
    return false;
  }
  backfillMessageSearchBatch(bG = 500): number {
    const aU = this.#b();
    if (aU.backfilled) return 0;
    const cl = Math.max(1, Math.floor(bG));
    return G(this.#a.connection, () => {
      const db = this.#a.connection;
      const by = e(db, "conversationQueries.backfillMessageSearchBatch").rows(aU.afterRowid, cl);
      if (by.length === 0) {
        this.#d(true, aU.afterRowid);
        return 0;
      }
      const aL = e(db, "conversationQueries.backfillMessageSearchBatchThreadMessageSearchMap").row();
      const bH = aL ? a.requiredNumberColumn(aL, "max_rowid") : 0;
      const bI = p(db, "conversationQueries.insertThreadMessageSearchMap");
      let an = 0;
      let aM = aU.afterRowid;
      for (const cF of by) {
        aM = a.requiredNumberColumn(cF, "message_rowid");
        an += Number(bI.run(a.requiredStringColumn(cF, "thread_id"), a.requiredStringColumn(cF, "message_id")).changes);
      }
      if (an > 0) p(db, "conversationQueries.insertThreadMessageSearch").run(bH);
      this.#d(by.length < cl, aM);
      return an;
    });
  }
  readConversation(bt: string, ao: string | null): m {
    if (!ao) return { agentId: bt, threadId: null, activeTurnId: null, revision: 0, messages: [] };
    return this.#i(bt, ao, () => e(this.#a.connection, "conversationQueries.readConversation").rows(ao));
  }
  readTurnConversation(cs: string, aW: string, cG: string): m {
    return this.#i(cs, aW, () => e(this.#a.connection, "conversationQueries.readTurnConversation").rows(aW, cG));
  }
  readLatestTurnId(bu: string[]): string | null {
    if (bu.length === 0) return null;
    const dj = e(this.#a.connection, "conversationQueries.readLatestTurnId").row(JSON.stringify(bu));
    return dj ? a.requiredStringColumn(dj, "turn_id") : null;
  }
  #i(bv: string, aX: string, bY: () => h[]) {
    const aY = a.decodeConversationThreadRow(this.#a.connection.prepare(E("conversationQueries.snapshot")).get(aX, bv));
    return {
      agentId: bv,
      threadId: aX,
      activeTurnId: aY?.active_turn_id ?? null,
      revision: aY?.last_event_sequence ?? 0,
      messages: aY ? A(bY().map(L)) : [],
    };
  }
  readTurnAssistantMessages(ct: string, cH: string): c[] {
    const dy = e(this.#a.connection, "conversationQueries.readTurnAssistantMessages").rows(cH, ct);
    return dy.map(L);
  }
  readActiveTurnId(cu: string, aZ: string | null): string | null {
    if (!aZ) return null;
    const dk = e(this.#a.connection, "conversationQueries.readActiveTurnId").row(aZ, cu);
    return dk ? a.optionalStringColumn(dk, "active_turn_id") : null;
  }
  readRunningTurnIds(): Map<string, string[]> {
    const cI = e(this.#a.connection, "conversationQueries.readRunningTurnIds").rows();
    if (X()) {
      const bJ = ae<[string, string[]][] | null>("conversationRunningTurns", { r: cI });
      if (bJ) return new Map(bJ);
    }
    const bz = new Map<string, string[]>();
    for (const dl of cI) {
      const ba = a.requiredStringColumn(dl, "thread_id");
      const cm = bz.get(ba) ?? [];
      cm.push(a.requiredStringColumn(dl, "turn_id"));
      bz.set(ba, cm);
    }
    return bz;
  }
  readSentMessageStats(): F {
    const dm = e(this.#a.connection, "conversationQueries.readSentMessageStats").row();
    if (!dm) return { firstSentAt: null, sentCount: 0 };
    return a.readColumns(dm, "columns.readSentMessageStats");
  }
  readConversationRevision(cv: string, bb: string | null): number {
    if (!bb) return 0;
    const dn = q(this.#a, "conversationQueries.readConversationRevision").row(bb, cv);
    return dn ? a.requiredNumberColumn(dn, "last_event_sequence") : 0;
  }
  threadMessageChangeSequence(bZ: string): number | null {
    const dp = q(this.#a, "conversationQueries.threadMessageChangeSequence").row(bZ);
    return dp ? a.optionalNumberColumn(dp, "sequence") : null;
  }
  readConversationRuntime(aD: string, V: string | null): { activeTurnId: string | null; latestMessage: c | null } {
    if (!V) return { activeTurnId: null, latestMessage: null };
    const bc = q(this.#a, "conversationQueries.readConversationRuntime").row(V, aD);
    if (!bc) {
      this.#h("latestReplyDelete", { threadId: V });
      return { activeTurnId: null, latestMessage: null };
    }
    const af = a.optionalStringColumn(bc, "active_turn_id");
    const bd = a.requiredNumberColumn(bc, "last_event_sequence");
    const bK = !this.#a.connection.isTransaction;
    if (bK) {
      const bL: al = JSON.parse(JSON.stringify(this.#h("latestReplyGet", { threadId: V, agentId: aD, revision: bd })));
      if (bL.hit) return { activeTurnId: af, latestMessage: bL.message ?? null };
    }
    const dq = e(this.#a.connection, "conversationQueries.readConversationRuntimeProjectionThreadMessages", u, r).row(
      V,
    );
    const az = dq ? a.optionalStringColumn(dq, "latest_message_json") : null;
    const ad = az ? a.decodeConversationMessageJson(az) : null;
    if (bK) this.#h("latestReplySet", { threadId: V, agentId: aD, revision: bd, message: ad });
    return { activeTurnId: af, latestMessage: ad };
  }
  readConversationMessages(cw: string, be: string | null, ab: readonly string[]): c[] {
    if (!be || ab.length === 0) return [];
    return e(this.#a.connection, "conversationQueries.readConversationMessages", a.placeholders(ab))
      .rows(be, ...ab, cw)
      .map(L);
  }
  readConversationMessagesOfItemType(cx: string, ca: string, cb: string): c[] {
    return e(this.#a.connection, "conversationQueries.readConversationMessagesOfItemType").rows(ca, cb, cx).map(L);
  }
  readTurnMessagesOfItemType(cy: string, cc: string, cJ: string, cd: string, cW: number): c[] {
    return q(this.#a, "conversationQueries.readTurnMessagesOfItemType").rows(cc, cJ, cd, cy, cW).map(L);
  }
  readConversationRecoveryMessages(cz: string, bf: string | null, ag: string | null): c[] {
    if (!bf) return [];
    const dz = q(this.#a, "conversationQueries.readConversationRecoveryMessages").rows(bf, cz, ag, ag);
    return dz.map(L);
  }
  readConversationPage(aE: string, P: string | null, cK: l = { type: "latest" }, aF = 50, aG: b = {}): s {
    const aN = {
      agentId: aE,
      threadId: P,
      activeTurnId: null,
      revision: 0,
      messages: [],
      references: {},
      pageInfo: { hasOlder: false, olderCursor: null },
    };
    if (!P) return aN;
    const cX = aO(aF);
    const bM = a.decodeConversationThreadRow(this.#a.statement(E("conversationQueries.snapshot")).get(P, aE));
    if (!bM) return aN;
    const cL = this.#f(P, cK, cX, aG);
    const bg = cL.map(L);
    const Y = bV(bg);
    const aA: Record<string, c> = {};
    if (Y.length > 0) {
      const aR = e(
        this.#a.connection,
        "conversationQueries.readConversationPage",
        a.placeholders(Y),
        conversationMarkerSqlFilter(aG),
      ).rows(P, ...Y);
      for (const dr of aR) aA[a.requiredStringColumn(dr, "message_id")] = L(dr);
    }
    const bA = cL[0];
    const cY = bA ? this.#c(P, J(bA), aG) : { count: 0, oldestAt: null };
    return ae<s>("conversationPageResult", {
      a: aE,
      t: P,
      h: bM ?? null,
      m: bg,
      r: aA,
      f: bA ?? null,
      o: cY,
    });
  }
  conversationCursorAt(ce: string, bN: string): string | null {
    const ds = this.#e(ce, bN);
    return ds ? ap(J(ds)) : null;
  }
  conversationCountBefore(bh: string, bO: string, cA: b = {}): number {
    const dt = this.#e(bh, bO);
    return dt ? this.#c(bh, J(dt), cA).count : 0;
  }
  conversationHasAfter(bi: string, bP: string, cB: b = {}): boolean {
    const du = this.#e(bi, bP);
    if (!du) return false;
    const dA = f(this.#a.connection, "conversationQueries.conversationHasAfter", conversationMarkerSqlFilter(cB)).row(
      bi,
      ...N(J(du)),
    );
    return dA !== null;
  }
  #e(cf: string, bQ: string) {
    return f(this.#a.connection, "conversationQueries.messageOrderRow").row(cf, bQ);
  }
  supportedConversationCursor(bj: string, Z: string | null, cC: b = {}): string | null {
    if (!Z) return null;
    const bk = f(this.#a, "conversationQueries.messageOrderRow").row(bj, Z);
    if (!bk) return null;
    const dv = f(this.#a, "conversationQueries.supportedConversationCursor", conversationMarkerSqlFilter(cC)).row(
      bj,
      ...N(J(bk)),
    );
    return dv ? a.requiredStringColumn(dv, "message_id") : null;
  }
  prepareMessageSearch(
    cZ: string,
    cD?: string,
    bR?: string,
    aH = 100,
    ah = false,
    aq: ReadonlySet<string> = new Set(),
  ): g.MessageSearchPlan | null {
    const ac = g.normalizeSearchQuery(cZ);
    if (!ac) return null;
    const da = aO(aH);
    const cM = bR ? g.decodeSearchCursor(bR) : 0;
    return {
      normalized: ac,
      agentId: cD || null,
      limit: da,
      offset: cM,
      includeSideThreads: ah,
      excludedAgentIds: [...aq],
      useIndex: g.searchTermCanUseIndex(ac) && this.isMessageSearchReady(),
    };
  }
  searchConversationMessages(
    dc: string,
    cE?: string,
    cN?: string,
    aI = 100,
    ai = false,
    ar: ReadonlySet<string> = new Set(),
  ): B {
    const cO = this.prepareMessageSearch(dc, cE, cN, aI, ai, ar);
    return cO ? g.runMessageSearch(this.#a.connection, cO) : g.emptySearchPage();
  }
  searchConversationFiles(dd: string, cP?: string, aJ = 50, at: ReadonlySet<string> = new Set()): o {
    const bl = prepareConversationFileSearch(dd, cP, aJ, at);
    const dB = a.databaseRows(this.#a.connection.prepare(bl.sql).all(...bl.parameters, bl.limit + 1, bl.offset));
    return decodeConversationFileSearchPage(dB, bl);
  }
  #f(bm: string, cQ: l, de: number, bB: b) {
    const bC = this.#g(bm, cQ, de, bB);
    if (bC.length === 0) return [];
    const dC = new Map(
      e(this.#a.connection, "conversationQueries.conversationPageRows", a.placeholders(bC))
        .rows(bm, ...bC.map((dI) => a.requiredStringColumn(dI, "message_id")))
        .map((dw) => [a.requiredStringColumn(dw, "message_id"), a.requiredStringColumn(dw, "message_json")]),
    );
    return bC.map((dx) => ({
      ...dx,
      message_json: dC.get(a.requiredStringColumn(dx, "message_id")),
    }));
  }
  #g(W: string, aB: l, aV: number, bD: b) {
    const O = conversationMarkerSqlFilter(bD);
    if (aB.type === "latest") {
      const dD = f(this.#a, "conversationQueries.conversationPageKeys", O).rows(W, K + 1);
      return P(dD, aV);
    }
    if (aB.type === "before") {
      const cR = this.#k(W, aB.cursor);
      const dE = f(this.#a, "conversationQueries.conversationPageKeysOrdered", O).rows(W, ...N(cR), K + 1);
      return P(dE, aV);
    }
    const aj = f(this.#a, "conversationQueries.conversationPageKeysOrdered2", O).row(W, aB.messageId);
    if (!aj) return [];
    const aP = N(J(aj));
    const aQ = f(this.#a, "conversationQueries.conversationPageKeysOrdered3", O).rows(W, ...aP, K + 1);
    const aS = a.requiredStringColumn(aj, "group_id");
    const bn = request<{ value: number }>("olderPageCap", {
      groupId: aS,
      newer: aQ,
      limit: aV,
      cap: K,
    }).value;
    const bS = f(this.#a, "conversationQueries.conversationPageKeysOrdered4", O).rows(W, ...aP, bn + 1);
    return P(bS, aV, { olderCap: bn, newer: aQ });
  }
  #k(cg: string, df: string) {
    const aC = aa(df);
    if (aC.version === 2) return aC;
    const dJ = f(this.#a, "conversationQueries.pageCursor").row(cg, aC.messageId);
    const bo = ae<d | { e: string }>("conversationPageCursor", {
      c: aC,
      r: dJ ?? null,
    });
    if ("e" in bo) throw new Error(bo.e);
    return bo;
  }
  #c(bp: string, cS: d, bE: b) {
    const aT = conversationMarkerSqlFilter(bE);
    const bT = f(this.#a, "conversationQueries.conversationRowsBefore", aT).row(bp, bp, ...N(cS));
    const bF = bT ? a.requiredNumberColumn(bT, "older_count") : null;
    const ch = bT ? a.optionalStringColumn(bT, "oldest_at") : null;
    return ae<{ count: number; oldestAt: string | null }>("conversationRowsBefore", {
      f: bT !== null,
      c: bF,
      o: ch,
    });
  }
}
export { ORDER_KEY_COLUMNS, ORDER_KEY_DESC, ORDERED_THREAD_MESSAGES } from "./read-query";

const K = 100;
const aO = operations.pageLimitNative;
const P = (older: readonly h[], limit: number, anchor?: { olderCap: number; newer: readonly h[] }) =>
  request<{ rows: h[] }>("pageRows", { older, limit, cap: K, anchor }).rows;
const J = (row: h) => request<{ cursor: d }>("rowCursor", { row }).cursor;
const N = (cursor: d) =>
  request<{ values: [string, number, string, number, string, number, string] }>("pageKeyValues", { cursor }).values;
export const prepareConversationFileSearch = (
  query: string,
  cursor?: string,
  requestedLimit = 50,
  excluded: ReadonlySet<string> = new Set(),
) =>
  request<n>("prepareConversationFileSearch", {
    query,
    cursor,
    requestedLimit,
    excludedAgentIds: [...excluded],
    sideThreadExclusion: g.SIDE_THREAD_EXCLUSION,
    lowercaseFunction: D,
    collapseFunction: v,
  });
export const decodeConversationFileSearchPage = (rows: readonly h[], { limit, offset }: n) =>
  request<o>("decodeConversationFileSearchPage", { rows, limit, offset });
export const conversationMarkerSqlFilter = (S: b): string =>
  ae<string>("conversationMarkerFilter", {
    a: S.excludeRoutineEvents === true,
    b: S.excludeRoutineRunEvents === true,
    c: S.excludeHostedSiteEvents === true,
    d: S.excludeRoutineQuietAnswers === true,
    e: S.excludeSettingLinks === true,
  });
const ap = operations.encodePageCursorNative;
const aa = (value: string) => request<{ cursor: d | z }>("decodeCursor", { value }).cursor;

const z0 = "Native operation is unavailable.";
