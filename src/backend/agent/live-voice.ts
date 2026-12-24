import { randomUUID as bt } from "node:crypto";
import type * as n0 from "@openbot/contracts/ipc";
import { type DynamicRecord as a7, isDynamicRecord as j, isString as M } from "@openbot/contracts/runtime-values";
import {
  matchingSourceKeys as aa,
  isFixedSourceText as af,
  sourceTextValues as at,
  sourceText as k,
} from "@openbot/i18n/source";
import { createOpenBotLogger as X } from "@openbot/logging";
import { Fiber as a6, Semaphore as aS, Effect as b, Schema as bF, Deferred as p } from "effect";
import type { AgentClient as bv } from "../agent-client";
import { nativeDocument as aH, requireNative as d, nativeLibrary } from "../native-request";
import * as n1 from "../protocol";
import { type BridgeValue as bw, bridgeValue as P } from "../rust-backend";

import type {
  PendingAsk as aI,
  OpenUserLine as bu,
  LiveVoiceHooks,
  LiveVoiceOwner,
  LiveVoiceReply,
} from "./live-voice-types";
import { openBotVoicePersonality as E } from "./openbot-personality";
import * as n2 from "./profile-generation";

export type { LiveVoiceOwner, LiveVoiceRelayed, LiveVoiceReply } from "./live-voice-types";

const t = 20_000;
const Q = 1_000;
const R = 2_000;
const B = X("live-voice");
class g extends bF.TaggedError<g>()("LiveVoiceFailed", {
  cause: bF.Defect(),
}) {}
const a2 = <A>(b$: () => A) =>
  b.try({
    try: b$,
    catch: (bG) =>
      new g({
        cause: bG,
      }),
  });
const m = (bR: string) =>
  new g({
    cause: new Error(bR),
  });
const c = b.mapError(
  (a8: { readonly cause: unknown }) =>
    new g({
      cause: a8.cause,
    }),
);
const C = new FinalizationRegistry<number>((a3) => {
  try {
    P({
      op: "liveVoiceState.drop",
      instance: a3,
    });
  } catch {
    return;
  }
});
function lv(op: string, bx: a7 = {}): bw {
  return P({
    op: `liveVoiceState.${op}`,
    ...bx,
  });
}
function Y(op: string, by: a7 = {}): a7 {
  const a9 = lv(op, by);
  if (!j(a9)) throw new Error(q(0));
  return a9;
}
function N(op: string, bz: a7 = {}): string {
  const ba = lv(op, bz);
  if (!M(ba)) throw new Error(q(0));
  return ba;
}
function sv<T>(op: string, ...a: unknown[]): T {
  return d(
    aH<T>(
      "json",
      JSON.stringify(
        P({
          op: `schedulerVoiceLogic.${op}`,
          a,
        }),
      ),
    ),
  );
}
function q(a: number): string {
  return sv<string>("txt", a);
}
type RequestAction =
  | { kind: "respondError"; error: { code: number; message: string } }
  | { kind: "emptyText"; result: a7 }
  | { kind: "proceed"; request: string };
interface FailurePlan<Kind extends string> {
  key: `error.voice.live.${Kind}`;
  logMessage: string | null;
  logKind?: string | null;
}
type PlainKind = "chooseAccount" | "signIn" | "unavailable" | "refused";

const voice = nativeLibrary("agent/live-voice-classify");

type VoiceLine =
  | {
      action: "none";
    }
  | {
      action: "append";
      startNew: boolean;
      text: string;
    }
  | {
      action: "finish";
      complete: boolean;
    };
type VoiceReceived = {
  role: "user" | "assistant";
  text: string;
};
type VoiceNotificationPlan =
  | {
      kind: "ignore";
    }
  | {
      kind: "sdp";
      sdp: string | null;
    }
  | {
      kind: "error";
      message: string | null;
    }
  | {
      kind: "closed";
      reason: string | null;
    }
  | {
      kind: "transcript";
      role: "user" | "assistant";
      final: boolean;
      text: string | null;
      emit: boolean;
      userLine: VoiceLine;
    };
type VoiceSendPlan = {
  taken: boolean;
  partial: VoiceReceived | null;
  said: string;
  sent: string;
  shown: string;
  words: string[];
  repeated: boolean;
  queuedNotice: string;
  heard: VoiceReceived[];
  sentHeard: VoiceReceived[];
  userLines: number;
};
function D(bH: LiveVoice): number {
  const ag = Y(q(163));
  if (typeof ag.instance !== "number") throw new Error(q(0));
  C.register(bH, ag.instance);
  return ag.instance;
}
export interface LiveSession {
  readonly id: string;
  readonly agentId: string;
  readonly provider: n0.AgentProviderId;
  readonly owner: LiveVoiceOwner | null;
  readonly client: bv;
  readonly cwd: string;
  threadId: string | null;
  userLine: bu | null;
  readonly asking: aS.Semaphore;
  readonly answer: p.Deferred<string, g>;
  readonly onNotification: (notification: n1.AppServerNotification) => void;
  readonly onRequest: (request: n1.AppServerRequest) => void;
  readonly onExit: (error: Error) => void;
  readonly speech: aS.Semaphore;
  readonly speaking: Set<a6.Fiber<void>>;
  readonly updateSpeech: Map<string, Set<a6.Fiber<void>>>;
}
export class LiveVoice {
  readonly #f = D(this);
  readonly #b: LiveVoiceHooks;
  readonly #a = new Map<string, LiveSession>();
  readonly #g = new Set<aI>();
  readonly #h = new Set<a6.Fiber<void>>();
  constructor(bI: LiveVoiceHooks) {
    this.#b = bI;
  }
  #op(op: string, bA: a7 = {}): bw {
    return lv(op, {
      instance: this.#f,
      ...bA,
    });
  }
  readonly start = b.fn(q(66))(function* (
    this: LiveVoice,
    bb: n0.VoiceLiveStart,
    bJ: n0.CodexLiveVoice | null,
    bc: LiveVoiceOwner | null = null,
  ) {
    const Z = yield* a2(() => this.#b.agent(bb.agentId));
    const aT = Z.liveVoice ?? bJ;
    const bS = N(q(178), {
      name: this.#b.redact(
        N(q(67), {
          name: Z.name,
        }),
      ),
    });
    const bK = bc?.memberId ?? "";
    for (const aK of [...this.#a.values()]) {
      if ((aK.owner?.memberId ?? "") === bK) yield* this.#e(aK);
    }
    const F = this.#op(q(179), {
      key: bK,
    });
    const aJ = typeof F === "number" ? F : 0;
    const v = yield* this.#b.relay(Z).pipe(
      c,
      b.mapError((S) => {
        const bd = S.cause instanceof Error ? S.cause.message : "";
        return aa(bd).length > 0 ? S : this.#d(S, Z.id);
      }),
    );
    const bT = yield* n2.makeToollessDirectory().pipe(c);
    const ah = bt();
    const h: LiveSession = {
      id: ah,
      agentId: Z.id,
      provider: Z.provider,
      owner: bc,
      client: v.client,
      cwd: bT,
      threadId: null,
      userLine: null,
      asking: aS.makeUnsafe(1),
      answer: p.makeUnsafe<string, g>(),
      onNotification: (au) => this.#i(h, au),
      onRequest: (be) => this.#p(h, be),
      onExit: () => this.#q(h, k("error.voice.live.disconnected")),
      speech: aS.makeUnsafe(1),
      speaking: new Set(),
      updateSpeech: new Map(),
    };
    this.#a.set(h.id, h);
    this.#op(q(180), {
      sessionId: ah,
    });
    v.client.on("notification", h.onNotification);
    v.client.on("request", h.onRequest);
    v.client.once("exit", h.onExit);
    const b_ = yield* b
      .gen(
        {
          self: this,
        },
        function* () {
          yield* n2.startToolless(v.client).pipe(c);
          const aA = yield* n2.toollessConfig(v.client).pipe(c);
          const aU = Y(q(183));
          const av = j(aU.thread) ? aU.thread : {};
          const $ = j(aA.features) ? aA.features : {};
          const bB = yield* v.client
            .request(
              q(142),
              {
                cwd: bT,
                model: v.model,
                effort: v.effort,
                ...av,
                config: {
                  ...aA,
                  features: {
                    ...$,
                    code_mode: aU.codeMode,
                  },
                },
              },
              n1.decodeRecordResponse,
            )
            .pipe(c);
          const _ = n1.getString(n1.getRecord(bB, q(176)), "id");
          if (
            !_ ||
            this.#op(q(184), {
              key: bK,
              generation: aJ,
            }) !== true
          ) {
            return yield* m(k("error.voice.live.disconnected"));
          }
          h.threadId = _;
          yield* v.client
            .request(
              q(68),
              Y(q(69), {
                threadId: _,
                sdp: bb.sdp,
                personality: E(bS),
                voice: aT ?? null,
              }),
              n1.decodeRecordResponse,
            )
            .pipe(c);
          return yield* p.await(h.answer).pipe(
            b.timeoutOrElse({
              duration: t,
              orElse: () => b.fail(m(k("error.voice.live.timedOut"))),
            }),
          );
        },
      )
      .pipe(
        b.mapError((bf) => this.#d(bf, h.agentId)),
        b.onError(() => b.sync(() => this.#q(h, null, false))),
      );
    return {
      sessionId: h.id,
      sdp: b_,
    } satisfies n0.VoiceLiveSession;
  });
  readonly stop = b.fn(q(70))(function* (this: LiveVoice, aV: string, a4: string | null = null) {
    const ai = this.#a.get(aV);
    if (ai && (ai.owner?.memberId ?? null) === a4) yield* this.#e(ai);
  });
  observe(s: n0.AgentEvent): void {
    if (this.#a.size === 0) return;
    if (s.type === "conversation" && this.#g.size > 0) this.#m(s.snapshot);
    if (s.type === q(186) || s.type === q(71)) this.#c();
    if (s.type !== "turn-completed" || s.status !== "completed" || s.quiet || s.continues) return;
    for (const w of this.#a.values()) {
      if (w.agentId !== s.agentId || !w.threadId) continue;
      if (
        this.#op(q(72), {
          sessionId: w.id,
          turnId: s.turnId,
        }) === true
      )
        continue;
      const aZ = this.#b.answer(s.agentId, w.threadId, s.turnId);
      if (aZ) this.#s(w, this.#n(w.agentId, aZ));
    }
  }
  readonly dispose = b.fn(q(73))(function* (this: LiveVoice) {
    for (const bg of [...this.#a.values()]) this.#q(bg, null);
    yield* a6.joinAll([...this.#h]);
  });
  #i(e: LiveSession, aw: n1.AppServerNotification): void {
    const aB = e.userLine;
    const u = sv<VoiceNotificationPlan>("vnf", this.#f, e.id, this.#a.has(e.id), aB !== null, e.threadId, aw);
    if (u.kind === "ignore") return;
    if (u.kind === "sdp") {
      if (u.sdp) p.doneUnsafe(e.answer, b.succeed(u.sdp));
      return;
    }
    if (u.kind === "error") {
      this.#q(e, this.#o(u.message, e.agentId));
      return;
    }
    if (u.kind === "closed") {
      this.#q(e, u.reason ? this.#o(u.reason, e.agentId) : null);
      return;
    }
    if (u.emit && u.text) {
      this.#b.emit(
        {
          type: "transcript",
          sessionId: e.id,
          role: u.role,
          text: u.text,
          final: u.final,
        },
        e.owner?.memberId ?? null,
      );
    }
    const aL = u.userLine;
    if (aL.action === "append") {
      if (aL.startNew)
        e.userLine = {
          text: "",
          done: p.makeUnsafe<void>(),
        };
      if (e.userLine) e.userLine.text += aL.text;
    } else if (aL.action === "finish") {
      if (aL.complete && e.userLine) p.doneUnsafe(e.userLine.done, b.void);
      e.userLine = null;
    }
  }
  #p(n: LiveSession, r: n1.AppServerRequest): void {
    const aM = voice.read<RequestAction>("record", { op: "liveRequestAction", method: r.method,
        threadId: n.threadId,
        params: r.params, });
    if (aM.kind === "respondError") {
      n.client.respondError(r.id, aM.error);
      return;
    }
    if (aM.kind === "emptyText") {
      n.client.respond(r.id, aM.result);
      return;
    }
    const bD = aM.request;
    const b0 = b.suspend(() => {
      const aj = n.userLine;
      const bh = aj ? p.await(aj.done).pipe(b.timeoutOption(R), b.asVoid) : b.void;
      return bh.pipe(
        b.andThen(
          b.suspend(() => {
            const O = this.#k(n, bD);
            if (!O) return this.#t(n, r, bD, aj);
            return b.sync(() => {
              if (!O.reply) this.#r(n, r, O.deliveryId);
              else if (!r.signal?.aborted) this.#j(n, r.id, O.reply);
            });
          }),
        ),
      );
    });
    b.runFork(n.asking.withPermit(b0));
  }
  #t(i: LiveSession, aN: n1.AppServerRequest, bU: string, U: bu | null): b.Effect<void> {
    const bL = Date.now();
    const bM = this.#b.busy(i.agentId);
    const G = sv<VoiceSendPlan>(
      "vsp",
      this.#f,
      i.id,
      U !== null && i.userLine === U && !p.isDoneUnsafe(U.done),
      U?.text ?? null,
      bU,
    );
    if (G.taken) i.userLine = null;
    if (G.repeated) {
      B.info(q(74));
    }
    return this.#b
      .send(
        i.agentId,
        {
          shown: G.shown,
          request: G.sent,
          heard: G.sentHeard,
        },
        i.owner?.sender,
      )
      .pipe(
        b.match({
          onFailure: (ak) => {
            sv<null>("vsf", this.#f, i.id, G.partial !== null, G.heard, G.sentHeard);
            this.#j(i, aN.id, {
              success: false,
              text: ak.cause instanceof Error ? ak.cause.message : String(ak.cause),
            });
          },
          onSuccess: (H) => {
            if (!this.#a.has(i.id)) return;
            sv<null>("vss", this.#f, i.id, H, G.words, G.userLines, bL);
            i.updateSpeech.set(H, new Set());
            const bV = this.#r(i, aN, H);
            if (bM && bV && this.#g.has(bV)) this.#s(i, b.succeed(G.queuedNotice), false);
          },
        }),
      );
  }
  #k(
    aO: LiveSession,
    bW: string,
  ): {
    deliveryId: string;
    reply: LiveVoiceReply | null;
  } | null {
    const I = this.#op(q(75), {
      sessionId: aO.id,
      text: bW,
    });
    if (!M(I)) return null;
    const aW = this.#b.reply(aO.agentId, I);
    if (aW && !aW.success) return null;
    B.info(q(76));
    return {
      deliveryId: I,
      reply: aW,
    };
  }
  #r(al: LiveSession, am: n1.AppServerRequest, ab: string): aI | null {
    if (!this.#a.has(al.id)) return null;
    const bN: aI = {
      session: al,
      requestId: am.signal?.aborted ? null : am.id,
      deliveryId: ab,
    };
    this.#g.add(bN);
    am.signal?.addEventListener(
      q(196),
      () => {
        if (!this.#g.delete(bN)) return;
        this.#g.add({
          session: al,
          requestId: null,
          deliveryId: ab,
        });
      },
      {
        once: true,
      },
    );
    this.#c();
    return bN;
  }
  #c(): void {
    for (const ae of [...this.#g]) {
      const aC = this.#b.reply(ae.session.agentId, ae.deliveryId);
      if (!aC) continue;
      this.#g.delete(ae);
      this.#l(ae.session, ae.deliveryId);
      const x = this.#op(q(197), {
        sessionId: ae.session.id,
        hasRequestId: ae.requestId !== null,
        reply: aC,
      });
      if (!j(x)) continue;
      if (x.respond === true && ae.requestId !== null) {
        this.#j(ae.session, ae.requestId, {
          success: x.responseSuccess === true,
          text: M(x.responseText) ? x.responseText : aC.text,
        });
      } else if (x.saySpeech === true) {
        this.#s(ae.session, this.#n(ae.session.agentId, aC.text));
      }
    }
  }
  #m(ax: n0.ConversationSnapshot): void {
    for (const y of this.#a.values()) {
      if (y.agentId !== ax.agentId) continue;
      const ac = this.#op(q(198), {
        sessionId: y.id,
      });
      const aD = Array.isArray(ac) ? ac : [];
      for (const l of aD) {
        if (!j(l) || !M(l.deliveryId)) continue;
        const J = l.deliveryId;
        const a$ = this.#b.turn(J);
        if (!a$) continue;
        const bO = typeof l.since === "number" ? l.since : 0;
        const bi = Array.isArray(l.texts) ? l.texts.filter(M) : [];
        for (const an of ax.messages) {
          const ao = Date.parse(an.createdAt);
          const a_ = sv<{
            eligible: boolean;
            show: boolean;
            key: string | null;
          }>("vnr", this.#f, y.id, J, an, a$, y.provider ?? null, Number.isFinite(ao) ? ao : null, bO, bi);
          if (!a_.eligible || !a_.show || a_.key === null) continue;
          bi.push(a_.key);
          const aX = this.#s(y, b.succeed(voice.read<string>("text", { op: "speechText", text: this.#b.redact(an.text) })));
          const aE = y.updateSpeech.get(J);
          if (aE) {
            aE.add(aX);
            aX.addObserver(() => aE.delete(aX));
          }
        }
      }
    }
  }
  #l(ap: LiveSession, K: string): void {
    this.#op(q(199), {
      sessionId: ap.id,
      deliveryId: K,
    });
    const a0 = ap.updateSpeech.get(K);
    if (!a0) return;
    ap.updateSpeech.delete(K);
    for (const bP of a0) b.runFork(a6.interrupt(bP));
  }
  #j(aP: LiveSession, aY: n1.AppServerRequest["id"], bj: LiveVoiceReply): void {
    if (!this.#a.has(aP.id)) return;
    aP.client.respond(aY, voice.read("record", { op: "toolResult", success: bj.success, text: this.#b.redact(bj.text) }));
  }
  #n(bk: string, bC: string): b.Effect<string> {
    const bl = voice.read<{ verbatim: boolean; speech: string; prompt: string }>("record", { op: "speechPlan", text: this.#b.redact(bC) });
    if (bl.verbatim) return b.succeed(bl.speech);
    return this.#b.summarize(bk, bl.prompt).pipe(
      b.map((bm) =>
        N(q(77), {
          text: this.#b.redact(bm.trim()),
        }),
      ),
      b.catch((bn) =>
        b.sync(() => {
          B.warn(q(78), {
            error: bn.cause,
          });
          return N(q(77), {
            text: "",
          });
        }),
      ),
    );
  }
  #s(z: LiveSession, bX: b.Effect<string>, bo = true): a6.Fiber<void> {
    const bY = bX.pipe(
      b.flatMap((a1) => {
        const ay = z.threadId;
        if (!a1 || !ay || !this.#a.has(z.id)) return b.void;
        return z.client
          .request(
            q(79),
            {
              threadId: ay,
              text: a1,
            },
            n1.decodeRecordResponse,
          )
          .pipe(
            b.catch((bp) =>
              b.sync(() =>
                B.warn(q(80), {
                  error: bp,
                }),
              ),
            ),
          );
      }),
    );
    const aF = b.runFork(bo ? z.speech.withPermit(bY) : bY);
    z.speaking.add(aF);
    aF.addObserver(() => z.speaking.delete(aF));
    return aF;
  }
  #d(V: g, bq: string): g {
    const L = V.cause instanceof Error ? V.cause.message : String(V.cause);
    const aq = voice.read<FailurePlan<PlainKind> | { key: null }>("record", { op: "plainAction", message: L, otherAccounts: this.#b.otherAccounts(bq) });
    if (aq.key) {
      if (aq.logMessage) {
        B.warn(aq.logMessage, {
          text: aq.key,
          reason: this.#b.redact(L).slice(0, Q),
        });
      }
      return m(k(aq.key));
    }
    if (af(L)) return V;
    const aQ = at(L, "error.voice.live.failed")?.reason ?? this.#b.redact(L);
    const bE = voice.read<{ logReason: string; reason: string }>("record", { op: "startFailureText", fullReason: aQ });
    B.warn(q(81), {
      reason: bE.logReason,
    });
    return m(
      k("error.voice.live.startFailed", {
        reason: bE.reason,
      }),
    );
  }
  #o(aR: string | null, br: string): string {
    const ad = voice.read<FailurePlan<PlainKind | "disconnected" | "connectionLost" | "failed">>("record", { op: "reasonAction", message: aR, otherAccounts: this.#b.otherAccounts(br) });
    const aG = ad.logMessage || ad.key === "error.voice.live.failed" ? this.#b.redact(aR ?? "").slice(0, Q) : "";
    if (ad.logMessage) {
      B.warn(
        ad.logMessage,
        ad.logKind === q(200)
          ? {
              text: ad.key,
              reason: aG,
            }
          : {
              reason: aG,
            },
      );
    }
    if (ad.key === "error.voice.live.failed")
      return k("error.voice.live.failed", {
        reason: aG,
      });
    return k(ad.key);
  }
  readonly #e = b.fn("LiveVoice.stopSession")(function* (this: LiveVoice, W: LiveSession) {
    if (!this.#a.has(W.id)) return;
    const az = W.threadId;
    if (az) {
      yield* W.client
        .request(
          q(82),
          {
            threadId: az,
          },
          n1.decodeRecordResponse,
        )
        .pipe(b.timeout(t), b.ignore);
    }
    this.#q(W, null);
  });
  #q(f: LiveSession, bs: string | null, a5 = true): void {
    if (!this.#a.delete(f.id)) return;
    this.#op(q(201), {
      sessionId: f.id,
    });
    f.client.off("notification", f.onNotification);
    f.client.off("request", f.onRequest);
    f.client.off("exit", f.onExit);
    for (const bZ of this.#g) if (bZ.session === f) this.#g.delete(bZ);
    for (const bQ of f.speaking) b.runFork(a6.interrupt(bQ));
    p.doneUnsafe(f.answer, b.fail(m(bs ?? k("error.voice.live.disconnected"))));
    const ar = b.runFork(
      n2.stopToolless(f.client).pipe(b.ignore, b.andThen(n2.removeToollessDirectory(f.cwd).pipe(b.ignore))),
    );
    this.#h.add(ar);
    ar.addObserver(() => this.#h.delete(ar));
    if (a5)
      this.#b.emit(
        {
          type: "ended",
          sessionId: f.id,
          error: bs,
        },
        f.owner?.memberId ?? null,
      );
  }
}
