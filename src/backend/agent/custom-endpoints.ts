import type { SavedEndpoint as aa, CustomEndpointsOptions as Z } from "./custom-endpoints-types";

type q = ReturnType<() => void>;
type n = boolean;
type k = number;
type j = string;
type I<A, B = never> = x.Effect<A, B>;

import type {
  AgentModelOption as J,
  AgentSummary as K,
  UpdateAgentInput as S,
  AgentModelChoice as T,
} from "@openbot/contracts/ipc";
import {
  DEFAULT_CUSTOM_PROVIDER_HARNESS as d,
  PICKER_PROVIDERS as e,
  customAgentIdOfModel as f,
  defaultProviderModel as i,
  type CustomProviderHarness as M,
} from "@openbot/contracts/ipc";
import { isDynamicRecord as g, type DynamicRecord as U } from "@openbot/contracts/runtime-values";
import { sourceText as V } from "@openbot/i18n/source";
import { Semaphore as h, Exit as l, Schema as W, Effect as x } from "effect";
import type { AgentProvider as E } from "../agent-client";
import { type AgentStore as ak, DEFAULT_AGENT_PROVIDER as X } from "../agent-store";
import { causeHelpers as m } from "../effect-boundary";
import type { MailboxStore as am } from "../mailbox-store";
import { nativeDocument as o, requireNative as p } from "../native-request";
import { bridgeValue as N } from "../rust-backend";
import type { ConversationRuntime as ap } from "./conversation-runtime";
import { type ProviderPreference as aq, startingModel as O } from "./model-choice";
import type { ProviderRuntime as ar } from "./provider-runtime";
import { providerForAgent as P } from "./thread-items";

let _ = JSON.parse("0");
const $ = (i: k) => {
    if (!_) _ = v<j[]>("texts", { k: "c" });
    return _[i] ?? "";
  },
  {
    catch: u,
    exit: w,
    failCause: y,
    firstSuccessOf: z,
    gen: B,
    match: C,
    suspend: D,
    sync: F,
    uninterruptible: G,
    void: H,
  } = x,
  A = (n: j) => x.fn(n);
export interface CustomEndpointsHooks {
  applyAgentUpdate(a: S): I<K, a>;
  queueAgentUpdate(a: S): I<K, a>;
  endpointHarness(a: j): M | null;
  savedEndpoints(): ReadonlyMap<j, aa>;
  modelsChanged(): q;
  stopProfileClients(): I<q>;
  emitError(a: j, b: unknown, c?: j): q;
  removedModelBackup(a: K): S | null;
  noteModelRemoved(a: K, b: T): q;
  providerAvailable(a: E): n;
  preference(): aq;
}
type c = { opencode: k | null; pi: k | null };
const r = new FinalizationRegistry<k>((a) => {
  try {
    N({ op: $(12), instance: a });
  } catch {
    return;
  }
});
function Y<T>(a: j, b: j, c: U = {}): T {
  return p(o<T>("json", JSON.stringify(N({ op: `${a}.${b}`, ...c }))));
}
const s = <T>(a: j, b: U = {}): T => Y<T>($(16), a, b),
  v = <T>(a: j, b: U = {}): T => Y<T>("workflowsLogic", a, b);
function t(b: b): k {
  const a = N({ op: $(10) });
  if (!g(a) || typeof a.instance !== "number") throw new Error($(7));
  r.register(b, a.instance);
  return a.instance;
}
const aw = (a: j): j | null => {
    const b = a.indexOf("/");
    return b > 0 ? a.slice(0, b) : null;
  },
  Q = (a: j, b: E, c: J): S => ({ agentId: a, provider: b, model: c.id, reasoningEffort: c.defaultReasoningEffort });
type a = EndpointChangeFailed;
type b = CustomEndpoints;
export class CustomEndpoints {
  readonly #a = t(this);
  readonly #b: ak;
  readonly #c: am;
  readonly #d: ap;
  readonly #e: ar;
  readonly #f: CustomEndpointsHooks;
  readonly #g = h.makeUnsafe(1);
  constructor(a: Z) {
    this.#b = a.store;
    this.#c = a.mailbox;
    this.#d = a.conversation;
    this.#e = a.providers;
    this.#f = a.hooks;
  }
  #h<T>(b: j, c: U = {}): T {
    return s<T>(b, { instance: this.#a, ...c });
  }
  #i(b: K[]): U {
    const c = v<j[]>($(18), { i: this.#a, a: b });
    return Object.fromEntries(c.map((a) => [a, this.#f.endpointHarness(a)]));
  }
  #j(a: E, b: K[]): U {
    const c = [...new Set(b.map((a) => a.providerAccountId ?? ""))];
    return Object.fromEntries(
      c.map((b) => [
        b,
        this.#e.hasProviderAccount(a, b) ? (this.#e.listedAccountModels(a, b || void 0) ?? null) : false,
      ]),
    );
  }
  available(): J[] {
    const c = this.#e.listModels(),
      d = this.#f.savedEndpoints(),
      g = d.size > 0,
      h = v<{ unchanged: n; m?: J[] }>($(29), {
        o: c,
        e: [...d],
        p: g ? this.#f.preference() : null,
        a: g ? this.#b.list().map((a) => [P(a), a]) : [],
        i: this.#a,
      });
    return h.unchanged ? c : (h.m ?? []);
  }
  serves(a: j, b: E): n {
    return this.#h<n>($(38), { modelId: a, provider: b });
  }
  servesClient(a: j, b: E, c: k | null): n {
    const d = aw(a);
    return this.#h<n>($(33), {
      modelId: a,
      provider: b,
      endpointHarness: d ? this.#f.endpointHarness(d) : null,
      clientRevision: c,
    });
  }
  pending(a: M): n {
    const b = this.#h<j[]>($(35), { harness: a });
    return b.some((b) => this.#f.endpointHarness(b) === a);
  }
  waits(a: M, b: j): n {
    return this.#h<n>($(39), { harness: a, endpointId: b });
  }
  committedRevision(): k {
    return this.#h<k>($(20));
  }
  #k(b: j, c: M): { revision: k; previous: c } {
    return v<{ revision: k; previous: c }>($(34), { i: this.#a, e: b, h: c, c: this.#f.endpointHarness(b) ?? c });
  }
  #l(b: j, c: c): q {
    v($(26), { i: this.#a, e: b, p: c });
  }
  runExclusive<T, E>(a: () => I<T, E>): I<T, E> {
    return this.#g.withPermit(D(a));
  }
  #m<T>(
    b: j,
    e: () => M,
    h: () => I<T, a>,
    c?: (a: b) => I<M | null, a>,
    d?: (a: b) => I<q, a>,
    i?: (a: M | null) => q,
  ): I<T, a> {
    return this.#g.withPermit(
      B({ self: this }, function* () {
        const o = c ? yield* c(this) : null,
          m = this.#k(b, e());
        this.#f.modelsChanged();
        yield* this.#f.stopProfileClients();
        const g = yield* w(
          B({ self: this }, function* () {
            if (d) yield* d(this);
            const b = yield* D(h);
            v($(31), { i: this.#a, r: m.revision });
            return b;
          }),
        );
        if (l.isSuccess(g)) {
          i?.(o);
          return g.value;
        }
        this.#l(b, m.previous);
        this.#f.modelsChanged();
        return yield* y(g.cause);
      }),
    );
  }
  readonly save = A($(15))(function* <T>(this: b, a: j, b: M, c: () => I<T, a>) {
    return yield* this.#m(a, () => b, c);
  }, G);
  readonly update = A($(14))(function* <T>(this: b, a: j, b: M, c: readonly j[], d: () => I<T, a>) {
    return yield* this.#m(
      a,
      () => b,
      d,
      (b) =>
        B({ self: b }, function* () {
          yield* b.#n(a, new Set(c));
          return b.#f.endpointHarness(a);
        }),
      void 0,
      (c) => {
        if (c !== null && c !== b) this.#o(a, c, b);
      },
    );
  }, G);
  #o(c: j, a: M, d: M): q {
    v($(19), { i: this.#a, e: c, f: a, t: d, a: this.#b.list() });
  }
  readonly #n = A($(2))(function* (this: b, e: j, c: ReadonlySet<j>) {
    if (c.size === 0) return;
    const d = v<{ r: J[]; g: Array<{ h: M; a: K[]; t: J | null }> }>($(22), {
      e: e,
      r: [...c],
      a: this.#b.list(),
      m: this.available(),
    });
    for (const { h, a, t } of d.g) {
      const b = t ?? this.#p(h, d.r);
      if (!b) continue;
      yield* this.#q(a, h, b);
    }
  }, G);
  #p(c: M, a: J[]): J | null {
    const b = this.#f.preference();
    return O(c, a, b) ?? (this.#f.providerAvailable(X) ? O(X, a, b) : null);
  }
  readonly #q = A($(11))(function* (this: b, b: K[], c: M, a: J) {
    if (a.provider !== c && b.some((a) => this.#r(a))) return yield* new R({ cause: new Error(V($(6))) });
    for (const c of b) yield* this.#f.applyAgentUpdate(Q(c.id, a.provider, a)).pipe(L);
  }, G);
  readonly remove = A($(13))(function* <T>(this: b, a: j, b: () => I<T, a>) {
    return yield* this.#m(
      a,
      () => this.#f.endpointHarness(a) ?? d,
      b,
      void 0,
      (b) => b.#s(a),
    );
  }, G);
  #t<T>(a: () => I<T, a>): I<T, a> {
    return this.#g.withPermit(
      B({ self: this }, function* () {
        yield* this.#f.stopProfileClients();
        return yield* D(a);
      }),
    );
  }
  readonly saveCustomAgent = A($(8))(function* <T>(this: b, a: () => I<T, a>) {
    return yield* this.#t(a);
  }, G);
  readonly removeCustomAgent = A($(5))(function* <T>(this: b, a: j, c: () => I<T, a>) {
    return yield* this.#t(() =>
      B({ self: this }, function* () {
        const d = this.#b.list().filter((b) => P(b) === "acp" && f(b.model) === a),
          e = d.length > 0 ? this.#u() : null;
        if (e) {
          if (d.some((a) => this.#r(a))) return yield* new R({ cause: new Error(V($(3))) });
          for (const a of d) yield* this.#f.applyAgentUpdate(Q(a.id, e.provider, e)).pipe(L);
        }
        return yield* D(c);
      }),
    );
  }, G);
  #u(): J | null {
    const b = this.available(),
      a = this.#f.preference(),
      c = [a.provider, ...e.filter((b) => b !== a.provider)];
    for (const d of c) {
      if (d === "acp" || !this.#f.providerAvailable(d)) continue;
      const c = O(d, b, a);
      if (c) return c;
    }
    return null;
  }
  clearReleased(b: M, c: k): q {
    if (v<n>($(30), { i: this.#a, h: b, r: c })) this.#f.modelsChanged();
  }
  readonly moveAgentsToHarness = A($(4))(function* (this: b, c: M) {
    const d = this.#b.list(),
      e = v<Array<[K, J]>>($(25), {
        i: this.#a,
        h: c,
        a: d,
        m: this.available().filter((a) => a.provider === c),
        s: [...this.#f.savedEndpoints()],
        x: this.#i(d),
      });
    for (const [a, b] of e) {
      this.#h($(21), { agentId: a.id });
      yield* this.#f.queueAgentUpdate(Q(a.id, c, b)).pipe(u((b) => F(() => this.#f.emitError($(0), b.cause, a.id))));
    }
  }, G).bind(this);
  abandonMovesTo(c: M): I<q> {
    return this.runExclusive(() =>
      B({ self: this }, function* () {
        const d = this.#b.list(),
          e = v<Array<[E, j[]]>>($(24), { i: this.#a, h: c, a: d, x: this.#i(d) });
        for (const [a, b] of e) yield* this.moveAgentsOffUnlistedModels(a, new Set(b));
      }),
    );
  }
  waitsForHarness(d: M): n {
    const c = this.#b.list();
    return v<n>($(27), { i: this.#a, h: d, a: c, x: this.#i(c) });
  }
  readonly #s = A($(9))(function* (this: b, e: j) {
    const c = this.available(),
      d = this.#b.list(),
      f = v<Array<[M, K[]]>>($(17), { i: this.#a, e: e, a: d, m: c, x: this.#i(d) });
    for (const [a, b] of f) {
      const d = this.#p(a, c);
      if (!d) continue;
      yield* this.#q(b, a, d);
    }
  }, G);
  hasAgentsOffList(c: E): n {
    const e = this.available().filter((a) => a.provider === c);
    if (e.length === 0) return false;
    const d = this.#b.list();
    return v<n>($(36), { i: this.#a, p: c, a: d, m: e, x: this.#i(d), c: this.#j(c, d) });
  }
  moveAccountAgentsOffUnlistedModels(a: E, c: j): I<q> {
    return this.runExclusive(() =>
      D(() => {
        const d = new Set(
          this.#b
            .list()
            .filter((b) => P(b) === a && b.providerAccountId === c)
            .map((a) => a.id),
        );
        return d.size ? this.moveAgentsOffUnlistedModels(a, d) : H;
      }),
    );
  }
  moveAgentsOffModelsUnlistedTwice(c: E): I<q> {
    return D(() => {
      const e = this.available().filter((a) => a.provider === c);
      if (e.length === 0) return H;
      const d = this.#b.list(),
        f = new Set(v<j[]>($(23), { i: this.#a, p: c, a: d, m: e, x: this.#i(d), c: this.#j(c, d) }));
      return f.size ? this.moveAgentsOffUnlistedModels(c, f) : H;
    });
  }
  readonly moveAgentsOffUnlistedModels = A($(1))(function* (this: b, c: E, e?: ReadonlySet<j>) {
    const g = this.available().filter((a) => a.provider === c);
    if (g.length === 0) return;
    const d = this.#b.list(),
      h = v<Array<{ a: K; p: { v: n; b: n; t: { i: j; e: S["reasoningEffort"] } | null; r: T } }>>($(32), {
        i: this.#a,
        p: c,
        a: d,
        m: g,
        l: e ? [...e] : null,
        d: i(c),
        x: this.#i(d),
        c: this.#j(c, d),
      });
    for (const { a: b, p: a } of h) {
      const d = a.b ? this.#f.removedModelBackup(b) : null,
        c = d ? [d] : [];
      if (a.t) c.push({ agentId: b.id, model: a.t.i, reasoningEffort: a.t.e });
      if (c.length === 0) continue;
      yield* z(c.map((a) => D(() => this.#f.applyAgentUpdate(a))))
        .pipe(L)
        .pipe(
          C({
            onFailure: (a) => this.#f.emitError($(0), a.cause, b.id),
            onSuccess: (b) => {
              if (!a.v) this.#f.noteModelRemoved(b, a.r);
            },
          }),
        );
    }
  }, G).bind(this);
  #r(a: K): n {
    return (
      this.#c.hasUnfinishedDelivery(a.id) ||
      !!(
        this.#d.workingSnapshot(a.id)?.activeTurnId ??
        (a.threadId ? this.#b.database.readConversationRuntime(a.id, a.threadId).activeTurnId : null)
      )
    );
  }
}
export class EndpointChangeFailed extends W.TaggedError<EndpointChangeFailed>()("EndpointChangeFailed", {
  cause: W.Defect(),
}) {}
const R = EndpointChangeFailed,
  { rewrap: L } = m(R);

export { L as toEndpointChangeFailed };
