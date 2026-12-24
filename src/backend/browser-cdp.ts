import { randomUUID as n6 } from "node:crypto";
import { stat as n7 } from "node:fs/promises";
import type {
  BrowserTarget as e5,
  BrowserEnvironment as jM,
  BrowserLocation as mg,
  BrowserSnapshot as n8,
} from "@openbot/contracts/ipc";
import { type DynamicRecord as f$, isDynamicRecord as g2, isString as hg } from "@openbot/contracts/runtime-values";
import { BROWSER_VIEW_MAX_CLIPBOARD_TEXT as n9 } from "@openbot/contracts/team-protocol/browser-view-v1";
import { sourceText as k2 } from "@openbot/i18n/source";
import { redactText as mh } from "@openbot/logging";
import { Effect as c2, Deferred as k3, Option as k4, Exit as mi, Fiber as mj, Scope as mk } from "effect";
import type { WebContents as jN } from "electron";
import {
  type BrowserCardField as kq,
  BROWSER_CARD_FIELDS as oa,
  type BrowserCardFieldDescription as ob,
  type BrowserCardTargets as oc,
  CARD_FIELD_CHECK_FUNCTION as od,
  CARD_FIELD_DESCRIPTION_FUNCTION as oe,
  CARD_FIELD_FINGERPRINT_FUNCTION as og,
  CARD_FIELD_SELECT_FUNCTION as oh,
  CARD_SELECT_OPTION_FUNCTION as oi,
  LOADED_FROM_NETWORK as ol,
} from "./browser-card-fill";
import {
  dispatchShortcut as hu,
  dispatchMouseClick as k5,
  dispatchTextKey as ml,
  dispatchKeyedText as on,
  dispatchPointerMove as oo,
  dispatchText as oq,
  modifierMask as or,
  textKeyParams as oS,
  viewportEvent as mm,
} from "./browser-cdp-input";
import {
  cssObjectMatch as c4,
  visibleTextObjectMatches as c5,
  semanticAxMatches as c6,
  describeTargetCandidates as c7,
  MAX_TARGET_CANDIDATES as k6,
  type SemanticMatch as k7,
  type SnapshotTarget as k8,
  boundSerializedSnapshot as oP,
  CardValueScrub as mn,
  collectFocus as mo,
  collectBoundedSnapshot as os,
  pageContainsText as ot,
  type TargetCandidateText as ou,
} from "./browser-cdp-snapshot";
import type {
  ActionDispatch as hh,
  BrowserDialogOwner as jk,
  BrowserScreencastFrame as k9,
  BrowserDialog as kr,
  BrowserScreencastOptions as mp,
  BrowserUploadAssignment as mq,
  BrowserViewportInput as mr,
  DialogWatch as ms,
  SnapshotContext as mt,
  DomQuietMode as ov,
  DomWatch as ow,
} from "./browser-cdp-types";
import {
  type SendCommand as d5,
  assertBeforeDeadline as fa,
  recordValue as gT,
  automationContextId as gz,
  stringValue as jl,
  skipGoneFrame as jO,
  clamp as ks,
  frameIds as mu,
  numberValue as mv,
  isRecord as oA,
  isSessionGone as oB,
  type CdpResult as ox,
  frameAutomationContextId as oy,
  isFiniteNumber as oz,
} from "./browser-cdp-values";
import { cdpReply as hv } from "./browser-cdp-values-native";
import { detectChallenge as oC } from "./browser-challenge";
import {
  browserSync as c3,
  browserFailure as jm,
  type BrowserOperationError as jP,
  browserCall as kt,
  secureInputFailure as oD,
} from "./browser-effects";
import {
  fillFieldsFailure as f7,
  type BrowserFillFieldsProgress as oE,
  type BrowserPreparedField as oF,
  FILL_FIELD_STATE_FUNCTION as oG,
  fillPreparedFields as oH,
} from "./browser-fill-fields";
import { describeBrowserTarget as la, waitForLoading as mw, stopLoadingAndWait as oI } from "./browser-navigation";
import { BrowserPageRequests as mx } from "./browser-page-requests";
import { guardedPress as oJ } from "./browser-press-guard";
import { createFramePacer as oK } from "./browser-screencast-pacing";
import {
  SETTLE_RESERVE_MS as my,
  probeSettle as oL,
  SETTLE_BUSY_WAIT_MS as oM,
  waitForSettle as oN,
} from "./browser-settle";
import { snapshotReply as oQ } from "./browser-snapshot-native";
import { CLICK_READ_TIMEOUT_MS as oT, readClickTarget as oU } from "./browser-user-click";
import { BROWSER_VALUE_TOO_LARGE as oV } from "./model-text-limit";
import { browserScript as fr } from "./native-browser-script";
import type { NativeRecord as mz } from "./native-protocol-types";
import { nativeDocument as z0, requireNative as z1 } from "./native-request";
import { bridgeValue as ku, type BridgeValue as lb } from "./rust-backend";
import type { VaultCardSecret as oW } from "./vault-items";
import { wholeTextSlice } from "./whole-text-slice";

const hi = c2.all;
const dP = c2.catch;
const fs = c2.ensuring;
const jQ = c2.exit;
const iJ = c2.fail;
const cp = c2.fnUntraced;
const fG = c2.gen;
const eq = c2.ignore;
const hS = c2.orDie;
const kv = c2.sleep;
const eD = c2.succeed;
const g3 = c2.sync;
const lc = c2.tapError;
const ld = c2.timeoutOrElse;
const hj = c2.void;
const iK = k3.await;
const hk = k3.doneUnsafe;
const h7 = k3.makeUnsafe;
const iL = JSON.stringify;
const le = JSON.parse;
const jn = Math.min;
const lf = Math.max;
const kw = Number.POSITIVE_INFINITY;
const eW = () => Date.now();
const z2 = <T>(a: string, b: f$ = {}): T => z1(z0<T>("json", iL(ku({ op: `browserHostLogic.${a}`, ...b }))));
type z3 = { m: string; p: f$ };

export type { BrowserDialog, BrowserDialogOwner, BrowserPageStatus, BrowserScreencastFrame, BrowserUploadAssignment, BrowserViewportInput, SnapshotReadResult } from "./browser-cdp-types";

export const SNAPSHOT_NAVIGATED_MESSAGE = "Page navigated during the browser snapshot. Take a fresh snapshot.";
const mA = 10_000;
const kx = 30_000;
const oX = 50;
const oY = 2_000;
const oZ = 100;
const mB = 64 * 1024;
const o_ = 12;
const o$ = 100;
const o0 = 800;
const o1 = 25;
const o2 = 5_000;
const mC = 8;
const o3 = 3;
const mD = fr("countTypedKeys");
const o4 = fr("typedKeyArrived");
const o5 = fr("saveTypedText");
const o6 = 1000;
const o7 = 50;
const o8 = fr("pasteText", o7, o6);
const o9 = fr("holdsFocus");
const ky = fr("focusedSelection");
const pa = fr("focusedFrame", ky);
const pb = fr("selectionText", ky);
const pc = fr("cutSelection", ky);
const pd = fr("pasteEvent", ky);
const mE = 500;
const pe = fr("pageCopy", n9);
const mF = 2_000;
const jR = "-cancel-dialogs";
const pf = "-run-dialog";

const pg = new FinalizationRegistry<number>((pu) => {
  try {
    ku({ op: "browserCdpFlow.drop", instance: pu });
  } catch {
    return;
  }
});

function ph(gA: BrowserCdpEngine) {
  const dh = ku({ op: "browserCdpFlow.create" });
  if (!g2(dh) || typeof dh.instance !== "number") {
    throw new Error("Native operation is unavailable.");
  }
  pg.register(gA, dh.instance, gA);
  return dh.instance;
}

function hl(fw: string, d6: f$ = {}) {
  return ku({ op: `browserCdpFlow.${fw}`, ...d6 });
}

function jo(fx: string, d7: f$ = {}) {
  const cJ = hl(fx, d7);
  if (!g2(cJ)) {
    throw new Error("Native operation is unavailable.");
  }
  return cJ;
}

function gj(fy: string, d8: f$ = {}) {
  const cK = hl(fy, d8);
  if (!hg(cK)) {
    throw new Error("Native operation is unavailable.");
  }
  return cK;
}

function iM(fz: string, d9: f$ = {}) {
  const cL = hl(fz, d9);
  if (typeof cL !== "number") {
    throw new Error("Native operation is unavailable.");
  }
  return cL;
}

function hT(fA: string, ea: f$ = {}) {
  return hl(fA, ea) === true;
}

function fH(fJ: string, eb: f$ = {}) {
  return gj("message", { key: fJ, ...eb });
}

function f0(jT: string, ec: f$ = {}) {
  return gj("script", { name: jT, ...ec });
}

function fI(fB: string, ed: f$ = {}) {
  return le(iL(ku({ op: `browserLogic.${fB}`, ...ed })));
}

function eV(fC: string, ee: f$ = {}) {
  return le(iL(jo(fC, ee)));
}

function cr(fK: string, ef: f$ = {}): jP {
  return jm(new Error(fH(fK, ef)));
}

function eE(hw: string): jP {
  return jm(new Error(hw));
}

function jS(cM: unknown) {
  return fI("a", { v: cM });
}

function mG(cN: unknown) {
  return fI("b", { v: cN }) ?? undefined;
}

function pi(cO: unknown) {
  return fI("c", { v: cO });
}

function mH(cP: lb) {
  return fI("d", { v: cP }) ?? undefined;
}

function pj(cQ: lb) {
  return fI("e", { v: cQ });
}

function mI(cR: unknown) {
  return fI("f", { v: cR }) ?? undefined;
}

function pk(cS: lb, pw: jM["viewport"]) {
  return fI("g", { v: cS, f: pw });
}

function pm(cU: unknown) {
  return fI("i", { v: cU });
}

const mJ = cp(function* (a: d5, an: string | undefined, bb: number | undefined, px = false) {
  const { ms: mM, expression: kA } = eV("frameWaitPlan", {
    now: eW(),
    deadline: bb ?? null,
    settleReserveMs: my,
    newPage: px,
  });
  if (mM <= 0 || !kA) return;
  yield* fG(function* () {
    const cs = yield* gz(a, an);
    yield* a("Runtime.evaluate", { expression: kA, contextId: cs, awaitPromise: true }, an);
  }).pipe(ld({ duration: mM, orElse: () => hj }), eq);
});

const pn = (b: d5, kB: (text: string) => void) =>
  c2.forever(
    b("Runtime.evaluate", { expression: pe, awaitPromise: true, returnByValue: true }).pipe(
      c2.flatMap((mN) => {
        const dQ = mN.exceptionDetails === undefined ? gT(mN.result)?.value : undefined;
        if (!hg(dQ)) return kv(mE);
        return g3(() => kB(dQ));
      }),
      dP(() => kv(mE)),
    ),
  );

export class BrowserCdpEngine {
  readonly #a: jN;
  readonly #D: number;
  #v: jM | null = null;
  #j: mg | null = null;
  #q = false;
  #f = 0;
  #h = 0;
  #U = -1;
  #V = 0;
  #W = -1;
  #X = -1;
  readonly #g: mn;
  readonly #E: mx;
  #w = false;
  #k = false;
  #x: NodeJS.Immediate | undefined;
  #M = false;
  #F = false;
  #l = false;
  #r = false;
  readonly #Y = mk.makeUnsafe();
  #o = 0;
  readonly #i = new Set<ms>();
  #e: (kr & { owner: jk | undefined }) | undefined;
  #N = h7<void>();
  readonly #O = new Set<() => void>();
  #P = 0;
  #Q = false;
  #G = false;
  #R = false;
  #S = false;
  #H: ((message: string) => boolean) | undefined;
  #I = Number.NEGATIVE_INFINITY;
  #y: string | undefined;

  #d(fD: string, eg: f$ = {}) {
    return hl(fD, { instance: this.#D, ...eg });
  }

  #Z(fE: string, eh: f$ = {}) {
    return jo(fE, { instance: this.#D, ...eh });
  }

  #J(fF: string, ei: f$ = {}) {
    return hT(fF, { instance: this.#D, ...ei });
  }

  readonly prepareSecret = cp(function* (
    this: BrowserCdpEngine,
    iN: e5[],
    lh: "on_input" | "enter" | "click",
    kC: e5 | undefined,
    py: boolean,
  ): c2.fn.Return<
    {
      enter: (values: readonly string[], vault: boolean, onSubmitSent: () => void) => c2.Effect<void, jP>;
      clear: (secrets: readonly string[], keepPassword: boolean) => c2.Effect<boolean, jP>;
      hide: (secret: string, shown: boolean) => void;
      kinds: Array<{ password: boolean; oneTimeCode: boolean }>;
      hiddenPasswordFill: boolean;
      keepsPassword: boolean;
      servedByWorker: boolean;
      origin: string;
    },
    jP
  > {
    const gk = this.#h;
    const { fields: pz, function: gB } = eV("fingerprintPlan");
    const ep = yield* this.#c((c) =>
      fG({ self: this }, function* () {
        const jU = jS(hl("secretLabels", { targetsLength: iN.length, hasSubmit: Boolean(kC) }));
        const mQ = [];
        for (const [eF, bQ] of [...iN, ...(kC ? [kC] : [])].entries()) {
          mQ.push(
            yield* this.#m(c, bQ, eW() + 10_000).pipe(
              c2.mapError((fb) =>
                eE(
                  fH("targetPrefix", {
                    label: jU[eF] ?? "",
                    reason: fb.cause instanceof Error ? fb.cause.message : String(fb.cause),
                  }),
                ),
              ),
            ),
          );
        }
        const jV: Array<{ backendNodeId: number; sessionId: string | undefined; contextId: number }> = [];
        let li = "";
        for (const [eG, bD] of mQ.entries()) {
          const dL = eG < iN.length;
          const ct = yield* this.#K(c, bD.backendNodeId, bD.sessionId).pipe(dP(() => eD(undefined)));
          const kD =
            ct === undefined
              ? false
              : yield* this.#b(c, bD.backendNodeId, f0("authFieldValid"), [dL], bD.sessionId, ct);
          const lj = jV[0];
          const kE = eV("secretFieldDecision", {
            label: jU[eG] ?? "",
            input: dL,
            hasContext: ct !== undefined,
            valid: hg(kD) ? kD : null,
            first: lj ? { sessionId: lj.sessionId ?? null, contextId: lj.contextId } : null,
            nodeSessionId: bD.sessionId ?? null,
            nodeContextId: ct ?? null,
            fieldOrigin: li,
          });
          if (kE.ok !== true || ct === undefined || kE.origin === undefined) {
            return yield* eE(kE.error ?? fH("authPageChanged"));
          }
          li = kE.origin;
          jV.push({ backendNodeId: bD.backendNodeId, sessionId: bD.sessionId, contextId: ct });
        }
        const h8 = jV.slice(0, iN.length);
        const hx = kC ? jV[iN.length] : undefined;
        const mR = hl("secretDistinct", { ids: h8.map((bE) => bE.backendNodeId) });
        if (hg(mR)) {
          return yield* eE(mR);
        }
        const mS: string[] = [];
        for (const [eH, bF] of jV.entries()) {
          const cV = yield* this.#b(c, bF.backendNodeId, gB, [], bF.sessionId, bF.contextId);
          if (!hg(cV)) {
            return yield* cr("authFieldNotAvailable", { label: jU[eH] ?? "" });
          }
          mS.push(cV);
        }
        const mT: unknown[] = [];
        for (const bG of h8) {
          mT.push(yield* this.#b(c, bG.backendNodeId, fr("fieldDescription", ol), [], bG.sessionId, bG.contextId));
        }
        const { k: mU, h: mV, t: pE, w: mW } = fI("I", { r: mT });
        const mX = h8[0];
        const gU = py && mX && !mU[0]?.password ? yield* this.#ap(c, mX) : undefined;
        const mY = gU ? yield* this.#b(c, gU.backendNodeId, gB, [], gU.sessionId, gU.contextId) : undefined;
        if (lh === "enter" && mV.at(-1)) {
          return yield* cr("authHiddenEnter");
        }
        return {
          inputs: h8,
          button: hx,
          fingerprints: mS,
          kinds: mU,
          hiddenPasswords: mV,
          typedPasswords: pE,
          companion: gU && hg(mY) ? { ...gU, fingerprint: mY } : undefined,
          servedByWorker: mW,
          origin: li,
        };
      }),
    );
    if (gk !== this.#h) return yield* cr("authPageChanged");
    const mO = (d: d5, bH: { backendNodeId: number; sessionId: string | undefined; contextId: number }, dR: string) =>
      this.#b(d, bH.backendNodeId, fr("fillValue"), [ep.origin, dR], bH.sessionId, bH.contextId);
    const pA = (h9: readonly string[], mZ: boolean, m_: () => void) =>
      fG({ self: this }, function* () {
        yield* this.#c((e) =>
          fG({ self: this }, function* () {
            if (gk !== this.#h) return yield* cr("authPageChanged");
            for (const [eI, bI] of [...ep.inputs, ...(ep.button ? [ep.button] : [])].entries()) {
              if ((yield* this.#b(e, bI.backendNodeId, gB, [], bI.sessionId, bI.contextId)) !== ep.fingerprints[eI]) {
                return yield* cr("authTargetChanged");
              }
              const kF = yield* this.#b(
                e,
                bI.backendNodeId,
                f0("authTargetValid"),
                [ep.origin, ep.inputs.includes(bI)],
                bI.sessionId,
                bI.contextId,
              );
              if (kF !== true) return yield* cr("authTargetChanged");
            }
            const cc = fI("U", { n: ep, v: h9, u: mZ, m: lh });
            const { companion: gV } = ep;
            if (mZ && gV) {
              if ((yield* this.#b(e, gV.backendNodeId, gB, [], gV.sessionId, gV.contextId)) !== gV.fingerprint) {
                return yield* cr("authTargetChanged");
              }
              const dS = cc.c;
              if (dS === null || h9.length !== 1) return yield* cr("authTargetChanged");
              yield* mO(e, gV, dS);
            }
            for (const [eJ, m$, dT] of cc.a) {
              const bJ = ep.inputs[eJ];
              if (!bJ) return yield* cr("authTargetChanged");
              if (gk !== this.#h) return yield* cr("authPageChanged");
              if (m$ === 0) {
                if (dT === null) return yield* cr("authTargetChanged");
                yield* mO(e, bJ, dT);
                continue;
              }
              const m0 = m$ === 2;
              yield* e("DOM.focus", { backendNodeId: bJ.backendNodeId }, bJ.sessionId);
              yield* this.#b(
                e,
                bJ.backendNodeId,
                f0("authFocusSelect", { countTypedKeys: mD }),
                [ep.origin, m0],
                bJ.sessionId,
                bJ.contextId,
              );
              if (gk !== this.#h) return yield* cr("authPageChanged");
              if (dT === null) return yield* cr("authTargetChanged");
              if (!m0) {
                yield* e("Input.insertText", { text: dT }, bJ.sessionId);
                continue;
              }
              const ia = yield* this.#_(e, bJ.backendNodeId, bJ.sessionId);
              const m1 = fG({ self: this }, function* () {
                if (gk !== this.#h) return yield* cr("authPageChanged");
                yield* this.#$(e, ia, fH("authTargetChanged"));
              });
              yield* m1;
              yield* fG({ self: this }, function* () {
                yield* on(e, dT, bJ.sessionId, {
                  ...this.#aa(e, bJ.backendNodeId, 1, bJ.sessionId, bJ.contextId),
                  beforeNext: () => m1,
                });
                const iO = yield* this.#b(e, bJ.backendNodeId, f0("authKeptValue"), [dT], bJ.sessionId, bJ.contextId);
                if (iO !== true) return yield* cr("authFieldNotKept");
              }).pipe(
                lc(() => this.#b(e, bJ.backendNodeId, f0("authResetValue"), [], bJ.sessionId, bJ.contextId).pipe(eq)),
              );
            }
            if (lh === "on_input" || gk !== this.#h) return;
            const { button: hy } = ep;
            if (cc.s === 1 && hy) {
              yield* this.#b(
                e,
                hy.backendNodeId,
                fr("clickButton", pz),
                [ep.origin, ep.fingerprints.at(-1)],
                hy.sessionId,
                hy.contextId,
              );
              const { sessionId: ao, ...fc } = yield* this.#u(e, hy.backendNodeId, true, hy.sessionId);
              if (gk !== this.#h) return yield* cr("authPageChanged");
              m_();
              yield* k5(e, fc, "left", 1, 0, ao);
            } else if (cc.s === 2) {
              const iP = ep.inputs.at(-1);
              if (!iP || !cc.h) return yield* cr("authTargetChanged");
              if ((yield* this.#b(e, iP.backendNodeId, gB, [], iP.sessionId, iP.contextId)) !== cc.f) {
                return yield* cr("authTargetChanged");
              }
              yield* e("DOM.focus", { backendNodeId: iP.backendNodeId }, iP.sessionId);
              m_();
              yield* hu(e, "Enter", iP.sessionId);
            }
          }),
        ).pipe(
          dP((fd) => {
            const lk = oD(fd);
            return iJ(cr("authSecureFailure", { reason: lk }));
          }),
        );
      });
    const mP = (ll: boolean) =>
      jo("secretKeptPlan", {
        keepPassword: ll,
        hasCompanion: ep.companion !== undefined,
        typedPasswords: ep.typedPasswords,
        kinds: ep.kinds,
      });
    const pB = () => {
      const cd = mP(true);
      const pF = pm(cd.inputFlags);
      return [
        ...ep.inputs.filter((_, eK) => pF[eK] === true),
        ...(cd.companion === true && ep.companion ? [ep.companion] : []),
      ];
    };
    const pC = (pG: readonly string[], lm: boolean) =>
      this.#c((g) =>
        fG({ self: this }, function* () {
          const iQ = lm ? pB() : [];
          for (const bK of [...ep.inputs, ...(ep.companion ? [ep.companion] : [])]) {
            const pI = yield* this.#b(
              g,
              bK.backendNodeId,
              f0("authClearValue"),
              [iQ.includes(bK)],
              bK.sessionId,
              bK.contextId,
            ).pipe(dP(() => eD(false)));
            if (pI !== true) return false;
          }
          const e6 = ep.inputs[0];
          const pH = [
            { executionContextId: yield* gz(g), sessionId: undefined },
            ...(e6 ? [{ executionContextId: e6.contextId, sessionId: e6.sessionId }] : []),
          ];

          for (const { executionContextId: hU, sessionId: ap } of pH) {
            for (const [eL, ln] of pG.entries()) {
              const pJ = yield* g(
                "Runtime.callFunctionOn",
                {
                  executionContextId: hU,
                  functionDeclaration: pr,
                  arguments: [{ value: ln }, { value: eL === 0 && iQ.length > 0 }],
                  returnByValue: true,
                },
                ap,
              );
              if (!hT("secretScanOk", { scan: pJ })) return false;
            }
          }
          return true;
        }),
      ).pipe(dP(() => eD(false)));
    const pD = (lo: string, pK: boolean) => this.#g.addDocumentSecret(lo, pK);
    return {
      enter: pA,
      clear: pC,
      hide: pD,
      kinds: ep.kinds,
      hiddenPasswordFill: ep.companion !== undefined,
      keepsPassword: mP(true).keptCount !== 0,
      servedByWorker: ep.servedByWorker,
      origin: ep.origin,
    };
  });

  readonly fillCard = cp(function* (
    this: BrowserCdpEngine,
    iR: oc,
    jp: oW,
    lp: {
      checkOrigin: (origin: string, servedByWorker: boolean) => void;
      allowFill: () => c2.Effect<boolean, jP>;
      onFill: () => void;
    },
    bd: number,
  ) {
    const gl = this.#f;
    const pL = (e7: kq, lq: string) => cr("cardUnavailable", { field: e7, reason: lq });
    return yield* this.#c((h) =>
      fG({ self: this }, function* () {
        const ej: Array<mz<"BrowserCdpEngineFillCardFields", [kq, ob]>> = [];
        const iS = new Set<string>();
        for (const e8 of oa) {
          const bR = iR[e8];
          if (!bR) continue;
          const bL = yield* this.#m(h, bR, bd);
          const fL = `${bL.sessionId ?? "main"}:${bL.backendNodeId}`;
          if (iS.has(fL)) return yield* cr("cardEachFieldOwn");
          iS.add(fL);
          const cu = yield* this.#K(h, bL.backendNodeId, bL.sessionId);
          if (cu === undefined) {
            return yield* pL(e8, "is unavailable here. Take a fresh snapshot, or use request_takeover.");
          }
          const m3 = yield* this.#b(h, bL.backendNodeId, oe, [], bL.sessionId, cu);
          const ib = oQ<"snapshotCardField", mz<"CardFieldFill", [ob]>>("snapshotCardField", "cardFieldFill", {
            field: e8,
            card: jp,
            description: m3,
          });
          const hz = ib.description;
          const m4 = eV("cardSecureCheck", {
            field: e8,
            description: hz,
          });
          if (m4.ok !== true || !hz) {
            return yield* eE(m4.error ?? fH("cardUnavailableHere", { field: e8 }));
          }
          yield* c3(() => lp.checkOrigin(hz.origin, !hz.network));
          const m5 = eV("cardFillCheck", { field: e8, description: hz, accepts: ib.accepts });
          if (m5.ok !== true) {
            return yield* eE(m5.error ?? fH("cardNotEnabled", { field: e8 }));
          }
          const dU = ib.text;
          if (dU === null) return yield* cr("cardNoSaved", { field: e8 });
          const gC = yield* this.#b(h, bL.backendNodeId, og, [], bL.sessionId, cu);
          if (!hg(gC)) return yield* cr("cardUnavailableFresh", { field: e8 });
          ej.push({ field: e8, ...bL, contextId: cu, description: hz, text: dU, fingerprint: gC });
        }
        if (!(yield* lp.allowFill())) return { filled: [], unconfirmed: [] };
        yield* c3(() => fa(bd));
        if (gl !== this.#f) return yield* cr("cardPageChangedSnapshot");
        this.#g.add(jp.number, jp.securityCode);
        lp.onFill();
        const kG: kq[] = [];
        const m2: kq[] = [];
        yield* fG({ self: this }, function* () {
          for (const eM of ej) {
            yield* c3(() => fa(bd));
            if (gl !== this.#f) return yield* cr("cardPageChanged");
            if (eM.description.tag === "select") {
              yield* this.#b(
                h,
                eM.backendNodeId,
                oi,
                [eM.field === "expYear" ? "year" : "month", jp.expMonth, jp.expYear, eM.fingerprint],
                eM.sessionId,
                eM.contextId,
              );
              kG.push(eM.field);
              continue;
            }
            yield* h("DOM.focus", { backendNodeId: eM.backendNodeId }, eM.sessionId);
            yield* this.#b(h, eM.backendNodeId, oh, [eM.fingerprint], eM.sessionId, eM.contextId);
            yield* h("Input.insertText", { text: eM.text }, eM.sessionId);
            kG.push(eM.field);
            const pM = yield* this.#b(
              h,
              eM.backendNodeId,
              od,
              [eM.text, eM.field !== "nameOnCard"],
              eM.sessionId,
              eM.contextId,
            ).pipe(dP(() => eD(false)));
            if (pM !== true) m2.push(eM.field);
          }
        }).pipe(
          dP((hA) =>
            fG({ self: this }, function* () {
              const [jW] = yield* this.#g.textAsync([hA.cause instanceof Error ? hA.cause.message : ""]);
              return yield* cr("cardFillStopped", { fields: kG.join(", "), cleaned: jW ?? "" });
            }),
          ),
        );
        return { filled: kG, unconfirmed: m2 };
      }),
    );
  });

  constructor(ek: jN, pN = new mn(), m6 = new mx()) {
    this.#a = ek;
    this.#g = pN;
    this.#E = m6;
    this.#D = ph(this);
    const pO = ek.id;
    ek.once("destroyed", () => m6.forget(pO));
    ek.on("did-navigate", () => {
      this.#V = this.#h;
    });
    ek.on("dom-ready", () => {
      if (this.#V === this.#h) this.#U = this.#h;
    });
    ek.once("close", () => {
      this.#l = true;
    });
    const pP: NodeJS.EventEmitter = ek;
    pP.on(pf, (ic: unknown, iT: unknown) => {
      this.#G = false;
      if (this.#R) {
        this.#R = false;
        ek.emit(jR);
        return;
      }
      if (this.#aq(ic, iT)) ek.emit(jR);
    });
    ek.on("before-mouse-event", (_event, dM) => {
      if (dM.type === "mouseDown") this.#ab();
    });
    ek.on("before-input-event", (_event, dN) => {
      if (dN.type === "keyDown") this.#ab();
    });
    ek.on("did-start-navigation", (pQ) => {
      const ce = fI("M", { d: pQ });
      this.#f += ce.n;
      this.#h += ce.d;
      if (ce.f) this.#d(ce.f);
    });
    ek.on("did-navigate", () => this.#g.endDocument());
    ek.debugger.on("message", (_event, hB, f1, aq) => {
      const cf = fI("L", {
        m: hB,
        p: g2(f1) ? f1 : null,
        s: aq ?? null,
      });
      if (cf.a) this.#d("targetSessionAttach", cf.a);
      if (cf.o && g2(f1)) this.#ar(f1);
      if (cf.c) this.#at();
      if (cf.d) this.#ac(cf.i);
    });
    ek.debugger.on("detach", () => {
      this.#ad();
      this.#au();
    });
  }

  #au() {
    if (!this.#j || this.#r || this.#l || this.#a.isDestroyed()) return;
    c2.runFork(this.#c(() => hj, false).pipe(eq));
  }

  #ac(ar: string) {
    this.#d("targetSessionForget", { sessionId: ar });
  }

  readonly snapshot = cp(function* (this: BrowserCdpEngine, hV: mt) {
    return yield* this.#c((i) =>
      fG({ self: this }, function* () {
        let hC = this.#f;
        const ls = this.#h;
        const m7 = () =>
          hi(
            [os(i, this.#n(), hV.revision, true), mo(i).pipe(dP(() => eD(null)))],

            { concurrency: "unbounded" },
          );
        let [iU, [ft, jq], m8, pR] = yield* hi(
          [i("Page.getLayoutMetrics"), m7(), oC(this.#a, i, jS(this.#d("targetSessionsKeys"))), oL(i)],

          { concurrency: "unbounded" },
        );
        const kH = eV("snapshotSettlePlan", {
          settle: pR ?? null,
          settleTimedOutDocument: this.#W,
          documentGeneration: ls,
          emptyWaitedDocument: this.#X,
          elementsLength: ft.elements.length,
          fallback: ft.fallback,
          now: eW(),
          deadline: hV.deadline,
          busyWaitMs: oM,
          reserveMs: my,
          challengePresent: m8 !== null,
          navigationGeneration: hC,
          currentNavigationGeneration: this.#f,
        });
        const { busyWait: pS, emptyWait: m9, settleBudget: pT } = kH;
        if (kH.run) {
          if (m9 && typeof kH.emptyDocument === "number") this.#X = kH.emptyDocument;
          const pY = yield* oN(i, m9, pT);
          if (!pY && pS) this.#W = ls;
          if (ls === this.#h) hC = this.#f;
          if (hC === this.#f) [ft, jq] = yield* m7();
        }
        if (hC !== this.#f) {
          return yield* eE(SNAPSHOT_NAVIGATED_MESSAGE);
        }
        const kI = pk(hl("readViewport", { metrics: iU, environment: hV.environment }), hV.environment.viewport);
        const jr: n8 = fI("v", {
          i: hV.tabId,
          r: hV.revision,
          l: wholeTextSlice(this.#a.getTitle(), 500),
          u: this.#a.getURL(),
          o: this.#a.isLoading(),
          v: kI,
          p: ft,
          f: jq,
          d: hV.diagnostics,
          a: hV.actions,
        });
        oP(jr);
        const pU = fI("w", {
          t: [...ft.targets],
          e: jr.elements,
        });
        this.#d("snapshotCommit", { revision: hV.revision, targets: pU });
        const { recommendImage: pV, imageReason: pW } = hv("snapshotRecommendation", {
          elementsLength: ft.elements.length,
          text: ft.text,
          hasRoot: ft.hasRoot,
          loading: jr.loading,
          url: jr.url,
          hasVisualSurface: ft.hasVisualSurface,
          hasFrame: ft.hasFrame,
        });
        const pX = yield* this.#g.snapshotAsync(jr);
        return { snapshot: pX, recommendImage: pV, imageReason: pW, challenge: m8 };
      }),
    );
  });

  readonly pageStatus = cp(function* (this: BrowserCdpEngine) {
    const js = yield* this.#c((j) => mo(j)).pipe(dP(() => eD(null)));
    if (this.#l || this.#a.isDestroyed()) return yield* cr("tabClosed");
    const jX = yield* this.#g.textAsync([wholeTextSlice(this.#a.getTitle(), 500), this.#a.getURL(), js?.name ?? ""]);
    const pZ = jX[0] ?? "";
    const lt = jX[1] ?? "";
    const p_ = jX[2] ?? "";
    return { title: pZ, url: lt, loading: this.#a.isLoading(), focus: js && { ...js, name: p_ } };
  });

  readonly click = cp(function* (
    this: BrowserCdpEngine,
    bS: e5,
    gW: {
      button?: "left" | "middle" | "right" | undefined;
      clickCount?: number | undefined;
      modifiers?: string[] | undefined;
    } = {},
    be?: number,
    er?: hh,
  ) {
    yield* this.#c((k) =>
      fG({ self: this }, function* () {
        const aV = yield* this.#s(k, bS, be, false, true, true);
        const jt = aV.backendNodeId;
        const hD = gW.button ?? "left";
        const p$ = gW.clickCount ?? 1;
        const kJ = or(gW.modifiers ?? []);
        const cv = jt ? yield* this.#K(k, jt, aV.sessionId).pipe(dP(() => eD(undefined))) : undefined;
        for (let lu = 1; ; lu += 1) {
          yield* c3(() => fa(be));
          const fe = jt ? yield* this.#u(k, jt, true, aV.sessionId) : { x: aV.x, y: aV.y };
          const { sessionId: at, ...hm } = fe;
          yield* c3(() => fa(be));
          if (lu === 1) er?.();
          const gm = this.#ae(at);
          this.#d("pointerSet", { point: hm, sessionId: at ?? null });
          const na = k5(k, hm, hD, p$, kJ, at, gm);
          if (!jt) return yield* na;
          const nb = yield* oJ(k, jt, cv, at, na);
          if (nb === undefined) return;
          if (lu >= o3) {
            return yield* eE(k2("error.backend.browserClickMoved", { element: nb }));
          }
        }
      }),
    );
  });

  readonly hover = cp(function* (this: BrowserCdpEngine, bT: e5, bf?: number, es?: hh) {
    yield* this.#c((l) =>
      fG({ self: this }, function* () {
        const ff = yield* this.#z(l, bT, true, true, bf);
        const { sessionId: au, ...hn } = ff;
        yield* c3(() => fa(bf));
        es?.();
        const gn = this.#ae(au);
        this.#d("pointerSet", { point: hn, sessionId: au ?? null });
        yield* oo(l, gn, hn, 0, au);
      }),
    );
  });

  readonly type = cp(function* (
    this: BrowserCdpEngine,
    bU: e5 | undefined,
    dV: string,
    gX: { mode?: "replace" | "append" | undefined; submit?: boolean } = {},
    bg?: number,
    et?: hh,
  ) {
    const kK = gX.mode ?? "replace";
    if (!bU) return yield* this.#av(dV, gX.submit === true, bg, et);
    yield* this.#c((m) =>
      fG({ self: this }, function* () {
        const aW = yield* this.#s(m, bU, bg);
        if (!aW.backendNodeId) return yield* cr("typingRequiresElement");
        const ie = yield* this.#_(m, aW.backendNodeId, aW.sessionId);
        const jY = (
          fM:
            | "error.backend.browserTypingFocusMoved"
            | "error.backend.browserTypingFocusMovedWhileTyping"
            | "error.backend.browserTypingSubmitSkipped",
        ) => this.#$(m, ie, k2(fM));
        yield* c3(() => fa(bg));
        et?.();
        yield* m("DOM.focus", { backendNodeId: aW.backendNodeId }, aW.sessionId);
        const nc = yield* this.#b(m, aW.backendNodeId, fr("focusField", mD), [kK], aW.sessionId);
        if (nc === true) {
          yield* jY("error.backend.browserTypingFocusMoved");
          yield* hu(m, "End", aW.sessionId);
        }
        yield* jY("error.backend.browserTypingFocusMoved");
        yield* c3(() => fa(bg));
        const p0 = this.#aa(m, aW.backendNodeId, nc === true ? 2 : 1, aW.sessionId);
        const nd = /[\n\r]/.test(dV);
        const ne = nd && (yield* this.#b(m, aW.backendNodeId, o8, [dV], aW.sessionId)) === true;
        if (nd && !ne) {
          yield* jY("error.backend.browserTypingFocusMoved");
          yield* c3(() => fa(bg));
        }
        if (!ne) {
          yield* oq(m, dV, aW.sessionId, {
            ...p0,
            beforeNext: (p1, ju) =>
              c3(() => kz(bg, p1, ju)).pipe(c2.andThen(jY("error.backend.browserTypingFocusMovedWhileTyping"))),
          });
        }
        if (gX.submit === true) {
          yield* jY("error.backend.browserTypingSubmitSkipped");
          const jv = [...dV].length;
          yield* c3(() => kz(bg, jv, jv));
          yield* hu(m, "Enter", aW.sessionId);
        }
      }),
    );
  });

  readonly fillFields = cp(function* (
    this: BrowserCdpEngine,
    jw: number,
    el: readonly { ref: string; text: string }[],
    bh: number,
    jZ: oE,
    kL: () => void,
  ) {
    if (!this.#aw(jw)) return yield* f7("stale_snapshot");
    const go = this.#f;
    const nf = yield* c3(() => {
      const di = eV("urlOrigin", { url: this.#a.getURL() });
      if (di.ok === true && di.origin !== undefined) return di.origin;
      return new URL(this.#a.getURL()).origin;
    });
    yield* this.#c(
      (n) =>
        fG({ self: this }, function* () {
          const p2 = yield* n("DOM.getDocument", { depth: 0 });
          const ng = iM("fillDocumentNodeId", { document: p2 });
          if (!ng) return yield* f7("document_changed");
          const cw = yield* gz(n);
          const nh: string[] = [];
          const ni: oF[] = [];
          const nj = () =>
            fG({ self: this }, function* () {
              if (jZ.stopped || eW() >= bh) return yield* f7("deadline");
              if (go !== this.#f) return yield* f7("document_changed");
              yield* c3(kL);
              const iV = yield* n("DOM.getDocument", { depth: 0 });
              if (!hT("fillDocumentSame", { document: iV, expected: ng })) {
                return yield* f7("document_changed");
              }
            });
          const gD = (c4: string, p3: string | null, lv = false, dW: string | null = null, p4 = false) =>
            fG(function* () {
              const dj = yield* n("Runtime.callFunctionOn", {
                objectId: c4,
                functionDeclaration: oG,
                arguments: [p3, nf, lv, dW, p4].map((cW) => ({ value: cW })),
                returnByValue: true,
              });
              const jx = eV("fillStateValue", { result: dj });
              if (jx.ok !== true || jx.value === undefined) return yield* f7("target_changed");
              return jx.value;
            });
          yield* fG({ self: this }, function* () {
            for (const [eN, e9] of el.entries()) {
              jZ.failedIndex = eN;
              yield* nj();
              const ho = mI(this.#d("fillReferenceTarget", { ref: e9.ref }));
              if (!ho) return yield* f7("invalid_target");
              const bV: e5 = { kind: "ref", ref: e9.ref, revision: jw };
              const aX = yield* this.#m(n, bV, bh).pipe(dP(() => iJ(f7(eW() >= bh ? "deadline" : "invalid_target"))));
              const p5 = yield* n("DOM.resolveNode", {
                backendNodeId: aX.backendNodeId,
                executionContextId: cw,
              });
              const c5 = gj("resolveObjectId", { response: p5 });
              if (!c5) return yield* f7("invalid_target");
              nh.push(c5);
              const gE = yield* gD(c5, null).pipe(dP(() => iJ(f7("invalid_target"))));
              const p6 = hT("fillFingerprintEmpty", { fingerprint: gE });
              const nk = () =>
                fG({ self: this }, function* () {
                  yield* nj();
                  const iW = yield* this.#af(n, aX.backendNodeId).pipe(
                    dP(() => iJ(f7(eW() >= bh ? "deadline" : "target_changed"))),
                  );
                  if (!hT("fillVerifyCheck", { current: iW, record: ho })) return yield* f7("target_changed");
                  yield* gD(c5, gE);
                });
              ni.push({
                verify: nk,
                replace: (eu) =>
                  fG({ self: this }, function* () {
                    yield* n("DOM.focus", { backendNodeId: aX.backendNodeId });
                    yield* gD(c5, gE, true);
                    yield* nk();
                    yield* gD(c5, gE, false, null, true);
                    if (go !== this.#f) return yield* f7("document_changed");
                    if (jZ.stopped || eW() >= bh) return yield* f7("deadline");
                    yield* c3(kL);
                    yield* fG({ self: this }, function* () {
                      eu();
                      if (e9.text.length > 0) yield* n("Input.insertText", { text: e9.text });
                      else if (!p6) yield* hu(n, "Backspace");
                      yield* c3(kL);
                      if (go !== this.#f) return yield* f7("document_changed");
                      yield* gD(c5, gE, false, e9.text);
                      if (go !== this.#f) return yield* f7("document_changed");
                    }).pipe(c2.uninterruptible);
                  }),
              });
            }
            jZ.failedIndex = null;
            yield* oH(ni, jZ, bh, kL);
          }).pipe(
            fs(
              c2.suspend(() =>
                c2.forEach(nh, (c6) => n("Runtime.releaseObject", { objectId: c6 }).pipe(eq), {
                  discard: true,
                }),
              ),
            ),
          );
        }),
      false,
    );
  });

  readonly #av = cp(function* (this: BrowserCdpEngine, dX: string, p7: boolean, bi?: number, ev?: hh) {
    const cg = fI("J", { t: dX });
    yield* this.#c((o) =>
      fG({ self: this }, function* () {
        yield* c3(() => fa(bi));
        ev?.();
        const p8 = oS(cg.c);
        let jy = 0;
        for (const lw of cg.a) {
          yield* c3(() => kz(bi, jy, cg.c.length));
          if (lw.k === "enter") yield* hu(o, "Enter");
          else if (lw.k === "tab") yield* hu(o, "Tab");
          else yield* ml(o, lw.c ?? "", undefined, p8[jy]);
          jy += 1;
        }
        if (p7) {
          yield* c3(() => kz(bi, jy, cg.c.length));
          yield* hu(o, "Enter");
        }
      }),
    );
  });

  readonly press = cp(function* (this: BrowserCdpEngine, fN: string, bW?: e5, bj?: number, ew?: hh) {
    yield* this.#c((p) =>
      fG({ self: this }, function* () {
        let av: string | undefined;
        if (bW) {
          if (bW.kind === "point") return yield* cr("pressRequiresElement");
          const aY = yield* this.#s(p, bW, bj);
          av = aY.sessionId;
          if (aY.backendNodeId) {
            yield* c3(() => fa(bj));
            ew?.();
            yield* p("DOM.focus", { backendNodeId: aY.backendNodeId }, av);
          }
        }
        yield* mJ(p, av, bj, true);
        yield* c3(() => fa(bj));
        ew?.();
        yield* hu(p, fN, av);
      }),
    );
  });

  readonly scroll = cp(function* (
    this: BrowserCdpEngine,
    bX: e5 | undefined,
    lx: number,
    ly: number,
    bk?: number,
    ex?: hh,
  ) {
    yield* this.#c((q) =>
      fG({ self: this }, function* () {
        if (!bX) {
          yield* c3(() => fa(bk));
          ex?.();
          yield* q("Input.dispatchMouseEvent", {
            type: "mouseWheel",
            x: 1,
            y: 1,
            deltaX: ks(lx, -100_000, 100_000),
            deltaY: ks(ly, -100_000, 100_000),
          });
          return;
        }
        const aZ = yield* this.#s(q, bX, bk);
        if (!aZ.backendNodeId) {
          yield* c3(() => fa(bk));
          ex?.();
          yield* q(
            "Input.dispatchMouseEvent",
            { type: "mouseWheel", x: aZ.x, y: aZ.y, deltaX: lx, deltaY: ly },
            aZ.sessionId,
          );
          return;
        }
        yield* c3(() => fa(bk));
        ex?.();
        yield* this.#b(q, aZ.backendNodeId, f0("scrollBy"), [lx, ly], aZ.sessionId);
      }),
    );
  });

  readonly selectOption = cp(function* (this: BrowserCdpEngine, bY: e5, ig: string[], bm?: number, ey?: hh) {
    yield* this.#c((r) =>
      fG({ self: this }, function* () {
        const a_ = yield* this.#m(r, bY, bm);
        const nl = yield* this.#b(r, a_.backendNodeId, fr("selectOptions"), [ig], a_.sessionId);
        const ch = hv("selectPlan", { plan: nl, platform: process.platform });
        if (!ch.ok) return yield* eE(ch.error);
        yield* c3(() => fa(bm));
        ey?.();
        yield* r("DOM.focus", { backendNodeId: a_.backendNodeId }, a_.sessionId);
        let kM = a_.backendNodeId;
        if (ch.multiple) {
          for (const [eO, qa] of ch.desiredIndices.entries()) {
            const qb = yield* this.#ax(r, a_.backendNodeId, qa, a_.sessionId);
            const fg = yield* this.#u(r, qb, false, a_.sessionId);
            const { sessionId: aw, ...hp } = fg;
            const kN = eO === 0 ? 0 : ch.additiveMask;
            yield* r(
              "Input.dispatchMouseEvent",
              { type: "mousePressed", ...hp, button: "left", clickCount: 1, modifiers: kN },
              aw,
            );
            yield* r(
              "Input.dispatchMouseEvent",
              { type: "mouseReleased", ...hp, button: "left", clickCount: 1, modifiers: kN },
              aw,
            );
          }
        } else {
          const g4 = hv("selectKeyboard", { plan: nl });
          if (!g4.ok) return yield* eE(g4.error);
          if (g4.needsKeyboard) {
            if (g4.useTypeahead) {
              yield* this.#b(r, a_.backendNodeId, f0("blur"), [], a_.sessionId);
              yield* r("DOM.focus", { backendNodeId: a_.backendNodeId }, a_.sessionId);
              let nn = 0;
              for (let no = 0; no <= 2 * g4.cycleIndices.length + 1; no++) {
                const np = yield* this.#b(r, kM, f0("selectState"), [], a_.sessionId);
                const gF = eV("selectStateValue", {
                  state: g2(np) ? np : null,
                });
                if (gF.connected !== true) {
                  const nq = yield* this.#ay(r, g4.labels, g4.centerX, g4.centerY, a_.sessionId);
                  if (nq === null) break;
                  kM = nq;
                  yield* r("DOM.focus", { backendNodeId: kM }, a_.sessionId);
                  continue;
                }
                if (gF.selectedIndex === g4.firstDesiredIndex || nn === g4.cycleIndices.length) break;
                yield* c3(() => fa(bm));
                yield* ml(r, g4.initial ?? "", a_.sessionId);
                nn++;
              }
            } else {
              yield* hu(r, "Home", a_.sessionId);
              for (let eP = 0; eP < g4.targetRank; eP++) {
                yield* hu(r, "ArrowDown", a_.sessionId);
              }
            }
          }
        }
        const p9 = yield* this.#b(r, kM, f0("selectSelected"), [], a_.sessionId);
        const nm = hv("selectResult", { ...ch, selected: p9 }).value;
        if (nm !== null) return yield* eE(nm);
      }),
    );
  });

  readonly setChecked = cp(function* (this: BrowserCdpEngine, bZ: e5, jz: boolean, bn?: number, ez?: hh) {
    yield* this.#c((s) =>
      fG({ self: this }, function* () {
        const a$ = yield* this.#m(s, bZ, bn);
        const gG = yield* this.#b(s, a$.backendNodeId, fr("checkableState"), [], a$.sessionId);
        const ci = eV("checkedPlan", {
          state: g2(gG) ? gG : null,
          checked: jz,
        });
        if (ci.ok !== true) {
          return yield* eE(ci.error ?? fH("checkedInvalidState"));
        }
        if (ci.shouldClick === true) {
          yield* c3(() => fa(bn));
          ez?.();
          const fh = yield* this.#u(s, a$.backendNodeId, true, a$.sessionId);
          const { sessionId: ay, ...hq } = fh;
          yield* s("Input.dispatchMouseEvent", { type: "mousePressed", ...hq, button: "left", clickCount: 1 }, ay);
          yield* s("Input.dispatchMouseEvent", { type: "mouseReleased", ...hq, button: "left", clickCount: 1 }, ay);
        }
        const lz = yield* this.#b(s, a$.backendNodeId, f0("isChecked"), [], a$.sessionId);
        if (lz !== jz) return yield* cr("checkedDidNotReach");
      }),
    );
  });

  readonly drag = cp(function* (this: BrowserCdpEngine, nr: e5, b_: e5, bo?: number, eA?: hh) {
    yield* this.#c((t) =>
      fG({ self: this }, function* () {
        const qc = yield* this.#z(t, nr, true, true, bo);
        const qd = yield* this.#z(t, b_, true, true, bo);
        if (qc.sessionId !== qd.sessionId) return yield* cr("dragCrossFrame");
        const gp = yield* this.#z(t, nr, true, false, bo);
        const g5 = yield* this.#z(t, b_, true, false, bo);
        const az = gp.sessionId;
        const lA = h7<ox | null>();
        const ih = yield* c3(() => {
          let ii = () => undefined;
          const j_ = this.#a.debugger;
          const gY = (_event: Electron.Event, hE: string, f2: unknown, lD?: string) => {
            if (hE !== "Input.dragIntercepted" || (az !== undefined && lD !== az)) return;
            ii();
            hk(lA, eD(oA(f2) ? (gT(f2.data) ?? null) : null));
          };
          const lC = setTimeout(() => {
            ii();
            hk(lA, eD(null));
          }, 2_000);
          ii = () => {
            clearTimeout(lC);
            j_.removeListener("message", gY);
          };
          j_.on("message", gY);
          return ii;
        });
        let lB = false;
        yield* fG({ self: this }, function* () {
          yield* c3(() => fa(bo));
          eA?.();
          for (const q of z2<z3[]>("dragRequests", { k: "start", x: gp.x, y: gp.y })) yield* t(q.m, q.p, az);
          lB = true;
          for (const q of z2<z3[]>("dragRequests", { k: "press", x: gp.x, y: gp.y })) yield* t(q.m, q.p, az);
        }).pipe(
          c2.onInterrupt(() =>
            fG(function* () {
              ih();
              for (const q of z2<z3[]>("dragRequests", { k: "cleanup", x: gp.x, y: gp.y, released: lB }))
                yield* t(q.m, q.p, az).pipe(eq);
            }),
          ),
          dP((iX) =>
            fG({ self: this }, function* () {
              const fi = iX.cause;
              ih();
              for (const q of z2<z3[]>("dragRequests", { k: "cleanup", x: gp.x, y: gp.y, released: lB }))
                yield* t(q.m, q.p, az).pipe(eq);
              return yield* jm(fi);
            }),
          ),
        );
        let ns = false;
        yield* fG({ self: this }, function* () {
          for (const q of z2<z3[]>("dragRequests", { k: "move", fromX: gp.x, fromY: gp.y, toX: g5.x, toY: g5.y }))
            yield* t(q.m, q.p, az);
          const kO = yield* iK(lA);
          if (kO) {
            yield* t("Input.dispatchDragEvent", { type: "dragEnter", x: g5.x, y: g5.y, data: kO }, az);
            yield* t("Input.dispatchDragEvent", { type: "dragOver", x: g5.x, y: g5.y, data: kO }, az);
            yield* mJ(t, az, bo);
            yield* t("Input.dispatchDragEvent", { type: "drop", x: g5.x, y: g5.y, data: kO }, az);
          }
          for (const q of z2<z3[]>("dragRequests", { k: "release", x: g5.x, y: g5.y })) yield* t(q.m, q.p, az);
          ns = true;
        }).pipe(
          fs(
            fG({ self: this }, function* () {
              ih();
              for (const q of z2<z3[]>("dragRequests", { k: "cleanup", x: g5.x, y: g5.y, released: !ns }))
                yield* t(q.m, q.p, az).pipe(eq);
            }).pipe(hS),
          ),
        );
      }),
    );
  });

  readonly resolveUploadTarget = cp(function* (this: BrowserCdpEngine, b$: e5) {
    return yield* this.#c((u) =>
      fG({ self: this }, function* () {
        const a0 = yield* this.#m(u, b$);
        return yield* this.#ag(u, a0);
      }),
    );
  });

  readonly uploadFiles = cp(function* (
    this: BrowserCdpEngine,
    b0: e5,
    hW: string[],
    qe?: (assignment: mq) => void,
    bp?: number,
    eB?: hh,
  ) {
    if (hW.length === 0 || hW.length > 10) return yield* cr("uploadCount");
    if (Buffer.byteLength(iL(hW)) > mB) return yield* cr("uploadPathBytes");
    for (const nt of hW) {
      const ik = yield* kt(() => n7(nt).catch(() => null));
      if (!ik?.isFile()) return yield* cr("uploadFileMissing", { path: nt });
    }
    return yield* this.#c((v) =>
      fG({ self: this }, function* () {
        const a1 = yield* this.#m(v, b0, bp);
        const kP = yield* this.#ag(v, a1);
        qe?.(kP);
        const qf = yield* this.#b(v, a1.backendNodeId, f0("isFileInput"), [], a1.sessionId);
        yield* c3(() => fa(bp));
        if (qf !== true) {
          yield* this.#az(v, a1, hW, bp, eB);
          return kP;
        }
        eB?.();
        yield* this.#ah(v, a1.backendNodeId, a1.sessionId);
        yield* v("DOM.setFileInputFiles", { backendNodeId: a1.backendNodeId, files: hW }, a1.sessionId);
        return kP;
      }),
    );
  });

  readonly #az = cp(function* (
    this: BrowserCdpEngine,
    w: d5,
    a2: { backendNodeId: number; sessionId?: string | undefined },
    hX: string[],
    bq?: number,
    eC?: hh,
  ) {
    const { sessionId: aA, ...fj } = yield* this.#u(w, a2.backendNodeId, true, a2.sessionId);
    const qg = fG(function* () {
      if (aA !== undefined) return undefined;
      const il = yield* w("Target.getTargetInfo");
      const qh = jl(gT(il.targetInfo)?.targetId);
      const qi = yield* w("Target.attachToTarget", { targetId: qh, flatten: true });
      const im = jl(qi.sessionId);
      if (!im) return yield* cr("chooserInterceptFailed");
      return im;
    });
    yield* c2.acquireUseRelease(
      qg,
      (io) =>
        fG({ self: this }, function* () {
          const iY = io ?? aA;
          const lE = h7<f$ | null>();
          const jA = yield* c3(() => {
            let jB = () => undefined;
            const j$ = this.#a.debugger;
            const gZ = (_event: Electron.Event, hF: string, f3: unknown, lG?: string) => {
              if (hF !== "Page.fileChooserOpened" || lG !== iY) return;
              jB();
              hk(lE, eD(gT(f3) ?? null));
            };
            const nu = iM("chooserWaitMs", { now: eW(), deadline: bq ?? null });
            const lF = setTimeout(
              () => {
                jB();
                hk(lE, eD(null));
              },
              nu > 0 ? nu : jn(o2, 0),
            );
            jB = () => {
              clearTimeout(lF);
              j$.removeListener("message", gZ);
            };
            j$.on("message", gZ);
            return jB;
          });
          yield* fG({ self: this }, function* () {
            yield* w("Page.enable", {}, iY);
            yield* w("Page.setInterceptFileChooserDialog", { enabled: true }, iY);
            yield* c3(() => fa(bq));
            eC?.();
            yield* k5(w, fj, "left", 1, 0, aA);
            const qj = yield* iK(lE);
            const ck = eV("chooserOpenedPlan", {
              opened: qj,
              pathsLength: hX.length,
            });
            if (ck.ok !== true || typeof ck.backendNodeId !== "number") {
              return yield* eE(ck.error ?? fH("chooserNotOpened"));
            }
            yield* this.#ah(w, ck.backendNodeId, iY);
            yield* w("DOM.setFileInputFiles", { backendNodeId: ck.backendNodeId, files: hX }, iY);
          }).pipe(
            fs(
              fG(function* () {
                jA();
                if (io) return;
                yield* w("Page.setInterceptFileChooserDialog", { enabled: false }, iY).pipe(eq);
                yield* w("Page.disable", {}, iY).pipe(eq);
              }),
            ),
          );
        }),
      (ip) => (ip ? w("Target.detachFromTarget", { sessionId: ip }).pipe(eq) : hj),
    );
  });

  readonly #ah = cp(function* (this: BrowserCdpEngine, z: d5, dx: number, aB?: string) {
    yield* this.#b(z, dx, f0("clearFileInput"), [], aB).pipe(eq);
  });

  readonly #ag = cp(function* (
    this: BrowserCdpEngine,
    A: d5,
    a3: { backendNodeId: number; sessionId?: string | undefined },
  ) {
    const kQ = yield* this.#b(A, a3.backendNodeId, gj("documentIdFunction"), [], a3.sessionId);
    if (!hg(kQ)) return yield* cr("uploadDocumentIdentify");
    this.#d("uploadDocumentAdd", { documentId: kQ });
    return { inputId: `${kQ}:${a3.backendNodeId}`, documentId: kQ };
  });

  readonly documentIds = cp(function* (this: BrowserCdpEngine): c2.fn.Return<Set<string>, jP> {
    return yield* this.#c((B) =>
      fG({ self: this }, function* () {
        const lH = new Set<string>();
        let nv = true;
        const qk = () => {
          const nw = this.#d("uploadDocumentCount");
          return typeof nw === "number" ? nw : 0;
        };
        for (const d_ of this.#n(kw)) {
          if (lH.size === qk()) break;
          const cx = yield* gz(B, d_.sessionId);
          const ql = jS(this.#d("uploadDocuments"));
          const dk = yield* B(
            "Runtime.evaluate",
            { expression: gj("documentIdsExpression", { ids: ql }), contextId: cx, returnByValue: true },
            d_.sessionId,
          );
          const fu = eV("uploadIdentityResult", { result: dk });
          if (fu.ok !== true) {
            return yield* eE(fu.error ?? fH("uploadDocumentsInvalid"));
          }
          if (fu.complete !== true) nv = false;
          for (const cX of fu.values ?? []) lH.add(cX);
        }
        return new Set<string>(jS(this.#d("uploadIdentityFinish", { values: [...lH], complete: nv })));
      }),
    );
  });

  hasUploadDocuments() {
    return this.#J("hasUploadDocuments");
  }

  get referenceFloor() {
    const cY = this.#d("referenceFloor");
    return typeof cY === "number" ? cY : null;
  }

  #aw(jC: number) {
    return this.#J("inReferenceChain", { revision: jC });
  }

  isCurrentReference(qm: string) {
    return this.#J("isCurrentReference", { ref: qm });
  }

  invalidateReferences() {
    this.#d("clearReferences");
  }

  scrubText(cZ: string) {
    return this.#g.text(cZ);
  }

  scrubTextsAsync(iq: readonly string[]) {
    return this.#g.textAsync(iq);
  }

  forContents(em: jN) {
    return new BrowserCdpEngine(em, this.#g, this.#E);
  }

  #ai(...ir: Array<string | undefined>) {
    return ir.some((c_) => c_ !== undefined && this.#g.reveals(c_));
  }

  watchDialogs(gH: jk) {
    const gI: ms = { owner: gH, opened: h7<kr>() };
    this.#i.add(gI);
    return {
      opened: iK(gI.opened),
      end: () => {
        if (!this.#i.delete(gI)) return;
        this.#t();
        this.#p();
      },
    };
  }

  readonly observeDialogs = cp(function* (this: BrowserCdpEngine) {
    yield* this.#c(() => hj, false);
  });

  get dialog() {
    if (!this.#e) return undefined;
    const { owner: _owner, ...iZ } = this.#e;
    return iZ;
  }

  dialogOwnedBy(gJ: jk) {
    return hT("dialogOwnedBy", { dialog: this.#e ?? null, owner: gJ });
  }

  readonly nextDialog = cp(function* (this: BrowserCdpEngine) {
    while (true) {
      const i_ = this.dialog;
      if (i_ || this.#i.size === 0) return i_;
      yield* iK(this.#N);
    }
  });

  readonly answerDialog = cp(function* (this: BrowserCdpEngine, i$: string, j0: boolean, gK: jk) {
    if (this.#e?.id !== i$) return yield* cr("dialogClosed");
    if (!this.dialogOwnedBy(gK)) return yield* cr("dialogForPerson");
    yield* this.#aj(i$, j0);
  });

  readonly answerPersonDialog = cp(function* (this: BrowserCdpEngine, i0: string, j1: boolean) {
    if (this.#e?.id !== i0) return yield* cr("dialogClosed");
    yield* this.#aj(i0, j1);
  });

  onDialogChange(g_: () => void) {
    this.#O.add(g_);
    return () => this.#O.delete(g_);
  }

  readonly #aj = cp(function* (this: BrowserCdpEngine, i1: string, j2: boolean) {
    const qn = yield* kt(() =>
      this.#a.debugger.sendCommand("Page.handleJavaScriptDialog", { accept: j2 }).then(() => {
        this.#a.emit(jR);
      }),
    ).pipe(
      c2.as(true),
      dP(() => eD(false)),
    );
    if (this.#e?.id === i1) {
      this.#e = undefined;
      this.#t();
    }
    if (!qn) return yield* cr("dialogClosed");
  });

  handOffDialogs(qo?: string, qp?: string) {
    const fO = (gL: jk) => hT("ownerMatches", { owner: gL, threadId: qo ?? null, turnId: qp ?? null });
    let hY = false;
    for (const gM of this.#i) {
      if (fO(gM.owner)) hY = this.#i.delete(gM) || hY;
    }
    if (this.#e?.owner && fO(this.#e.owner)) {
      this.#e = { ...this.#e, agent: false, owner: undefined };
      hY = true;
    }
    if (!hY) return;
    this.#t();
    this.#p();
  }

  acceptPageAlerts(lI: (message: string) => boolean) {
    this.#H = lI;
  }

  #ab() {
    if (this.#o === 0) this.#I = eW();
  }

  notePersonViewInput() {
    this.#I = eW();
  }

  #aq(it: unknown, i2: unknown) {
    const nx = eV("alertEligible", {
      hasAccepts: Boolean(this.#H),
      dialogsReleased: this.#S,
      watchCount: this.#i.size,
      dialogAgent: this.#e?.agent === true,
      now: eW(),
      personInputAt: Number.isFinite(this.#I) ? this.#I : null,
      replyIsFunction: typeof i2 === "function",
      info: g2(it) ? it : null,
    });
    if (nx.eligible !== true || !this.#H || typeof i2 !== "function") return false;
    const hG = mh(this.#g.text(nx.messageText ?? "")).slice(0, mF);
    if (!this.#H(hG)) return false;
    i2(true, "");
    return true;
  }

  releaseDialogs() {
    this.#S = true;
    this.#i.clear();
    this.#t();
    if (this.#e) this.#A();
  }

  #ar(f4: f$) {
    const cl = eV("dialogOpenPlan", {
      params: f4,
      dialogsReleased: this.#S,
      hasWatch: this.#i.size > 0,
      ownsDebugger: this.#k,
      cancelListenerCount: this.#a.listenerCount(jR),
    });
    if (cl.action === "ignore") return;
    if (cl.action === "pending") {
      this.#G = true;
      this.#A();
      return;
    }
    const gN = [...this.#i].at(-1);
    const qq = cl.type === "confirm" ? "confirm" : "alert";
    const ny = cl.agent === true;
    const i3: kr = {
      id: n6(),
      type: qq,
      message: mh(this.#g.text(jl(f4.message))).slice(0, mF),
      agent: ny,
    };
    this.#e = { ...i3, owner: ny && gN ? gN.owner : undefined };
    this.#G = true;
    for (const i4 of this.#i) hk(i4.opened, eD(i3));
    this.#t();
  }

  #at() {
    if (!this.#e) return;
    this.#e = undefined;
    this.#t();
    this.#p();
  }

  #p() {
    if (!this.#ak() || this.#x) return;
    this.#x = setImmediate(() => {
      this.#x = undefined;
      if (this.#ak()) this.#A();
    });
  }

  #ak() {
    return this.#o === 0 && !this.#w && !this.#j && !this.#e && this.#i.size === 0;
  }

  #t() {
    const hZ = this.#N;
    this.#N = h7<void>();
    hk(hZ, hj);
    for (const g$ of [...this.#O]) g$();
  }

  cancelPendingCommands() {
    if (!this.#k || this.#e) return false;
    this.#A();
    return true;
  }

  readonly pageAnswers = cp(function* (this: BrowserCdpEngine) {
    if (this.#r || this.#l || this.#F || this.#e) return true;
    if (this.#a.isDestroyed() || this.#a.isCrashed()) return true;
    const lJ = this.#a.debugger;
    this.#o += 1;
    return yield* fG({ self: this }, function* () {
      while (!this.#a.isDestroyed()) {
        if (!lJ.isAttached()) {
          yield* c3(() => lJ.attach("1.3"));
          this.#k = true;
        }
        const i5 = yield* jQ(kt(() => lJ.sendCommand("Runtime.evaluate", { expression: "0" })));
        if (mi.isSuccess(i5)) return;
        yield* kv(oZ);
      }
    }).pipe(
      c2.timeoutOption(oY),
      c2.map(k4.isSome),
      fs(
        g3(() => {
          this.#o -= 1;
          this.#p();
        }),
      ),
    );
  });

  readonly setIdleFocus = cp(function* (this: BrowserCdpEngine, nz: boolean) {
    this.#M = !nz;
    if (!this.#al()) return;
    yield* kt(() => this.#a.debugger.sendCommand("Emulation.setFocusEmulationEnabled", { enabled: nz }));
  });

  get frozen() {
    return this.#F;
  }

  readonly setFrozen = cp(function* (this: BrowserCdpEngine, lK: boolean) {
    if ((!lK && !this.#F) || this.#r || this.#l || this.#a.isDestroyed()) return;
    this.#F = lK;
    if (!this.#a.debugger.isAttached()) {
      yield* c3(() => this.#a.debugger.attach("1.3"));
      this.#k = true;
    }
    yield* kt(() =>
      this.#a.debugger.sendCommand("Page.setWebLifecycleState", { state: lK ? "frozen" : "active" }),
    ).pipe(fs(g3(() => this.#p())));
  });

  readonly setLocation = cp(function* (this: BrowserCdpEngine, j3: mg | null) {
    if (j3) {
      const kR = this.#j;
      this.#j = j3;
      this.#q = false;
      yield* this.#c(() => hj, false).pipe(
        lc(() =>
          g3(() => {
            this.#j = kR;
            this.#q = false;
          }),
        ),
      );
      return;
    }
    if (!this.#j) return;
    this.#j = null;
    this.#q = false;
    if (!this.#r && !this.#l && !this.#a.isDestroyed() && this.#a.debugger.isAttached()) {
      yield* kt(() => this.#a.debugger.sendCommand("Emulation.clearGeolocationOverride")).pipe(eq);
    }
    this.#p();
  });

  readonly setEnvironment = cp(function* (this: BrowserCdpEngine, fP: jM) {
    const qr = this.#v;
    const qs = this.#w;
    this.#w = true;
    yield* fG({ self: this }, function* () {
      yield* this.#c(
        (C) =>
          fG({ self: this }, function* () {
            yield* this.#L(C, this.#B(fP) ?? fP).pipe(
              dP((i6) =>
                fG({ self: this }, function* () {
                  const fk = i6.cause;
                  const kS = this.#B(qr);
                  if (kS) yield* this.#L(C, kS);
                  else yield* this.#am(C);
                  return yield* jm(fk);
                }),
              ),
            );
          }),
        false,
      );
      this.#v = fP;
    }).pipe(
      dP((i7) =>
        fG({ self: this }, function* () {
          const fl = i7.cause;
          this.#w = qs;
          this.#p();
          return yield* jm(fl);
        }),
      ),
    );
  });

  readonly screenshot = cp(function* (this: BrowserCdpEngine, b1?: e5, br?: number, nA = false) {
    return yield* this.#c((D) =>
      fG({ self: this }, function* () {
        const hr = b1 ? yield* this.#aA(D, b1, br) : undefined;
        const fQ = this.#B(this.#v);
        const iu = !fQ || fQ.viewport.mode === "fill";
        let jD: { width: number; height: number } | undefined;
        if (iu || (nA && !hr)) {
          const cy = yield* gz(D);
          const dl = yield* D("Runtime.evaluate", {
            expression: f0("innerViewport"),
            contextId: cy,
            returnByValue: true,
          });
          const lL = eV("screenshotViewportMeasurement", {
            result: dl,
          });
          jD = { width: lL.width, height: lL.height };
          const qt = lL.scale;
          if (iu) yield* D("Emulation.setDeviceMetricsOverride", { ...jD, deviceScaleFactor: qt, mobile: false });
        }
        if (hr) {
          const j4 = eV("screenshotClipSize", {
            clip: hr,
            zoom: this.#a.getZoomFactor(),
          });
          jD = { width: j4.width, height: j4.height };
        }
        return yield* fG({ self: this }, function* () {
          const lM = yield* kt(() => this.#a.capturePage(hr));
          const j5 = lM.getSize();
          if (
            !hT("imageNeedsResize", {
              cssPixels: nA,
              cssSize: jD ?? null,
              width: j5.width,
              height: j5.height,
            }) ||
            !jD
          ) {
            return lM;
          }
          return lM.resize({ ...jD, quality: "good" });
        }).pipe(
          fs(
            fG({ self: this }, function* () {
              if (iu) yield* D("Emulation.clearDeviceMetricsOverride");
            }).pipe(hS),
          ),
        );
      }),
    );
  });

  readonly startScreencast = cp(function* (
    this: BrowserCdpEngine,
    g0: mp,
    qu: (frame: k9) => void,
    qv?: (error: unknown) => void,
  ) {
    let lN = false;
    let kT = false;
    const nB = h7<void>();
    const nC = () => {
      kT = true;
      hk(nB, hj);
    };
    const iv = h7<void, jP>();
    const lO = () => hk(iv, hj);
    const nD = g0.viewport ? this.#d("viewViewportAdd", { viewport: { ...g0.viewport } }) : null;
    const lP = typeof nD === "number" ? nD : null;
    let nE = lP !== null;
    const nF = () => {
      if (!nE || lP === null) return false;
      nE = false;
      return this.#J("viewViewportRelease", { token: lP });
    };
    let lQ = g0.watchDialogs === true;
    if (lQ) this.#P += 1;
    const qw = () => {
      if (!lQ) return;
      lQ = false;
      this.#P -= 1;
    };
    let nG = 0;
    const nH = oK<Omit<k9, "sequence">>((iw) => {
      nG += 1;
      qu({ ...iw, sequence: nG });
    });
    const g1 = (_event: unknown, hH: string, f5?: f$ | unknown, aC?: string) => {
      if (hH !== "Page.screencastFrame" || !g2(f5)) return;
      const ix = eV("screencastFrame", {
        params: f5,
      });
      void this.#a.debugger
        .sendCommand("Page.screencastFrameAck", { sessionId: ix.frameSessionId }, aC || undefined)
        .catch(() => undefined);
      if (!ix.data) return;
      nH.offer({
        image: Buffer.from(ix.data, "base64"),
        width: ix.width,
        height: ix.height,
      });
    };
    const lR = yield* c2.forkIn(
      fG({ self: this }, function* () {
        yield* fG({ self: this }, function* () {
          while (!kT) {
            const nI = h7<void>();
            const nJ = () => {
              hk(nI, hj);
            };
            yield* this.#c(
              (E) =>
                fG({ self: this }, function* () {
                  this.#a.debugger.on("message", g1);
                  this.#a.debugger.on("detach", nJ);
                  yield* fG({ self: this }, function* () {
                    yield* E("Page.startScreencast", jo("screencastStartParams", { options: g0 }));
                    lN = true;
                    lO();
                    const nK = c2.raceFirst(iK(nB), iK(nI));
                    const kU = g0.onPageCopy;
                    yield* kU ? c2.raceFirst(nK, pn(E, kU)) : nK;
                  }).pipe(
                    fs(
                      fG({ self: this }, function* () {
                        this.#a.debugger.off("message", g1);
                        this.#a.debugger.off("detach", nJ);
                        if (!kT) return;
                        yield* E("Page.stopScreencast").pipe(eq);
                        if (!nF()) return;
                        const fR = this.#B(this.#v);
                        yield* (fR ? this.#L(E, fR) : this.#am(E)).pipe(eq);
                      }).pipe(hS),
                    ),
                  );
                }),
              false,
            );
          }
        }).pipe(
          fs(
            g3(() => {
              nH.stop();
              nF();
              qw();
            }),
          ),
        );
      }).pipe(
        dP((fm) =>
          g3(() => {
            if (!lN) hk(iv, iJ(fm));
            else if (!kT) qv?.(fm.cause);
          }),
        ),
      ),
      this.#Y,
      { startImmediately: true },
    );
    lR.addObserver(() => {
      if (!lN) hk(iv, iJ(cr("tabClosed")));
    });
    yield* iK(iv).pipe(
      c2.onInterrupt(() =>
        fG(function* () {
          nC();
          yield* mj.interrupt(lR);
        }),
      ),
    );
    return () =>
      fG(function* () {
        nC();
        yield* mj.await(lR);
      });
  });

  readonly dispatchViewportInput = cp(function* (this: BrowserCdpEngine, dO: mr) {
    yield* this.#c(
      (F) =>
        fG({ self: this }, function* () {
          if (dO.type === "paste") {
            const g6 = yield* this.#T(F);
            const dm = yield* F(
              "Runtime.evaluate",
              {
                expression: `(${pd})(${iL(dO.text)})`,
                contextId: g6.contextId,
                returnByValue: true,
              },
              g6.sessionId,
            );
            if (gT(dm.result)?.value !== false) yield* F("Input.insertText", { text: dO.text });
            return;
          }
          if (dO.type === "cut") {
            const g7 = yield* this.#T(F);
            yield* F(
              "Runtime.evaluate",
              {
                expression: `(${pc})(${iL(dO.text)})`,
                contextId: g7.contextId,
                returnByValue: true,
              },
              g7.sessionId,
            );
            return;
          }
          if (dO.type === "key") {
            yield* F(
              "Input.dispatchKeyEvent",
              mm("key", {
                key: dO.key,
                code: dO.code,
                action: dO.action,
                text: dO.text,
                modifiers: dO.modifiers,
                platform: process.platform,
              }),
            );
            return;
          }
          if (dO.action === "wheel") {
            yield* F("Input.dispatchMouseEvent", {
              type: "mouseWheel",
              x: dO.x,
              y: dO.y,
              deltaX: dO.deltaX,
              deltaY: dO.deltaY,
              modifiers: dO.modifiers,
            });
            return;
          }
          const lS = this.#Z("viewportMouseUpdate", {
            action: dO.action,
            x: dO.x,
            y: dO.y,
            button: dO.button,
          });
          const qx = pi(lS.held);
          yield* F(
            "Input.dispatchMouseEvent",
            mm("mouse", {
              action: dO.action,
              x: dO.x,
              y: dO.y,
              button: dO.button,
              clickCount: dO.clickCount,
              modifiers: dO.modifiers,
              held: qx,
            }),
          ).pipe(
            fs(
              g3(() => {
                this.#d("viewPressClear");
              }),
            ),
          );
        }),
      dO.type === "paste" || dO.type === "cut",
    );
  });

  viewPress() {
    return mG(this.#d("viewPressGet")) ?? null;
  }

  readonly viewportSelectionText = cp(function* (this: BrowserCdpEngine, qy: number) {
    return yield* this.#c((G) =>
      fG({ self: this }, function* () {
        const g8 = yield* this.#T(G);
        const dn = yield* G(
          "Runtime.evaluate",
          { expression: `(${pb})(${qy})`, contextId: g8.contextId, returnByValue: true },
          g8.sessionId,
        );
        const c$ = gT(dn.result)?.value;
        return c$ === null ? null : jl(c$);
      }),
    );
  });

  readonly clickTargetAt = cp(function* (this: BrowserCdpEngine, x: number, y: number, qz: boolean) {
    const lT = this.#c((H) => oU(H, (g9) => mH(this.#d("targetSessionLookup", { frameId: g9 }))?.sessionId, x, y, qz));
    const b2 = yield* lT.pipe(
      c2.timeoutOption(oT),
      dP(() => eD(k4.none())),
    );
    return k4.getOrNull(b2);
  });

  readonly #T = cp(function* (this: BrowserCdpEngine, I: d5) {
    let aD: string | undefined;
    let cz = yield* gz(I);
    for (let j6 = 0; j6 < mC; j6 += 1) {
      const qA = yield* I("Runtime.evaluate", { expression: pa, contextId: cz, returnByValue: false }, aD);
      const c7 = gj("callResultObjectId", { response: qA });
      if (!c7) break;
      const gq = yield* I("DOM.describeNode", { objectId: c7 }, aD);
      yield* I("Runtime.releaseObject", { objectId: c7 }, aD).pipe(eq);
      const ha = jl(gT(gq.node)?.frameId);
      if (!ha) break;
      const b3 = mH(this.#d("targetSessionLookup", { frameId: ha }));
      if (b3) {
        aD = b3.sessionId;
        cz = yield* gz(I, aD);
      } else cz = yield* oy(I, ha, aD);
    }
    return { contextId: cz, sessionId: aD };
  });

  readonly #an = cp(function* (this: BrowserCdpEngine, J: d5, dy: number, aE: string | undefined, i8: string[]) {
    for (const hb of i8) {
      const cA = yield* oy(J, hb, aE).pipe(dP(() => eD(undefined)));
      if (cA === undefined) continue;
      const kV = yield* this.#b(J, dy, f0("ownerDocument"), [], aE, cA).pipe(dP(() => eD(false)));
      if (kV === true) return { frameId: hb, contextId: cA };
    }
    return undefined;
  });

  readonly #ap = cp(function* (
    this: BrowserCdpEngine,
    K: d5,
    bM: { backendNodeId: number; sessionId: string | undefined; contextId: number },
  ) {
    const a4 = yield* K(
      "DOM.resolveNode",
      { backendNodeId: bM.backendNodeId, executionContextId: bM.contextId },
      bM.sessionId,
    );
    const c8 = gj("resolveObjectId", { response: a4 });
    if (!c8) return undefined;
    return yield* fG(function* () {
      const dp = yield* K(
        "Runtime.callFunctionOn",
        { objectId: c8, functionDeclaration: fr("fileInput"), returnByValue: false },
        bM.sessionId,
      );
      const h_ = gj("callResultObjectId", { response: dp });
      if (gT(dp.exceptionDetails) || !h_) return undefined;
      const gr = yield* K("DOM.describeNode", { objectId: h_ }, bM.sessionId).pipe(
        fs(K("Runtime.releaseObject", { objectId: h_ }, bM.sessionId).pipe(eq)),
      );
      const dz = iM("nodeBackendNodeId", { response: gr });
      return dz ? { backendNodeId: dz, sessionId: bM.sessionId, contextId: bM.contextId } : undefined;
    }).pipe(fs(K("Runtime.releaseObject", { objectId: c8 }, bM.sessionId).pipe(eq)));
  });

  readonly #K = cp(function* (this: BrowserCdpEngine, L: d5, dA: number, aF: string | undefined) {
    const i9 = mu(yield* L("Page.getFrameTree", {}, aF));
    return (yield* this.#an(L, dA, aF, i9))?.contextId;
  });

  readonly #_ = cp(function* (this: BrowserCdpEngine, M: d5, dB: number, aG: string | undefined) {
    const iy: Array<{ backendNodeId: number; sessionId: string | undefined; contextId: number }> = [];
    let bN = { backendNodeId: dB, sessionId: aG };
    for (let j7 = 0; j7 <= mC; j7 += 1) {
      const ja = mu(yield* M("Page.getFrameTree", {}, bN.sessionId));
      const hc = yield* this.#an(M, bN.backendNodeId, bN.sessionId, ja);
      if (!hc) break;
      const { frameId: hd } = hc;
      iy.push({ ...bN, contextId: hc.contextId });
      if (hd === ja[0] && bN.sessionId === undefined) return iy;
      const nL = this.#Z("focusChainOwners", {
        frameId: hd,
        rootFrameId: ja[0] ?? null,
        currentSessionId: bN.sessionId ?? null,
      }).owners;
      const qB = Array.isArray(nL) ? nL.map((eQ) => (hg(eQ) ? eQ : undefined)) : [];
      let gO: typeof bN | undefined;
      for (const nM of qB) {
        const h$ = yield* M("DOM.getFrameOwner", { frameId: hd }, nM).pipe(dP(() => eD(undefined)));
        const nN = mv(h$?.backendNodeId);
        if (nN) {
          gO = { backendNodeId: nN, sessionId: nM };
          break;
        }
      }
      if (!gO) break;
      bN = gO;
    }
    return yield* eE(k2("error.backend.browserTypingFocusMoved"));
  });

  readonly #$ = cp(function* (
    this: BrowserCdpEngine,
    N: d5,
    iz: ReadonlyArray<{ backendNodeId: number; sessionId: string | undefined; contextId: number }>,
    hI: string,
  ) {
    for (const lU of iz) {
      const qC = yield* this.#b(N, lU.backendNodeId, o9, [], lU.sessionId, lU.contextId).pipe(dP(() => eD(false)));
      if (qC !== true) return yield* eE(hI);
    }
  });

  #aa(O: d5, dC: number, qD: number, aH: string | undefined, cB?: number) {
    return {
      keyArrived: this.#b(O, dC, o4, [qD], aH, cB).pipe(
        c2.map((qE) => qE !== false),
        dP(() => eD(true)),
      ),
      saveText: this.#b(O, dC, o5, [], aH, cB).pipe(c2.asVoid),
    };
  }

  releaseViewButton() {
    this.#d("releaseViewButton");
  }

  #ae(aI: string | undefined) {
    return mG(this.#d("pointerIn", { sessionId: aI ?? null }));
  }

  readonly navigate = cp(function* (this: BrowserCdpEngine, lV: string) {
    yield* this.#c(
      (P) =>
        fG({ self: this }, function* () {
          yield* P("Network.enable");
          yield* P("Network.setCacheDisabled", { cacheDisabled: true });
          yield* fG({ self: this }, function* () {
            const dq = yield* P("Page.navigate", { url: lV });
            const nO = gj("navigationError", { result: dq });
            if (nO) return yield* cr("navigationFailed", { errorText: nO });
            yield* mw(this.#a, kx);
          }).pipe(
            fs(
              fG({ self: this }, function* () {
                yield* P("Network.setCacheDisabled", { cacheDisabled: false }).pipe(eq);
                yield* P("Network.disable").pipe(eq);
              }).pipe(hS),
            ),
          );
        }),
      false,
    );
  });

  readonly destroy = cp(function* (this: BrowserCdpEngine) {
    this.#r = true;
    yield* mk.close(this.#Y, mi.void);
    this.#w = false;
    this.#j = null;
    this.#q = false;
    clearImmediate(this.#x);
    this.#x = undefined;
    this.#A();
    if (this.#G) this.#R = true;
    this.#a.emit(jR);
    this.#d("targetSessionsClear");
    this.#d("clearReferences");
    this.#y = undefined;
    this.#d("uploadClear");
  });

  readonly waitFor = cp(function* (this: BrowserCdpEngine, gs: mz<"BrowserCdpEngineWaitForCondition", [e5]>, f8 = kx) {
    if (this.#ai(gs.text, gs.url)) return yield* cr("waitCardName");
    if (this.#g.documentSecretShown && (gs.text || gs.url)) {
      return yield* cr("waitSecretDocument");
    }
    yield* this.#c((Q) =>
      fG({ self: this }, function* () {
        const bs = eW() + ks(f8, 1, kx);
        const fS = () =>
          fG({ self: this }, function* () {
            let jE = true;
            if (gs.url) jE &&= this.#a.getURL().includes(gs.url);
            const dY = gs.text;
            if (dY) jE &&= yield* ot(Q, this.#n(), dY, bs);
            const lW = gs.target ? hl("waitConditionTarget", { target: gs.target }) : null;
            const b4: e5 | undefined =
              g2(lW) && gs.target
                ? { ...gs.target, ...(typeof lW.nth === "number" ? { nth: lW.nth } : {}) }
                : gs.target;
            if (b4) {
              yield* this.#s(Q, b4, bs, true, false).pipe(
                dP(() =>
                  g3(() => {
                    jE = false;
                  }),
                ),
              );
            }
            if (gs.state === "load") jE &&= !this.#a.isLoading();
            if (gs.state === "domcontentloaded") {
              const cC = yield* gz(Q);
              const dr = yield* Q("Runtime.evaluate", {
                expression: f0("documentReady"),
                contextId: cC,
                returnByValue: true,
              });
              jE &&= gT(dr.result)?.value === true;
            }
            return jE;
          });
        while (true) {
          if (yield* fS()) {
            if (gs.state !== "dom-quiet") return;
            yield* mL(Q, this.#n(), bs - eW()).pipe(
              dP((hJ) =>
                c3(() => {
                  const fn = hJ.cause;
                  if (fn instanceof Error && fn.message === fH("domNotQuiet")) {
                    throw new Error(fH("waitTimedOut"));
                  }
                  throw fn;
                }),
              ),
            );
            if (yield* fS()) return;
          }
          const nP = bs - eW();
          if (nP <= 0) return yield* cr("waitTimedOut");
          yield* pt(this.#a, jn(nP, 500));
        }
      }),
    );
  });

  readonly evaluate = cp(function* (this: BrowserCdpEngine, kW: string, qF = true, f9 = mA, qG = false, qH = mB) {
    return yield* this.#c((R) =>
      fG({ self: this }, function* () {
        const ds = yield* R("Runtime.evaluate", {
          expression: kW,
          awaitPromise: qF,
          returnByValue: true,
          userGesture: true,
          timeout: ks(f9, 1, kx),
          disableBreaks: true,
        });
        try {
          iL(ds);
        } catch {
          return yield* cr("evaluationNotSerializable");
        }
        const lX = eV("evaluateResult", {
          result: ds,
          undefinedAsNull: qG,
          maxBytes: qH,
          browserValueTooLarge: oV,
        });
        if (lX.ok !== true) {
          return yield* eE(lX.error ?? fH("evaluationNotSerializable"));
        }
        return yield* c3(() => le(iL(lX.value)));
      }),
    );
  });

  readonly settle = cp(function* (this: BrowserCdpEngine, ga = mA, iA = eW()) {
    const bu = eW() + ga;
    yield* this.#c((S) =>
      fG({ self: this }, function* () {
        while (true) {
          const hK = this.#f;
          if (this.#a.isLoading()) yield* this.#aB(bu);
          const [qI] = yield* hi(
            [pq(S, this.#n(), jn(bu - eW(), 1_500)), this.#aC(iA, bu)],

            { concurrency: "unbounded" },
          );
          const qJ = yield* mL(S, this.#n(), jn(bu - eW(), 1_500), {
            contexts: qI,
            floorMs: this.#aD(iA),
            replaced: () => hK !== this.#f || !this.#C(),
          }).pipe(
            c2.as(true),
            dP((hL) =>
              c3(() => {
                const fo = hL.cause;
                const nQ = eV("settleQuietCatch", {
                  message: fo instanceof Error ? fo.message : "",
                  navigationChanged: hK !== this.#f,
                  documentReady: this.#C(),
                });
                if (nQ.handled === true) return nQ.value === true;
                throw fo;
              }),
            ),
          );
          const qK = yield* c3(() => hK !== this.#f && !this.#C());
          if (eW() >= bu || (qJ && !qK)) return;
        }
      }),
    );
  });

  #C() {
    return this.#U === this.#h || !this.#a.isLoading();
  }

  #aB(bv: number) {
    return fG({ self: this }, function* () {
      if (this.#C()) return;
      const iB = yield* ps(this.#a, lf(1, bv - eW()), () => this.#C());
      if (!iB) yield* mw(this.#a, 1);
    });
  }

  #aC(iC: number, bw: number) {
    return fG({ self: this }, function* () {
      const lY = jn(bw, eW() + o0);
      while (!this.#aE(iC, lY)) yield* kv(o1);
    });
  }

  #aD(iD: number) {
    if (this.#a.isDestroyed()) return 0;
    const { changedAt: qL } = this.#E.state(this.#a.id, iD);
    return iM("requestQuietFloor", { now: eW(), changedAt: qL });
  }

  #aE(iE: number, lZ: number) {
    const nR = eW();
    if (nR >= lZ || this.#e || this.#a.isDestroyed()) return true;
    const gP = this.#E.state(this.#a.id, iE);
    return gP.pending === 0 && nR - gP.changedAt >= o$;
  }

  readonly stopLoading = cp(function* (this: BrowserCdpEngine) {
    yield* oI(this.#a);
  });

  readonly highlight = cp(function* (this: BrowserCdpEngine, b5: e5) {
    yield* this.#c((U) =>
      fG({ self: this }, function* () {
        const a5 = yield* this.#m(U, b5);
        yield* U("Overlay.enable", {}, a5.sessionId);
        yield* U("Overlay.highlightNode", jo("highlightParams", { backendNodeId: a5.backendNodeId }), a5.sessionId);
        this.#y = a5.sessionId;
      }),
    );
  });

  readonly hideHighlight = cp(function* (this: BrowserCdpEngine) {
    const aJ = this.#y;
    this.#y = undefined;
    yield* this.#c((V) => V("Overlay.hideHighlight", {}, aJ).pipe(c2.asVoid));
  });

  readonly #m = cp(function* (
    this: BrowserCdpEngine,
    W: d5,
    b6: e5,
    bx?: number,
  ): c2.fn.Return<{ backendNodeId: number; sessionId?: string | undefined }, jP> {
    const a6 = yield* this.#s(W, b6, bx);
    if (!a6.backendNodeId) return yield* cr("requiresElementTarget");
    return {
      backendNodeId: a6.backendNodeId,
      ...(a6.sessionId === undefined ? {} : { sessionId: a6.sessionId }),
    };
  });

  readonly #s = cp(function* (
    this: BrowserCdpEngine,
    X: d5,
    b7: e5,
    by?: number,
    qM = false,
    nS = true,
    qN = false,
  ): c2.fn.Return<{ backendNodeId?: number; sessionId?: string | undefined; x: number; y: number }, jP> {
    const qO = this.#ai(
      b7.kind === "role" ? b7.name : undefined,
      b7.kind === "text" ? b7.text : undefined,
      b7.kind === "css" ? b7.selector : undefined,
    );
    const nT = hl("targetAccess", {
      cardNames: qO,
      documentSecretShown: this.#g.documentSecretShown,
      target: b7,
    });
    if (hg(nT)) return yield* eE(nT);
    if (b7.kind === "point") {
      const jc = yield* X("Page.getLayoutMetrics");
      const fp = eV("pointTarget", { target: b7, metrics: jc });
      if (fp.ok !== true || typeof fp.x !== "number" || typeof fp.y !== "number") {
        return yield* eE(fp.error ?? fH("requiresElementTarget"));
      }
      return { x: fp.x, y: fp.y };
    }
    if (b7.kind === "ref") {
      const cm = eV("referenceTargetPlan", {
        revision: b7.revision,
        ref: b7.ref,
      });
      const hs = mI(cm.record);
      if (cm.ok !== true || !hs) {
        return yield* eE(cm.error ?? fH("referenceUnavailable"));
      }
      const aL = typeof cm.sessionId === "string" ? cm.sessionId : undefined;
      if (by !== undefined) {
        yield* c3(() => fa(by));
        const cD = hs.ownFrame ? yield* this.#K(X, hs.backendNodeId, aL).pipe(dP(() => eD(undefined))) : undefined;
        const jd =
          hs.ownFrame && cD === undefined
            ? null
            : yield* this.#af(X, hs.backendNodeId, aL, hs.drawnOnly, cD).pipe(dP(() => eD(null)));
        yield* c3(() => fa(by));
        const h0 = hl("referenceChanged", { current: jd, record: hs });
        if (hg(h0)) return yield* eE(h0);
      }
      return { backendNodeId: hs.backendNodeId, ...(aL === undefined ? {} : { sessionId: aL }), x: 0, y: 0 };
    }
    const he = b7.nth === undefined ? k6 : b7.nth + 1;
    if (b7.kind === "css") {
      const fT: Array<{ objectId: string; sessionId?: string | undefined; targetId?: string | undefined }> = [];
      const l_ = () =>
        hi(
          fT.map((gc) => jQ(X("Runtime.releaseObject", { objectId: gc.objectId }, gc.sessionId))),
          {
            concurrency: "unbounded",
          },
        );
      yield* fG({ self: this }, function* () {
        for (const d$ of this.#n(kw)) {
          const h1 = yield* c4(X, b7.selector, d$.sessionId, he).pipe(jO(d$.sessionId, []));
          for (const c9 of h1) {
            fT.push({
              objectId: c9,
              ...(d$.sessionId === undefined ? {} : { sessionId: d$.sessionId }),
              ...(d$.targetId === undefined ? {} : { targetId: d$.targetId }),
            });
          }
          if (fT.length >= he) break;
        }
      }).pipe(
        dP((je) =>
          fG(function* () {
            yield* l_();
            return yield* jm(je.cause);
          }),
        ),
      );
      if (b7.nth !== undefined) {
        const cn: {
          r: Array<{ objectId: string; sessionId?: string | undefined }>;
          k: typeof fT;
          s: number | null;
        } = fI("K", { m: fT, n: b7.nth });
        yield* hi(
          cn.r.map((gd) => jQ(X("Runtime.releaseObject", { objectId: gd.objectId }, gd.sessionId))),
          {
            concurrency: "unbounded",
          },
        );
        fT.splice(0, fT.length, ...cn.k);
        if (cn.s !== null) return yield* eE(po(b7, cn.s));
      }
      if (fT.length > 1) {
        const jG = fH("cssAmbiguous", {
          count: jn(fT.length, k6),
          selector: b7.selector,
        });
        if (!nS) {
          yield* l_();
          return yield* eE(jG);
        }
        const gt: Array<k7 | undefined> = yield* c2
          .forEach(fT.slice(0, k6), (ge) => mK(X, ge.objectId, ge, "").pipe(dP(() => eD(undefined))))
          .pipe(fs(l_()));
        const jf = gt.flatMap((eX, eR) => (eX ? [{ candidate: eX, index: eR }] : []));
        return yield* this.#ao(
          X,
          jG,
          jf.map(({ candidate: eY }) => eY),
          by,
          jf.map(({ index: eS }) => eS),
        );
      }
      const gb = fT[0];
      if (!gb) return yield* cr("cssNoMatch", { selector: b7.selector });
      return yield* fG({ self: this }, function* () {
        const gu = yield* X("DOM.describeNode", { objectId: gb.objectId, depth: 0 }, gb.sessionId);
        const dE = iM("nodeBackendNodeId", { response: gu });
        if (!dE) return yield* cr("cssResolveFailed", { selector: b7.selector });
        return { backendNodeId: dE, ...(gb.sessionId === undefined ? {} : { sessionId: gb.sessionId }), x: 0, y: 0 };
      }).pipe(
        fs(
          fG({ self: this }, function* () {
            yield* X("Runtime.releaseObject", { objectId: gb.objectId }, gb.sessionId).pipe(eq);
          }).pipe(hS),
        ),
      );
    }
    const hM = this.#f;
    const gQ: k7[] = [];
    const jb = new Set<string>();
    const nU = (d0: k8, nW: Extract<e5, { kind: "text" }>, qP: boolean) =>
      fG(function* () {
        const jg = yield* c5(X, d0, nW, by, he, qP).pipe(jO(d0.sessionId, []));
        yield* fG(function* () {
          for (const da of jg) {
            const eZ = yield* mK(X, da, d0, nW.text).pipe(jO(d0.sessionId, undefined));
            if (!eZ) continue;
            const fU = `${d0.targetId ?? "main"}:${eZ.backendNodeId}`;
            if (jb.has(fU)) continue;
            jb.add(fU);
            gQ.push(eZ);
            if (gQ.length >= he) break;
          }
        }).pipe(
          fs(
            fG(function* () {
              yield* hi(
                jg
                  .map((db: string) => X("Runtime.releaseObject", { objectId: db }, d0.sessionId).pipe(eq))
                  .map((j8) => jQ(j8)),
                { concurrency: "unbounded" },
              );
            }).pipe(hS),
          ),
        );
      });
    for (const d1 of this.#n(kw)) {
      for (const e_ of yield* c6(X, d1, b7, qM, by, he).pipe(jO(d1.sessionId, []))) {
        const fV = `${d1.targetId ?? "main"}:${e_.backendNodeId}`;
        if (jb.has(fV)) continue;
        jb.add(fV);
        gQ.push(e_);
        if (gQ.length >= he) break;
      }
      if (gQ.length >= he) break;
      if (b7.kind === "text") yield* nU(d1, b7, false);
      if (gQ.length >= he) break;
    }
    const nV = qN && b7.kind === "text" && gQ.length === 0;
    if (nV) {
      for (const d2 of this.#n(kw)) {
        yield* nU(d2, b7, true);
        if (gQ.length >= he) break;
      }
    }
    if (hM !== this.#f) return yield* cr("semanticNavigated");
    const jF = eV("semanticSelectionPlan", {
      candidates: gQ,
      described: la(b7),
      nthPresent: b7.nth !== undefined,
      nth: b7.nth ?? 0,
      describeAmbiguity: nS,
      plainTextMatched: nV,
    });
    if (jF.action === "error") {
      return yield* eE(jF.error ?? fH("noElementMatches", { described: la(b7) }));
    }
    if (jF.action === "ambiguous") {
      const jH = jF.summary ?? "";
      return yield* this.#ao(X, jH, gQ, by, undefined, jF.refHint === true);
    }
    const dt = jF.result ?? {};
    const dD = dt.backendNodeId ?? 0;
    const aK = dt.sessionId;
    return { backendNodeId: dD, ...(aK === undefined ? {} : { sessionId: aK }), x: 0, y: 0 };
  });

  readonly #ao = cp(function* (
    this: BrowserCdpEngine,
    Y: d5,
    jI: string,
    gR: readonly k7[],
    bz?: number,
    qQ?: readonly number[],
    qR = true,
  ): c2.fn.Return<never, jP> {
    const fW = (e$: k7) => `${e$.targetId ?? "main"}:${e$.backendNodeId}`;
    const nX = new Map<string, ou>();
    for (const aM of new Set(gR.map((e0) => e0.sessionId))) {
      if (bz !== undefined && eW() >= bz) break;
      const kX = gR.filter((e1) => e1.sessionId === aM);
      const gv = yield* c7(
        Y,
        aM,
        kX.map((e2) => e2.backendNodeId),
      ).pipe(dP(() => eD([])));
      kX.forEach((e3, eT) => {
        const dZ = gv[eT];
        if (dZ) nX.set(fW(e3), dZ);
      });
    }
    const nY = this.#d("lastRevision");
    const jJ = typeof nY === "number" ? nY : null;
    const qS = jS(this.#d("referenceRefs"));
    const { value: hN } = hv("ambiguousMessage", {
      summary: jI,
      candidates: gR,
      texts: [...nX.entries()],
      revision: jJ,
      refs: qS,
      positions: qQ ?? null,
      refHint: qR,
    });
    const [qT] = yield* this.#g.textAsync([hN]);
    return yield* eE(qT ?? hN);
  });

  readonly #af = cp(function* (this: BrowserCdpEngine, Z: d5, dF: number, aN?: string, l$ = false, cE?: number) {
    const [hO, qU, nZ] = yield* hi(
      [
        Z("DOM.describeNode", { backendNodeId: dF, depth: 0 }, aN),
        Z("Accessibility.getPartialAXTree", { backendNodeId: dF, fetchRelatives: false }, aN),
        this.#b(Z, dF, fr("elementVisibility"), [l$], aN, cE),
      ],

      { concurrency: "unbounded" },
    );
    const iF = eV("targetFingerprintInputs", {
      description: hO,
      backendNodeId: dF,
      partialAxTree: qU,
      pageState: g2(nZ) ? nZ : null,
    });
    const { node: bO, visibleText: n_ } = iF;
    const j9 = eV("targetFingerprintFinish", {
      node: bO,
      ax: iF.ax ?? null,
      visibleText: n_,
      visible: iF.visible === true,
      drawnOnly: l$,
      nativeIdentity: null,
    });
    return {
      role: j9.role ?? "",
      name: j9.name ?? "",
      tag: j9.tag ?? "",
      visibleText: j9.visibleText ?? "",
      visible: j9.visible === true,
    };
  });

  readonly #z = cp(function* (
    this: BrowserCdpEngine,
    $: d5,
    b8: e5,
    kY: boolean,
    l1 = true,
    bA?: number,
  ): c2.fn.Return<{ x: number; y: number; sessionId?: string | undefined }, jP> {
    const a7 = yield* this.#s($, b8, bA);
    yield* c3(() => fa(bA));
    if (!a7.backendNodeId) return { x: a7.x, y: a7.y };
    return yield* this.#u($, a7.backendNodeId, kY, a7.sessionId, l1);
  });

  readonly #u = cp(function* (
    this: BrowserCdpEngine,
    aa: d5,
    dG: number,
    kZ: boolean,
    aO?: string,
    l2 = true,
  ): c2.fn.Return<{ x: number; y: number; sessionId?: string | undefined }, jP> {
    if (l2) yield* aa("DOM.scrollIntoViewIfNeeded", { backendNodeId: dG }, aO);
    const l3 = yield* aa("DOM.getBoxModel", { backendNodeId: dG }, aO);
    const l4 = gT(l3.model);
    const qW = Array.isArray(l4?.content) ? l4.content.filter(oz) : [];
    if (qW.length < 8) return yield* cr("elementNoBounds");
    const jh = yield* aa("Page.getLayoutMetrics", {}, aO);
    const k_ = hv("elementPoints", { model: l4, metrics: jh, hitTest: kZ });
    if (!k_.ok) return yield* eE(k_.error);
    const n$ = aO === undefined ? {} : { sessionId: aO };
    if (!kZ) return { ...k_.center, ...n$ };
    let k$ = 0;
    for (const fq of k_.points) {
      const qY = yield* aa("DOM.getNodeForLocation", { x: fq.hitX, y: fq.hitY, includeUserAgentShadowDOM: true }, aO);
      const l5 = mv(qY.backendNodeId);
      if (l5 && (yield* pp(aa, l5, dG, aO))) return { x: fq.x, y: fq.y, ...n$ };
      k$ ||= l5;
    }
    if (!k$) return yield* cr("elementNoPoint");
    const qX = yield* aa("DOM.describeNode", { backendNodeId: k$, depth: 0 }, aO);
    const bP = gT(qX.node);
    const ka = jl(bP?.nodeName).toLowerCase() || "element";
    return yield* cr("targetCovered", { name: ka, blockerId: k$ });
  });

  readonly #aA = cp(function* (this: BrowserCdpEngine, ab: d5, b9: e5, bB?: number) {
    const a8 = yield* this.#m(ab, b9, bB);
    if (a8.sessionId !== undefined) return yield* cr("elementInFrameClip");
    const { backendNodeId: dH } = a8;
    yield* ab("DOM.scrollIntoViewIfNeeded", { backendNodeId: dH });
    const l6 = yield* ab("DOM.getBoxModel", { backendNodeId: dH });
    const ji = yield* ab("Page.getLayoutMetrics", {});
    const ht = hv("elementClip", { model: gT(l6.model), metrics: ji, zoom: this.#a.getZoomFactor() });
    if (!ht.ok) return yield* eE(ht.error);
    return { x: ht.x, y: ht.y, width: ht.width, height: ht.height };
  });

  readonly #b = cp(function* (
    this: BrowserCdpEngine,
    ac: d5,
    dI: number,
    qZ: string,
    q_: unknown[],
    aP?: string,
    cF?: number,
  ) {
    const h2 = cF ?? (yield* gz(ac, aP));
    const a9 = yield* ac("DOM.resolveNode", { backendNodeId: dI, executionContextId: h2 }, aP);
    const dc = gj("resolveObjectId", { response: a9 });
    if (!dc) return yield* cr("elementDetached");
    return yield* fG({ self: this }, function* () {
      const du = yield* ac(
        "Runtime.callFunctionOn",
        {
          objectId: dc,
          functionDeclaration: qZ,
          arguments: q_.map((c0) => ({ value: c0 })),
          awaitPromise: true,
          returnByValue: true,
          userGesture: true,
        },
        aP,
      );
      const fv = eV("callNodeResult", {
        result: du,
      });
      if (fv.ok !== true) return yield* eE(fv.error ?? "Unknown page error");
      return fv.hasValue === true ? fv.value : undefined;
    }).pipe(
      fs(
        fG({ self: this }, function* () {
          yield* ac("Runtime.releaseObject", { objectId: dc }, aP).pipe(eq);
        }).pipe(hS),
      ),
    );
  });

  readonly #ay = cp(function* (this: BrowserCdpEngine, ad: d5, kb: string[], x: number, y: number, aQ?: string) {
    const h3 = yield* gz(ad, aQ);
    const h4 = yield* ad(
      "Runtime.callFunctionOn",
      {
        executionContextId: h3,
        functionDeclaration: fr("nearbySelect"),
        arguments: [{ value: kb }, { value: x }, { value: y }],
        returnByValue: false,
      },
      aQ,
    );
    const dd = gj("callResultObjectId", { response: h4 });
    if (!dd) return null;
    return yield* fG(function* () {
      const gw = yield* ad("DOM.describeNode", { objectId: dd, depth: 0 }, aQ);
      return iM("nodeBackendNodeId", { response: gw }) || null;
    }).pipe(fs(ad("Runtime.releaseObject", { objectId: dd }, aQ).pipe(eq)));
  });

  readonly #ax = cp(function* (this: BrowserCdpEngine, ae: d5, q$: number, q0: number, aR?: string) {
    const h5 = yield* gz(ae, aR);
    const l7 = yield* ae("DOM.resolveNode", { backendNodeId: q$, executionContextId: h5 }, aR);
    const l8 = gj("resolveObjectId", { response: l7 });
    if (!l8) return yield* cr("selectDetached");
    let kc = "";
    return yield* fG({ self: this }, function* () {
      const q1 = yield* ae(
        "Runtime.callFunctionOn",
        {
          objectId: l8,
          functionDeclaration: f0("optionsIndex"),
          arguments: [{ value: q0 }],
          returnByValue: false,
        },
        aR,
      );
      kc = gj("callResultObjectId", { response: q1 });
      if (!kc) return yield* cr("optionUnavailable");
      const gx = yield* ae("DOM.describeNode", { objectId: kc, depth: 0 }, aR);
      const dJ = iM("nodeBackendNodeId", { response: gx });
      if (!dJ) return yield* cr("optionDetached");
      return dJ;
    }).pipe(
      fs(
        fG({ self: this }, function* () {
          yield* hi(
            [
              kc ? ae("Runtime.releaseObject", { objectId: kc }, aR) : hj,
              ae("Runtime.releaseObject", { objectId: l8 }, aR),
            ].map((kd) => jQ(kd)),
            { concurrency: "unbounded" },
          );
        }).pipe(hS),
      ),
    );
  });

  #n(hf = o_) {
    return pj(this.#d("snapshotTargets", { limit: Number.isFinite(hf) ? hf : null }));
  }

  readonly #c = cp(function* <T>(
    this: BrowserCdpEngine,
    ke: (af: d5) => c2.Effect<T, jP>,
    q2 = true,
  ): c2.fn.Return<T, jP> {
    if (this.#r || this.#l || this.#a.isDestroyed()) return yield* cr("tabClosed");
    if (this.#a.isCrashed()) return yield* cr("pageStopped");
    if (!this.#a.debugger.isAttached()) {
      yield* c3(() => this.#a.debugger.attach("1.3"));
      this.#k = true;
    }
    this.#o += 1;
    const af: d5 = (hP, f6 = {}, aS) =>
      fG({ self: this }, function* () {
        const dv = yield* kt(() => this.#a.debugger.sendCommand(hP, f6, aS)).pipe(
          lc((hQ) =>
            g3(() => {
              if (aS !== undefined && oB(hQ)) this.#ac(aS);
            }),
          ),
        );
        if (!g2(dv)) return yield* cr("cdpInvalidResult", { method: hP });
        return dv;
      });
    return yield* fG({ self: this }, function* () {
      const co = eV("leasePlan", {
        dialogsWatching: this.#i.size > 0 || this.#P > 0,
        ownsDebugger: this.#k,
        pageEnabled: this.#Q,
        attachFrames: q2,
        location: this.#j,
        locationApplied: this.#q,
        defaultAccuracy: oX,
      });
      if (co.enablePage === true) {
        yield* af("Page.enable");
        this.#Q = true;
      }
      yield* af("Emulation.setFocusEmulationEnabled", { enabled: true });
      if (co.autoAttach) yield* af("Target.setAutoAttach", co.autoAttach).pipe(eq);
      const fX = this.#B(this.#v);
      if (fX) yield* this.#L(af, fX);
      if (co.geolocation) {
        yield* af("Emulation.setGeolocationOverride", co.geolocation);
        this.#q = true;
      }
      return yield* ke(af);
    }).pipe(
      fs(
        g3(() => {
          this.#o -= 1;
          this.#p();
          this.#aF();
        }),
      ),
    );
  });

  #aF() {
    if (!this.#M || this.#o > 0) return;
    setImmediate(() => {
      if (!this.#M || !this.#al()) return;
      void this.#a.debugger.sendCommand("Emulation.setFocusEmulationEnabled", { enabled: false }).catch(() => {});
    });
  }

  #al() {
    if (!this.#k || this.#o > 0 || this.#r || this.#l) return false;
    return !this.#a.isDestroyed() && this.#a.debugger.isAttached();
  }

  #A() {
    if (!this.#k) return;
    this.#k = false;
    this.#ad();
    if (this.#l || this.#a.isDestroyed() || !this.#a.debugger.isAttached()) return;
    this.#a.debugger.detach();
  }

  #ad() {
    this.#q = false;
    this.#d("targetSessionsClear");
    this.#y = undefined;
    this.#Q = false;
    if (this.#e) {
      this.#e = undefined;
      this.#t();
    }
  }

  readonly #L = cp(function* (this: BrowserCdpEngine, ag: d5, fY: jM) {
    for (const iG of hv("environmentSteps", { environment: fY }).steps) yield* ag(iG.method, iG.params);
  });

  readonly #am = cp(function* (this: BrowserCdpEngine, ah: d5) {
    for (const iH of hv("environmentSteps", { environment: null }).steps) yield* ah(iH.method, iH.params);
  });

  #B(fZ: jM | null) {
    const kf = this.#d("lastViewport");
    const k0 =
      g2(kf) && typeof kf.width === "number" && typeof kf.height === "number"
        ? { width: kf.width, height: kf.height }
        : undefined;
    return !k0 || fZ?.viewport.mode === "custom" ? fZ
      : hv("appliedEnvironment", { environment: fZ, viewport: k0 }).value;
  }
}

function po(ca: e5, f_: number) {
  return fH("nthMissing", { described: la(ca), matches: f_ });
}

function kz(bC: number | undefined, jK: number, jL: number) {
  if (bC === undefined || eW() < bC) return;
  throw new Error(fH("typingTimedOut", { sent: jK, total: jL }));
}

const mK = cp(function* (
  ai: d5,
  de: string,
  kg: { sessionId?: string | undefined; targetId?: string | undefined },
  kh: string,
) {
  const gy = yield* ai("DOM.describeNode", { objectId: de, depth: 0 }, kg.sessionId);
  return fI("j", { r: gy, l: kg, n: kh }) ?? undefined;
});

const pp = cp(function* (aj: d5, e4: number, cb: number, aT?: string) {
  if (e4 === cb) return true;
  const h6 = yield* gz(aj, aT);
  const jj: string[] = [];
  return yield* fG(function* () {
    for (const dK of [cb, e4]) {
      const ba = yield* aj("DOM.resolveNode", { backendNodeId: dK, executionContextId: h6 }, aT);
      const df = gj("resolveObjectId", { response: ba });
      if (!df) return false;
      jj.push(df);
    }
    const dw = yield* aj(
      "Runtime.callFunctionOn",
      {
        objectId: jj[0],
        functionDeclaration: fr("containsCandidate"),
        arguments: [{ objectId: jj[1] }],
        returnByValue: true,
      },
      aT,
    );
    return gT(dw.result)?.value === true;
  }).pipe(
    fs(
      fG(function* () {
        yield* hi(
          jj.map((dg) => aj("Runtime.releaseObject", { objectId: dg }, aT).pipe(eq)),
          {
            concurrency: "unbounded",
          },
        );
      }).pipe(hS),
    ),
  );
});

const lg = (ak: d5, aU: string | undefined, cG: number, k1: ov, ki: number, q3 = 0) =>
  ak(
    "Runtime.evaluate",
    {
      expression: gj("domQuietScript", { mode: k1, deadlineMs: ki, floorMs: lf(0, Math.round(q3)) }),
      contextId: cG,
      awaitPromise: k1 !== "watch",
      returnByValue: true,
    },
    aU,
  );

const pq = cp(function* (al: d5, l9: k8[], gf: number) {
  if (gf <= 0) return new Map<string | undefined, number>();
  const ma = yield* hi(
    l9.map((d3) =>
      fG(function* () {
        const cH = yield* gz(al, d3.sessionId);
        yield* lg(al, d3.sessionId, cH, "watch", gf);
        const eU: [string | undefined, number] = [d3.sessionId, cH];
        return [eU];
      }).pipe(
        ld({ duration: Math.floor(gf), orElse: () => eD([]) }),
        dP(() => eD([])),
      ),
    ),
    { concurrency: "unbounded" },
  );
  return new Map(ma.flat());
});

const mL = cp(function* (am: d5, mb: k8[], gg: number, gS?: ow) {
  if (gg <= 0) return yield* cr("domNotQuiet");
  const kj = lf(1, Math.floor(gg));
  const q4 = yield* hi(
    mb.map((d4) => {
      const n0 = fG(function* () {
        const cI = yield* gz(am, d4.sessionId);
        return yield* lg(am, d4.sessionId, cI, "fresh", kj);
      });
      const n1 = gS?.contexts.get(d4.sessionId);
      const mc =
        gS === undefined || n1 === undefined
          ? n0
          : lg(am, d4.sessionId, n1, "wait", kj, gS.floorMs).pipe(dP((hR) => (gS.replaced() ? iJ(hR) : n0)));
      return mc.pipe(
        jO(d4.sessionId, { result: { type: "boolean", value: true } }),
        ld({
          duration: kj,
          orElse: () => eD({ result: { type: "boolean", value: false } }),
        }),
      );
    }),
    { concurrency: "unbounded" },
  );
  if (!hT("domQuietResultsOk", { results: q4 })) return yield* cr("domNotQuiet");
});

const pr = fr("scanSecret");

const ps = c2.fn((en: jN, gh: number, iI: () => boolean) =>
  c2.callback<boolean>((md) => {
    let kk: NodeJS.Timeout | undefined;
    const kl = () => {
      clearTimeout(kk);
      en.off("dom-ready", km);
      en.off("did-stop-loading", km);
      en.off("destroyed", n2);
    };
    const me = (c1: boolean) => {
      kl();
      md(eD(c1));
    };
    const n2 = () => me(true);
    const km = () => {
      if (en.isDestroyed() || iI()) me(true);
    };
    kk = setTimeout(() => me(false), gh);
    en.on("dom-ready", km);
    en.on("did-stop-loading", km);
    en.once("destroyed", n2);
    km();
    return g3(kl);
  }),
);

const pt = c2.fn((eo: jN, gi: number) =>
  c2.callback<void>((mf) => {
    let kn: NodeJS.Timeout;
    const ko = () => {
      clearTimeout(kn);
      eo.off("did-stop-loading", kp);
      eo.off("did-navigate-in-page", kp);
    };
    const kp = () => {
      ko();
      mf(hj);
    };
    kn = setTimeout(kp, gi);
    eo.once("did-stop-loading", kp);
    eo.once("did-navigate-in-page", kp);
    return g3(ko);
  }),
);
