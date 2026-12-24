import type {
  SnapshotTarget as aF,
  HiddenSubtreeRule as cb,
  TargetRecord as cd,
} from "./browser-cdp-snapshot-types";

export type { SemanticMatch, SnapshotTarget, TargetCandidateText } from "./browser-cdp-snapshot-types";

import { INPUT_LIMITS as cH } from "@openbot/contracts/input-limits";
import type { BrowserSnapshot as bk, BrowserTarget as bM, BrowserElement as cI } from "@openbot/contracts/ipc";
import { isDynamicRecord as ce, type DynamicRecord as cJ } from "@openbot/contracts/runtime-values";
import { Effect as am } from "effect";
import { nativeInlineAdapter } from "./native-request";const bm = nativeInlineAdapter("browser-cdp-snapshot", "openbot_native_browser_cdp_snapshot_v1").required;
import {
  recordValue as aA,
  assertBeforeDeadline as aG,
  type SendCommand as ak,
  type CdpResult as aQ,
  automationContextId as bd,
  exceptionDescription as bN,
  stringValue as bs,
  frameIds as cL,
  isFrameGone as cM,
  isRecord as cN,
  skipGoneFrame as cO,
  frameAutomationContextId,
} from "./browser-cdp-values";
import { browserSync as aH, browserFailure as bt } from "./browser-effects";
import { snapshotReply as cQ } from "./browser-snapshot-native";
import { browserScript as an } from "./native-browser-script";
import type { NativeRecord as cV } from "./native-protocol-types";
import { bridgeValue as bu } from "./rust-backend";

const bn = am.all;
const be = am.catch;
const bP = am.ensuring;
const al = am.fnUntraced;
const aI = am.gen;
const bQ = am.orDie;
const a2 = am.succeed;
const aB = JSON.stringify;
const bv = JSON.parse;
const bR = Math.max;
function ae(bU: string, de: cJ = {}) {
  return bv(aB(bu({ op: `browserLogic.${bU}`, ...de })));
}

const bw = 200;
const bS = bw * 2;
const cX = 100_000;
const bT = 20_000;
export const MAX_SNAPSHOT_SCANNED_NODES = 10_000;
export const MAX_TARGET_CANDIDATES = 5;
const cY = 120;
const cZ = 200;
const c_ = 500;
const c$ = 2_000;
const c0 = 12;
const c2 = an("svgResourceTags");
const bx = (by: cb) => bm.skipHiddenSubtreesNative.from(by, MAX_SNAPSHOT_SCANNED_NODES, c2);
const ch = bx("strict");
export const ACTIONABLE_ROLES = new Set(an("snapshotRoles").split("\n"));
const c3 = new Set(an("snapshotStates").split("\n"));
const c4 = an("visibleText", 500);
export const collectBoundedSnapshot = al(function* (a: ak, a4: aF[], bA: number, bo: boolean, U?: number) {
  const bW = yield* cj(a, a4, bA, bo, false, U);
  if (!bo || bW.elements.length > 0 || bW.text) return { ...bW, fallback: false };
  return { ...(yield* cj(a, a4, bA, bo, true, U)), fallback: true };
});
const cj = al(function* (b: ak, a5: aF[], bB: number, bp: boolean, aJ: boolean, V?: number) {
  const co = new Map<string, cd>();
  const bC: cI[] = [];
  const cp: string[] = [];
  let cq = 0;
  let cr = false;
  let cs = a5.length > 1;
  let ct = true;
  let cu = false;
  const bX: Array<{ capture: aF; contextId?: number }> = [];
  let cv = c0;
  for (const m of a5) {
    bX.push({ capture: m });
    const aR = yield* c7(b, m.sessionId, cv).pipe(be(() => a2([])));
    cv -= aR.length;
    bX.push(...aR.map((E) => ({ capture: m, contextId: E })));
  }
  for (const { capture: n, contextId: F } of bX) {
    yield* aH(() => aG(V));
    if (bp) {
      const dh = bR(0, bT - cq);
      const aS = yield* c8(b, n.sessionId, dh, aJ, F).pipe(be(() => a2(null)));
      if (aS) {
        if (aS.t) {
          cp.push(aS.t);
          cq += aS.t.length;
        }
        cu ||= aS.d;
        cr ||= aS.v;
        cs ||= aS.f;
        if (!n.sessionId && F === undefined) ct = aS.r;
      }
    }
    const bD = bw - bC.length;
    if (bD <= 0) continue;
    const dg =
      (n.sessionId || F !== undefined) && V === undefined
        ? yield* cm(b, n, bD, aJ, undefined, F).pipe(be(() => a2([])))
        : yield* cm(b, n, bD, aJ, V, F);
    const cx = ae("r", {
      r: bB,
      c: n,
      l: dg,
      n: bD,
      d: aJ,
      o: F !== undefined,
      f: da(n.url),
      s: [...c3],
      m: c$,
    });
    bC.push(...cx.e);
    for (const [di, dj] of cx.t) co.set(di, dj);
  }
  const cw = ae("u", {
    p: cp,
    d: cu,
    x: bT,
    y: bw,
    l: bC.length,
  });
  const bY = cw.t.slice(0, bT);
  return {
    targets: co,
    elements: bC,
    text: bY,
    truncated: cw.d,
    hasVisualSurface: cr,
    hasFrame: cs,
    hasRoot: ct,
  };
});
function c6(aT: aQ, u: number): string[] {
  return ae("m", { t: aT, l: u });
}
const c7 = al(function* (c: ak, N: string | undefined, v: number) {
  if (v <= 0) return [];
  const aU = aA((yield* c("Page.getFrameTree", {}, N)).frameTree);
  const cy: number[] = [];
  for (const bE of aU ? c6(aU, v) : []) {
    const G = yield* frameAutomationContextId(c, bE, N).pipe(be(() => a2(undefined)));
    if (G !== undefined) cy.push(G);
  }
  return cy;
});
const c8 = al(function* (d: ak, O: string | undefined, dk: number, aK: boolean, bZ?: number) {
  const H = bZ ?? (yield* bd(d, O));
  const ao = yield* d(
    "Runtime.evaluate",
    {
      expression: an("pageSummary", MAX_SNAPSHOT_SCANNED_NODES, dk, bx(aK ? "drawn" : "strict")),
      contextId: H,
      returnByValue: true,
    },
    O,
  );
  return ae("o", { r: ao });
});
export const collectFocus = al(function* (e: ak, P?: string) {
  const I = yield* bd(e, P);
  const ap = yield* e("Runtime.evaluate", { expression: an("focusedNode"), contextId: I, returnByValue: true }, P);
  return ae("p", { r: ap });
});
export const pageContainsText = al(function* (f: ak, a6: aF[], b_: string, W: number) {
  for (const o of a6) {
    yield* aH(() => aG(W));
    const dl = bR(1, W - Date.now());
    const J = yield* bd(f, o.sessionId).pipe(cO(o.sessionId, undefined));
    if (J === undefined) continue;
    const aq = yield* f(
      "Runtime.evaluate",
      {
        expression: an("findText", aB(b_), dl, MAX_SNAPSHOT_SCANNED_NODES, cX, ch),
        contextId: J,
        returnByValue: true,
      },
      o.sessionId,
    ).pipe(be(() => a2(null)));
    yield* aH(() => aG(W));
    const _ = aA(aA(aq?.result)?.value);
    if (_?.expired === true) return yield* bt(new Error("Browser wait condition timed out."));
    if (_?.matched === true) return true;
  }
  return false;
});
export const cssObjectMatch = al(function* (g: ak, dm: string, Q?: string, w = MAX_TARGET_CANDIDATES) {
  const K = yield* bd(g, Q);
  const aV = yield* g(
    "Runtime.evaluate",
    {
      expression: an("selectorMatches", aB(dm), w, MAX_SNAPSHOT_SCANNED_NODES),
      contextId: K,
      returnByValue: false,
    },
    Q,
  );
  const aW = aA(aV.exceptionDetails);
  if (aW) return yield* bt(new Error(bN(aW)));
  return yield* cl(g, bs(aA(aV.result)?.objectId), Q, w);
});
function ck(ar: unknown, x: number): string[] {
  return Array.isArray(ar) ? ae("n", { r: ar, l: x }) : [];
}
const cl = al(function* (h: ak, a7: string, R: string | undefined, y = MAX_TARGET_CANDIDATES) {
  if (!a7) return [];
  return yield* aI(function* () {
    const b$ = yield* h("Runtime.getProperties", { objectId: a7, ownProperties: true }, R);
    return ck(b$.result, y);
  }).pipe(
    bP(
      aI(function* () {
        yield* h("Runtime.releaseObject", { objectId: a7 }, R).pipe(am.ignore);
      }).pipe(bQ),
    ),
  );
});
export const semanticAxMatches = al(function* (
  i: ak,
  q: aF,
  a9: Extract<bM, { kind: "role" | "text" }>,
  bG: boolean,
  X?: number,
  A = MAX_TARGET_CANDIDATES,
) {
  yield* aH(() => aG(X));
  yield* i("Accessibility.enable", {}, q.sessionId);
  const dn = yield* i("Page.getFrameTree", {}, q.sessionId);
  const ba = cL(dn);
  const aY: aQ[][] = [];
  for (const bH of ba) {
    const aZ = yield* i("Accessibility.getFullAXTree", { frameId: bH }, q.sessionId).pipe(
      am.catchIf(
        (dp) => bH !== ba[0] && cM(dp),
        () => a2({ nodes: [] }),
      ),
    );
    yield* aH(() => aG(X));
    aY.push(Array.isArray(aZ.nodes) ? aZ.nodes.filter(cN) : []);
  }
  return cQ("snapshotMatches", "semanticAxMatches", {
    frames: aY,
    sessionId: q.sessionId,
    targetId: q.targetId,
    target: a9,
    allowNonActionableRole: bG,
    limit: A,
    actionableRoles: [...ACTIONABLE_ROLES],
  });
});
export const visibleTextObjectMatches = al(function* (
  j: ak,
  r: aF,
  bb: Extract<bM, { kind: "text" }>,
  Y?: number,
  B = MAX_TARGET_CANDIDATES,
  cz = false,
) {
  yield* aH(() => aG(Y));
  const L = yield* bd(j, r.sessionId);
  const dq = cz ? bS : B;
  const a_ = yield* j(
    "Runtime.evaluate",
    {
      expression: an(
        "textMatches",
        aB([...ACTIONABLE_ROLES]),
        aB(bb.text.trim().toLocaleLowerCase()),
        bb.exact === true,
        cz,
        dq,
        MAX_SNAPSHOT_SCANNED_NODES,
        ch,
        B,
      ),
      contextId: L,
      returnByValue: false,
    },
    r.sessionId,
  );
  const a$ = aA(a_.exceptionDetails);
  if (a$) return yield* bt(new Error(bN(a$)));
  return yield* cl(j, bs(aA(a_.result)?.objectId), r.sessionId, B);
});
export const describeTargetCandidates = al(function* (k: ak, S: string | undefined, dr: number[]) {
  const ds = yield* bd(k, S);
  const aL: string[] = [];
  return yield* aI(function* () {
    for (const dv of dr) {
      const b0 = yield* k("DOM.resolveNode", { backendNodeId: dv, executionContextId: ds }, S).pipe(
        be(() => a2<aQ>({})),
      );
      aL.push(bs(aA(b0.object)?.objectId));
    }
    const cA = aL.filter(Boolean);
    const [cB] = cA;
    if (!cB) return [];
    const at = yield* k(
      "Runtime.callFunctionOn",
      {
        objectId: cB,
        functionDeclaration: an("describeCandidates", c_, cZ, cY),
        arguments: cA.map((au) => ({ objectId: au })),
        returnByValue: true,
      },
      S,
    );
    const dt = ae("q", { r: at });
    let du = 0;
    return aL.map((av) => (av ? dt[du++] : undefined));
  }).pipe(
    bP(
      aI(function* () {
        yield* bn(
          aL.filter(Boolean).map((aw) => am.exit(k("Runtime.releaseObject", { objectId: aw }, S))),
          { concurrency: "unbounded" },
        );
      }).pipe(bQ),
    ),
  );
});
const cm = al(function* (l: ak, s: aF, C: number, aM: boolean, Z?: number, b1?: number) {
  yield* aH(() => aG(Z));
  yield* bn([l("DOM.enable", {}, s.sessionId), l("Accessibility.enable", {}, s.sessionId)], {
    concurrency: "unbounded",
  });
  yield* aH(() => aG(Z));
  const M = b1 ?? (yield* bd(l, s.sessionId));
  const bq: Array<cV<"CollectActionableNodesEffectResults", [aQ]>> = [];
  const cC = bw;
  const a0 = yield* l(
    "Runtime.evaluate",
    {
      expression: c9(bS, aM ? "drawn-usable" : "strict"),
      contextId: M,
      returnByValue: false,
    },
    s.sessionId,
  );
  const a1 = aA(a0.exceptionDetails);
  if (a1) return yield* bt(new Error(bN(a1)));
  const bc = bs(aA(a0.result)?.objectId);
  if (!bc) return bq;
  const aN: string[] = [];
  yield* aI(function* () {
    const b2 = yield* l("Runtime.getProperties", { objectId: bc, ownProperties: true }, s.sessionId);
    aN.push(...ck(b2.result, bS));
    for (let bI = 0; bI < aN.length && bq.length < C; bI += cC) {
      const dw = aN.slice(bI, bI + cC);
      const b3: Array<{ backendNodeId: number; node: aQ; ax: aQ | undefined; visibleText: string } | null> = yield* bn(
        dw.map((ay) =>
          aI(function* () {
            const [dz, dA, dB] = yield* bn(
              [
                l("DOM.describeNode", { objectId: ay, depth: 0 }, s.sessionId),
                l("Accessibility.getPartialAXTree", { objectId: ay, fetchRelatives: false }, s.sessionId),
                l(
                  "Runtime.callFunctionOn",
                  { objectId: ay, functionDeclaration: c4, returnByValue: true },
                  s.sessionId,
                ),
              ],

              { concurrency: "unbounded" },
            );
            return ae("s", {
              d: dz,
              p: dA,
              v: dB,
              w: aM,
            });
          }),
        ),
        { concurrency: "unbounded" },
      );
      const b4 = b3.flatMap((bg) => (bg === null ? [] : [bg]));
      const dx = cQ("snapshotIdentity", "controlIdentity", { items: b4 });
      const dy = ae("t", {
        p: b4,
        i: dx,
        r: [...ACTIONABLE_ROLES],
        n: C - bq.length,
      });
      bq.push(...dy);
      yield* aH(() => aG(Z));
    }
  }).pipe(
    bP(
      aI(function* () {
        yield* bn(
          [
            ...aN.map((az) => l("Runtime.releaseObject", { objectId: az }, s.sessionId)),
            l("Runtime.releaseObject", { objectId: bc }, s.sessionId),
          ].map((b5) => am.exit(b5)),
          { concurrency: "unbounded" },
        );
      }).pipe(bQ),
    ),
  );
  return bq;
});
function c9(D: number, bJ: cb): string {
  return bm.actionableNodesNative.from(D, MAX_SNAPSHOT_SCANNED_NODES, [...ACTIONABLE_ROLES], bx(bJ));
}
function da($: string | undefined): string {
  if (!$) return "";
  try {
    const br = new URL($);
    br.username = "";
    br.password = "";
    br.search = "";
    br.hash = "";
    const dC = br.toString();
    return bm.redactedSliceNative(dC, cH.browserUrl);
  } catch {
    return "";
  }
}
export function boundSerializedSnapshot(snapshot: bk): bk {
  const reply = cQ("snapshotBound", "bound", { snapshot });
  if ("error" in reply) throw new Error(reply.error);
  return Object.assign(snapshot, reply.snapshot);
}

const dc = new FinalizationRegistry<number>((dG) => {
  try {
    bu({ op: "cardScrubState.drop", instance: dG });
  } catch {
    return;
  }
});

function dd(dH: CardValueScrub) {
  const bL = bu({ op: "cardScrubState.create" });
  if (!ce(bL) || typeof bL.instance !== "number") throw new Error("Native operation is unavailable.");
  dc.register(dH, bL.instance);
  return bL.instance;
}

export class CardValueScrub {
  readonly #a = dd(this);
  #call(op: string, fields = {}) {
    return bv(aB(bu({ op: `cardScrubState.${op}`, instance: this.#a, ...fields })));
  }
  #scrub(op: "x" | "y", fields: object) {
    const { numbers: n, documentValues: d } = this.#call("spec");
    return ae(op, { ...fields, n, d });
  }
  add(number: string, securityCode: string): void {
    this.#call("addCard", { number, securityCode });
  }
  addDocumentSecret(secret: string, shown: boolean): void {
    this.#call("addDocumentSecret", { forms: ae("G", { s: secret }), shown });
  }
  endDocument(): void {
    this.#call("endDocument");
  }
  get documentSecretShown(): boolean {
    return this.#call("documentSecretShown");
  }
  get active(): boolean {
    return this.#call("active");
  }
  text(t: string): string {
    return this.active ? this.#scrub("x", { t }) : t;
  }
  reveals(text: string): boolean {
    return this.text(text) !== text;
  }
  snapshot(v: bk): bk {
    return this.active ? boundSerializedSnapshot(this.#scrub("y", { v })) : v;
  }
  textAsync(texts: readonly string[]): am.Effect<string[], never> {
    return am.sync(() => texts.map((text) => this.text(text)));
  }
  snapshotAsync(snapshot: bk): am.Effect<bk, never> {
    return am.sync(() => this.snapshot(snapshot));
  }
}
