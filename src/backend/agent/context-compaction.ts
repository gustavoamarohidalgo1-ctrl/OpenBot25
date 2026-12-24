import { randomUUID as V } from "node:crypto";
import type * as M from "@openbot/contracts/ipc";
import { type DynamicRecord as S, isDynamicRecord as U, isString as Z } from "@openbot/contracts/runtime-values";
import { sourceText as E } from "@openbot/i18n/source";
import { createOpenBotLogger as N } from "@openbot/logging";
import { Effect as $, Schema as F } from "effect";
import type { AgentClient as G } from "../agent-client";
import type { AgentStore as aB } from "../agent-store";
import { causeHelpers as O } from "../effect-boundary";
import { nativeDocument as P, requireNative as Q } from "../native-request";
import { decodeRecordResponse as H } from "../protocol";
import { bridgeValue as D, type BridgeValue as X } from "../rust-backend";
import { CacheExpiryCompaction as R } from "./cache-expiry-compaction";
import type {
  ContextCompactionOptions,
  ContextCompactionReport,
  ContextUsageAtTurnEnd,
} from "./context-compaction-types";
import type { FailureContext as Y } from "./failure-signal";
import type { ProviderPort as at } from "./provider-runtime";

export type { ContextCompactionReport, ContextCompactionTrigger } from "./context-compaction-types";

const I = N("context-compaction");
const W = 0.8;

const s = 120_000;
const t = 10;
const u = 5;
const ab = 250;

const v = {
  usage: null,
  compaction: null,
} as const;
function B(a: string, av: S = {}): X {
  return D({
    op: `contextCompaction.${a}`,
    ...av,
  });
}
function w(a: string, aw: S = {}): S {
  const b = B(a, aw);
  if (!U(b)) throw new Error(A(0));
  return b;
}
function J(a: string, ax: S = {}): boolean {
  return B(a, ax) === true;
}
function C<T>(a: unknown): T {
  return JSON.parse(JSON.stringify(a));
}
function x(a: string, b: unknown): string {
  const ah = K<
    | [
        (
          | "error.backend.contextCompactionIneffective"
          | "error.backend.contextCompactionStopped"
          | "error.backend.contextCompactionFailed"
          | "error.backend.contextCompactionTimedOut"
          | "error.backend.contextCompactionRetrying"
        ),
        string | null,
      ]
    | null
  >("cme", a, b ?? null);
  if (ah === null) return a;
  if (ah[0] === "error.backend.contextCompactionIneffective")
    return E(ah[0], {
      percent: ah[1] ?? "0",
    });
  return E(ah[0]);
}
function K<T>(op: string, ...a: unknown[]): T {
  return Q(
    P<T>(
      "json",
      JSON.stringify(
        D({
          op: `schedulerVoiceLogic.${op}`,
          a,
        }),
      ),
    ),
  );
}
function A(a: number): string {
  return K<string>("txt", a);
}
const aa = (a: G["contextCompaction"]): boolean =>
  J("cor", {
    M: a ?? null,
  });

export { aa as compactsOnRequest };

const L = (a: G, b: M.AgentContextCompactionReason | undefined): boolean =>
  J("cwa", {
    M: a.contextCompaction ?? null,
    D: a.compactsOnDemand === true,
    R: b !== undefined,
  });
const y = new FinalizationRegistry<number>((a) => {
  try {
    D({
      op: "contextCompaction.drop",
      instance: a,
    });
  } catch {
    return;
  }
});
function z(a: ContextCompaction): number {
  const b = w(A(163));
  if (typeof b.instance !== "number") throw new Error(A(0));
  y.register(a, b.instance);
  return b.instance;
}
export class ContextCompaction {
  readonly #a = z(this);
  readonly #b: aB;
  readonly #c: at;
  readonly #d: (code: string, error: unknown, agentId?: string, context?: Y) => void;
  readonly #e: (agentId: string) => void;
  readonly #f: ContextCompactionOptions["rotateSession"];
  readonly #g: ContextCompactionOptions["loadSession"];
  readonly #h: ContextCompactionOptions["rotatesSession"];
  readonly #i: (agent: M.AgentSummary) => G["contextCompaction"];
  readonly #j: () => boolean;
  readonly #k: (provider: G["provider"]) => number | null;
  readonly #l: number;
  readonly #m: number;
  readonly #n: number;
  readonly #o: number;
  readonly #p: () => void;
  readonly #q: (threadId: string) => void;
  readonly #r: (threadId: string, report: ContextCompactionReport) => void;
  readonly #s = new Map<string, NodeJS.Timeout>();
  readonly #t = new Map<string, NodeJS.Timeout>();
  readonly #u = new WeakMap<G, number>();
  readonly #v = new Map<number, G>();
  #w = 1;
  #x: NodeJS.Timeout | null = null;
  readonly #y: R;
  constructor(a: ContextCompactionOptions) {
    this.#p = a.changed ?? (() => {});
    this.#q = a.compacted ?? (() => {});
    this.#r = a.reported ?? (() => {});
    this.#l = a.timeoutMs ?? s;
    this.#m = this.#l * t;
    this.#n = this.#l * u;
    this.#o = Math.ceil(this.#l / 4);
    this.#b = a.store;
    this.#k = a.compactionSize ?? (() => null);
    this.#c = a.providers;
    this.#d = a.emitError;
    this.#e = a.scheduleDrain;
    this.#f = a.rotateSession;
    this.#g = a.loadSession;
    this.#h = a.rotatesSession;
    this.#i = a.runningCompactionMode ?? (() => undefined);
    this.#j = a.isStopping;
    this.#y = new R({
      usedTokens: (b) => {
        const c = this.#z("ut", {
          t: b,
        });
        return typeof c === "number" ? c : null;
      },
      start: (d, e) => a.compactBeforeCacheExpiry?.(d, e),
      delayMs: a.cacheExpiryDelayMs,
      enabled: a.cacheExpiryEnabled,
    });
  }
  #z(a: string, ay: S = {}): X {
    return B(a, {
      instance: this.#a,
      ...ay,
    });
  }
  #A(a: G): number {
    let b = this.#u.get(a);
    if (b === undefined) {
      b = this.#w++;
      this.#u.set(a, b);
      this.#v.set(b, a);
    }
    return b;
  }
  #B(a: unknown, b: string, c?: string, d?: Y): void {
    if (!Array.isArray(a)) return;
    for (const e of a) {
      if (!Array.isArray(e) || !Z(e[0])) continue;
      const f = e[0];
      if (f === "c") this.#C();
      else if (f === "s") this.#D();
      else if (f === "p") this.#q(b);
      else if (f === "t") this.#E(b);
      else if (f === "d" && c !== undefined) this.#e(c);
      else if (f === "r") this.#r(b, C<ContextCompactionReport>(e[1]));
      else if (f === "w" && Z(e[1])) I.warn(e[1], U(e[2]) ? e[2] : {});
      else if (f === "i" && Z(e[1])) I.info(e[1], U(e[2]) ? e[2] : {});
      else if (f === "e" && Z(e[1]) && Z(e[2])) {
        this.#d(e[1], x(e[2], e[3]), c, d);
      }
    }
  }
  get runTimeoutMs(): number {
    return this.#m;
  }
  snapshot(): M.AgentContextState[] {
    return this.#b.list().flatMap((a) => {
      const ak = a.threadId;
      const b = ak ? this.#b.database.activeProviderSession(ak, a.provider) : null;
      if (!b || !ak) return [];
      const c = this.#z("dg", {
        t: b.externalSessionId,
      });
      const d = U(c)
        ? C<Omit<M.AgentContextState, "agentId" | "threadId">>(c)
        : this.#F(a, b.externalSessionId)
          ? v
          : null;
      return d
        ? [
            {
              agentId: a.id,
              threadId: ak,
              ...d,
            },
          ]
        : [];
    });
  }
  threadSnapshot(
    a: Array<{
      id: string;
      threadId: string;
    }>,
  ): M.AgentContextState[] {
    const b = new Map(this.#b.list().map((d) => [d.id, d]));
    const c = a.map(({ id: e, threadId: f }) => {
      const g = b.get(e);
      const h = g ? this.#b.database.activeProviderSession(f, g.provider) : null;
      return {
        a: e,
        t: f,
        X: h?.externalSessionId ?? null,
        F: g !== undefined,
        S: g !== undefined && this.#G(g),
        G: g !== undefined && this.#c.clientForAgent(g)?.contextCompaction === A(172),
      };
    });
    return C<M.AgentContextState[]>(
      this.#z("ts", {
        E: c,
        A: b.size,
      }),
    );
  }
  #F(a: M.AgentSummary, b: string): boolean {
    const c = this.#i(a);
    return aa(c) && (c !== A(172) || this.#h(a.id, b));
  }
  #G(a: M.AgentSummary): boolean {
    const b = this.#i(a);
    return aa(b) && b !== A(172);
  }
  observeUsage(
    a: string,
    b: number,
    c: number,
    d: boolean,
    e: number | null,
    ao = false,
    f?: M.AgentContextCategoryUsage[],
  ): void {
    this.#B(
      this.#z("ou", {
        t: a,
        w: b,
        v: c,
        g: d,
        b: e,
        e: ao,
        ...(f
          ? {
              c: f,
            }
          : {}),
      }),
      a,
    );
  }
  #D(): void {
    if (this.#j()) return;
    this.#x ??= setTimeout(() => {
      this.#x = null;
      this.#p();
    }, ab);
  }
  #C(): void {
    if (this.#x) clearTimeout(this.#x);
    this.#x = null;
    this.#p();
  }
  observeCompaction(a: string, b: "running" | "completed" | "failed", aj: "context" | "none" = "context"): void {
    this.#B(
      this.#z("oc", {
        t: a,
        s: b,
        k: aj,
        n: Date.now(),
        d: V(),
      }),
      a,
    );
  }
  contextUsage(a: string): ContextUsageAtTurnEnd | null {
    const b = this.#z("cu", {
      t: a,
    });
    return U(b) ? C<ContextUsageAtTurnEnd>(b) : null;
  }
  abandonCompaction(a: string): void {
    this.#B(
      this.#z("ac", {
        t: a,
        n: Date.now(),
        d: V(),
      }),
      a,
    );
  }
  beginTurn(a: string): void {
    this.#B(
      this.#z("bt", {
        t: a,
      }),
      a,
    );
    this.#y.cancel(a);
  }
  threadIdle(a: string, b: string, c: G): void {
    if (
      this.#z("ti", {
        t: b,
        M: c.contextCompaction ?? null,
        D: c.compactsOnDemand === true,
      }) !== true
    )
      return;
    this.#y.idle(a, b, c.promptCacheTtlMs?.(b) ?? null);
  }
  requested(a: string): boolean {
    return (
      this.#z("rq", {
        t: a,
      }) === true
    );
  }
  mayDrain(a: string): boolean {
    return this.heldThreads(a).length === 0;
  }
  heldThreads(a: string): string[] {
    const b = this.#z("ht", {
      a,
    });
    return Array.isArray(b) ? b.filter(Z) : [];
  }
  autoCompactAt(a: G["provider"], b: number): number {
    const c = B("acs", {
      z: this.#k(a),
      x: b,
      h: W,
    });
    return typeof c === "number" ? c : W;
  }
  updateBudget(a: string, b: unknown, c?: string, d?: G["provider"]): void {
    this.#B(
      this.#z("ub", {
        t: a,
        J: b ?? null,
        z: d ? this.#k(d) : null,
      }),
      a,
      c,
    );
  }
  retrying(a: string): boolean {
    return (
      this.#z("ry", {
        t: a,
      }) === true
    );
  }
  expectInput(a: string, b: number): void {
    this.#B(
      this.#z("ei", {
        t: a,
        K: b,
      }),
      a,
    );
  }
  repeatsCompaction(a: string): boolean {
    const b = this.#z("rp", {
      t: a,
    });
    if (!U(b)) return false;
    this.#B(b.n, a);
    return b.a === true;
  }
  usedPercent(a: string): number | null {
    const b = this.#z("up", {
      t: a,
    });
    return typeof b === "number" ? b : null;
  }
  contextInputCharacters(a: string): number {
    const b = this.#z("ic", {
      t: a,
    });
    return typeof b === "number" ? b : 120_000;
  }
  reserve(a: string, b: string, az = false, aA: string | null = null, c?: M.AgentContextCompactionReason): boolean {
    const d = this.#b.list().find((g) => g.id === a);
    const e = d ? this.#c.clientForAgent(d) : null;
    if (!d || !e || !L(e, c)) return false;
    if (e.contextCompaction === A(172) && !this.#h(a, b)) return false;
    const f = this.#z("rs", {
      a,
      t: b,
      m: az,
      u: aA,
      r: c ?? null,
      n: Date.now(),
      d: V(),
    });
    if (!Array.isArray(f)) return false;
    this.#B(f, b, a);
    return true;
  }
  dropReservation(a: string, b: string, c: string): void {
    this.#B(
      this.#z("dr", {
        a,
        t: b,
        u: c,
        n: Date.now(),
        d: V(),
      }),
      b,
      a,
    );
  }
  readonly request = $.fn(A(84))(function* (this: ContextCompaction, a: string, b: string) {
    const c = this.#z("p", {
      t: b,
    });
    const d = U(c) ? c : {};
    const e = this.#b.list().find((l) => l.id === a);
    const f = e ? this.#c.clientForAgent(e) : null;
    const g = Z(d.r) ? (d.r === "cacheExpiry" ? "cacheExpiry" : undefined) : undefined;
    const h = typeof d.b === A(110) ? d.b : null;
    if (d.p !== "requested" || !e || !f || !L(f, g) || !this.#c.isReady()) {
      this.#B(
        this.#z("a", {
          a,
          t: b,
          n: Date.now(),
          d: V(),
        }),
        b,
        a,
      );
      return;
    }
    if (f.contextCompaction === A(172)) {
      yield* this.#H(a, b, f);
      return;
    }
    const i = this.#z("h", {
      a,
      t: b,
      j: this.#A(f),
    });
    const j = typeof i === A(110) ? i : 0;
    const k = f.contextCompaction === A(182);
    yield* this.#g(a, f, b).pipe(
      $.flatMap((m) => {
        const n = this.#z("l", {
          a,
          t: b,
          H: j,
          Q: h ?? 0,
          L: m,
          n: Date.now(),
          d: V(),
        });
        const o = U(n) ? n : {};
        if (Array.isArray(o.p)) this.#B(o.p, b, a);
        if (o.a !== true || !m) return $.succeed(false);
        this.#I(a, b, f, k ? this.#m : this.#l);
        return f
          .request(
            A(85),
            k
              ? {
                  threadId: b,
                  cwd: e.workspacePath,
                }
              : {
                  threadId: b,
                },
            H,
            k ? this.#m : undefined,
          )
          .pipe($.as(true));
      }),
      ad,
      $.tap((p) =>
        $.sync(() => {
          if (p && k)
            this.#B(
              this.#z("s", {
                a,
                t: b,
                n: Date.now(),
                d: V(),
              }),
              b,
              a,
            );
        }),
      ),
      $.catch((q) =>
        $.sync(() => {
          const r = this.#z("f", {
            a,
            t: b,
            H: j,
            Q: h ?? 0,
            n: Date.now(),
            d: V(),
          });
          if (!Array.isArray(r)) return;
          this.#d(A(86), q.cause, a);
          this.#B(r, b, a);
        }),
      ),
      $.onInterrupt(() =>
        $.sync(() => {
          this.#B(
            this.#z("i", {
              a,
              t: b,
              n: Date.now(),
              d: V(),
            }),
            b,
            a,
          );
        }),
      ),
    );
  });
  claimTurn(a: string, b: string, c: string): boolean {
    const d = this.#z("k", {
      a,
      t: b,
      u: c,
    });
    if (!U(d)) return false;
    const e = typeof d.c === "number" ? this.#v.get(d.c) : undefined;
    if (e) this.#I(a, b, e, this.#m);
    return true;
  }
  isCompactionTurn(a: string, b: string): boolean {
    return (
      this.#z("it", {
        t: a,
        u: b,
      }) === true
    );
  }
  providerRetried(a: string, b: string, c: string): boolean {
    const d = this.#z("r", {
      a,
      t: b,
      u: c,
      n: Date.now(),
      O: this.#n,
    });
    if (!U(d) || d.r !== true) return false;
    const e = typeof d.c === "number" ? this.#v.get(d.c) : undefined;
    if (e) {
      if (d.a === true) this.#I(a, b, e, this.#n);
      this.#B(d.x, b, a, {
        provider: e.provider,
        turnId: c,
        severity: "warning",
      });
    }
    return true;
  }
  markCompacted(a: string): void {
    this.#z("m", {
      t: a,
    });
  }
  finish(a: string, b: string, c: string): void {
    this.#B(
      this.#z("fn", {
        a,
        t: b,
        s: c,
        n: Date.now(),
        d: V(),
      }),
      b,
      a,
    );
  }
  forgetThread(a: string): void {
    const b = this.#z("ft", {
      t: a,
    });
    this.#y.cancel(a);
    if (U(b) && b.d === true) this.#C();
    this.#E(a);
  }
  endThread(a: string): void {
    const b = this.#z("et", {
      t: a,
    });
    this.#y.cancel(a);
    this.#E(a);
    this.#J(a);
    if (U(b)) {
      if (b.d === true) this.#C();
      if (Z(b.r)) this.#e(b.r);
      if (Z(b.c)) this.#e(b.c);
    }
  }
  forgetAgent(a: string): void {
    this.#y.forgetAgent(a);
    const b = this.#z("fa", {
      a,
    });
    if (Array.isArray(b)) {
      for (const c of b) {
        if (Z(c)) this.#J(c);
      }
    }
  }
  holdForRefusal(a: string, b: string, c: G): void {
    this.#K(b, false);
    const d = setTimeout(() => this.#K(b), this.#o);
    d.unref?.();
    this.#t.set(b, d);
    this.#z("rf", {
      a,
      t: b,
      j: this.#A(c),
    });
  }
  threadTurnEnded(a: string): void {
    this.#K(a);
  }
  clientEnded(a: G): void {
    const b = this.#u.get(a);
    if (b === undefined) return;
    const c = this.#z("cc", {
      j: b,
    });
    if (Array.isArray(c)) {
      for (const e of c) {
        if (U(e) && Z(e.t) && Z(e.a)) {
          this.#B(
            this.#z("ab", {
              a: e.a,
              t: e.t,
              n: Date.now(),
              d: V(),
            }),
            e.t,
            e.a,
          );
        }
      }
    }
    const d = this.#z("cr", {
      j: b,
    });
    if (Array.isArray(d)) {
      for (const f of d) {
        if (U(f) && Z(f.t)) this.#K(f.t);
      }
    }
    this.#v.delete(b);
  }
  dispose(): void {
    this.#y.dispose();
    const a = this.#z("di", {
      I: Boolean(this.#x),
    });
    if (this.#x && (!U(a) || a.c === true)) clearTimeout(this.#x);
    this.#x = null;
    for (const b of this.#s.values()) clearTimeout(b);
    this.#s.clear();
    for (const c of this.#t.values()) clearTimeout(c);
    this.#t.clear();
    this.#v.clear();
  }
  #L(a: string, b: string, c: G, d: string, e: number): void {
    const f = setTimeout(() => {
      this.#B(
        this.#z("ab", {
          a,
          t: b,
          n: Date.now(),
          d: V(),
        }),
        b,
        a,
      );
    }, this.#o);
    f.unref?.();
    this.#s.set(b, f);
    $.runFork(
      c
        .request(
          A(87),
          {
            threadId: b,
            turnId: d,
          },
          H,
        )
        .pipe(
          $.catch(() =>
            $.sync(() => {
              this.#B(
                this.#z("ss", {
                  a,
                  t: b,
                  Q: e,
                  u: d,
                  n: Date.now(),
                  d: V(),
                }),
                b,
                a,
              );
            }),
          ),
        ),
    );
  }
  readonly #H = $.fn("ContextCompaction.rotate")(function* (this: ContextCompaction, a: string, b: string, c: G) {
    const d = this.#z("rb", {
      t: b,
    });
    const e = U(d) ? d : {};
    const f = yield* this.#f(a, c, b).pipe(
      $.catch((h) =>
        $.sync(() => {
          this.#d(A(86), h.cause, a);
          this.#B(
            this.#z("cf", {
              t: b,
            }),
            b,
            a,
          );
          return undefined;
        }),
      ),
    );
    const g = this.#z("rc", {
      a,
      t: b,
      N: f ?? null,
      P: e.c ?? null,
      Y: e.t ?? null,
      n: Date.now(),
      d: V(),
    });
    this.#B(g, b, a);
  });
  #I(a: string, b: string, c: G, d: number): void {
    this.#E(b);
    const e = setTimeout(() => {
      const f = this.#z("dt", {
        a,
        t: b,
        n: Date.now(),
        d: V(),
      });
      if (!U(f)) return;
      this.#B(f.a, b, a);
      if (U(f.s) && Z(f.s.t) && typeof f.s.b === "number") {
        this.#L(a, b, c, f.s.t, f.s.b);
      }
    }, d);
    e.unref?.();
    this.#s.set(b, e);
  }
  #J(a: string): void {
    const b = this.#t.get(a);
    if (b) clearTimeout(b);
    this.#t.delete(a);
  }
  #K(a: string, aD = true): void {
    this.#J(a);
    const b = this.#z("rd", {
      t: a,
    });
    if (aD && Z(b)) this.#e(b);
  }
  #E(a: string): void {
    const b = this.#s.get(a);
    if (b) clearTimeout(b);
    this.#s.delete(a);
  }
}
class _ extends F.TaggedError<_>()("ContextCompactionFailed", {
  cause: F.Defect(),
}) {}
const { rewrap: ad } = O(_);
