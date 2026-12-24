import { randomUUID as aG } from "node:crypto";
import { sortConversationMessages as n } from "@openbot/contracts/conversation-order";
import type * as n0 from "@openbot/contracts/ipc";
import { Result as an, Schema as aR, Effect as o } from "effect";
import type { AgentClient as aH } from "../agent-client";
import type { AgentStore as aN } from "../agent-store";
import { causeHelpers as ag } from "../effect-boundary";
import { createNativeRequest,requireNative as aa,nativeDocument as V } from "../native-request";
import type{ActiveHostedSiteConversationEvent, PendingHostedSiteTerminalEvent as b} from "../openbot-database";
import type { AppServerRequest as ah, DynamicToolCallParams as Q } from "../protocol";
import { bridgeValue as ao } from "../rust-backend";
import type { ConversationRuntime as W } from "./conversation-runtime";

import type {
  HostedSiteApprovalDetails as E,
  HostedSiteApprovalTarget,
  HostedSiteCoordinatorOptions,
  HostedSiteMutationContext,
  HostedSiteMutationResult as L,
} from "./hosted-site-coordinator-types";
import type { HostedSiteMutationTool as N } from "./hosted-site-events";
import type { OpenBotToolResponse as p } from "./routine-tools-types";
import { workspaceWritableRoots as q, checkAgentFolders as z } from "./workspace-sandbox";

export type { HostedSiteApprovalTarget, HostedSiteMutationContext } from "./hosted-site-coordinator-types";
export interface AgentHostedSites {
  list(): o.Effect<n0.HostedSiteList, HostedSiteOperationFailed>;
  publish(
    input: n0.PublishHostedSiteInput,
    allowedRoots: readonly string[],
  ): o.Effect<n0.HostedSiteSummary, HostedSiteOperationFailed>;
  replace(
    input: n0.PublishHostedSiteInput & {
      siteId: string;
    },
    allowedRoots: readonly string[],
  ): o.Effect<n0.HostedSiteSummary, HostedSiteOperationFailed>;
  delete(siteId: string): o.Effect<void, HostedSiteOperationFailed>;
}
const d = "openbot/hosted-site-mutation";

export { d as HOSTED_SITE_APPROVAL_METHOD };

const j = new FinalizationRegistry<number>((aj) => {
  try {
    sv<null>("hdp", aj);
  } catch {
    return;
  }
});
function sv<T>(op: string, ...a: unknown[]): T {
  return aa(
    V<T>(
      "json",
      JSON.stringify(
        ao({
          op: `schedulerVoiceLogic.${op}`,
          a,
        }),
      ),
    ),
  );
}
type SiteAction = n0.HostedSiteConversationEventAction;
type ParsedSiteArguments =
  | { action: "delete"; siteId: string }
  | { action: "publish"; siteId: null; publish: n0.PublishHostedSiteInput }
  | { action: "replace"; siteId: string; replace: n0.PublishHostedSiteInput & { siteId: string } };
interface AppendPlan { append: Parameters<aN["database"]["appendConversationMessage"]>[0]; activeEvent: ActiveHostedSiteConversationEvent | null }
const siteEvents = createNativeRequest("openbot_hosted_site_events", "utf8_growing");
export function hostedSiteEvent<T>(request: object): T {
  const result = siteEvents.read<T & { error?: unknown }>("envelope", request);
  if (typeof result.error === "string") throw new Error(result.error);
  return result;
}
const parseSiteArguments = (request: object, args: unknown) =>
  hostedSiteEvent<ParsedSiteArguments>({ op: "parseSiteArguments", ...request, arguments: args ?? null });
const mutationResult = (action: SiteAction, siteId: string | null, site: n0.HostedSiteSummary | null, eventDetails: n0.HostedSiteConversationEventDetails | null) =>
  hostedSiteEvent<L>({ op: "mutationResult", action, siteId, site, eventDetails });
function A(a:number):string{
  return sv<string>("txt", a);
}
function m(aS: HostedSiteCoordinator): number {
  const O = sv<number>("hcr");
  j.register(aS, O);
  return O;
}
export class HostedSiteCoordinator {
  readonly #p = m(this);
  readonly #s: aN;
  readonly #e: W;
  readonly #m: AgentHostedSites | null;
  readonly #f: (code: string, error: unknown, agentId?: string) => void;
  readonly #n: (code: string, error: unknown, agentId: string) => void;
  readonly #t: () => boolean;
  readonly #w: (text: string) => string;
  readonly #g = new Map<string, () => void>();
  #a: NodeJS.Timeout | null = null;
  constructor(h: HostedSiteCoordinatorOptions) {
    this.#s = h.store;
    this.#e = h.conversation;
    this.#m = h.hostedSites;
    this.#f = h.emitError;
    this.#n = h.reportFailure;
    this.#t = h.isStopping;
    this.#w = h.redact;
  }
  restore(): void {
    this.#h();
    this.#i();
  }
  listSites(): o.Effect<n0.HostedSiteList, HostedSiteOperationFailed> {
    return this.#d().list();
  }
  readonly prepareApproval = o.fn(A(100))(function* (this: HostedSiteCoordinator, R: aH, F: ah, B: Q, a0: N) {
    const P = B.threadId;
    const ai = B.turnId;
    const G = this.#e.agentForThread(P);
    if (!ai || !G) {
      R.respondError(F.id, {
        code: -32602,
        message: A(101),
      });
      return null;
    }
    const r = yield* o.result(this.#j(B, a0));
    if (an.isFailure(r)) {
      if (R.running) R.respond(F.id, this.#o(r.failure.cause));
      this.#f(A(102), r.failure.cause);
      return null;
    }
    const ap = r.success;
    return sv<{
      approval: n0.AgentApproval;
      mutation: HostedSiteMutationContext;
    }>("hap", F.id, G, this.#e.publicThreadId(G, P), ai, aG(), B, ap);
  });
  readonly resolveApproval = o.fn(A(103))(function* (
    this: HostedSiteCoordinator,
    g: HostedSiteMutationContext,
    c: HostedSiteApprovalTarget,
    ak: "accept" | "decline",
  ) {
    const S = g.eventDetails;
    if (ak === A(213)) {
      this.#c(g, "cancelled", S, () => {
        c.client.respondError(c.id, {
          code: -32001,
          message: A(104),
        });
      });
      return;
    }
    try {
      this.#q(g, "running", S);
    } catch (aT) {
      try {
        c.client.respondError(c.id, {
          code: -32603,
          message: A(105),
        });
      } catch (H) {
        this.#f(A(106), H, c.agentId);
      }
      this.#f(A(107), aT, c.agentId);
      return;
    }
    const C = yield* o.result(this.#k(g));
    if (an.isFailure(C)) {
      const aq = C.failure.cause;
      this.#c(g, "failed", S, () => {
        c.client.respond(c.id, this.#o(aq));
      });
      this.#n(A(102), aq, c.agentId);
    }
    if (an.isSuccess(C)) {
      const I = C.success;
      this.#c(g, "succeeded", I.eventDetails, () => {
        c.client.respond(c.id, I.response);
      });
    }
  }, o.uninterruptible);
  forgetAgent(ar: string): void {
    const { empty: aU, keep: a1 } = sv<{
      empty: boolean;
      keep: string[];
    }>("hfa", this.#p, ar);
    for (const a2 of this.#g.keys()) {
      if (!a1.includes(a2)) this.#g.delete(a2);
    }
    if (aU && this.#a) {
      clearTimeout(this.#a);
      this.#a = null;
    }
  }
  dispose(): void {
    if (this.#a) clearTimeout(this.#a);
    this.#a = null;
    sv<null>("hcl", this.#p);
    this.#g.clear();
  }
  #o(ab: unknown): p {
    return sv<p>("htf", this.#w(ab instanceof Error ? ab.message : String(ab)));
  }
  #d(): AgentHostedSites {
    if (!this.#m) throw new Error(A(108));
    return this.#m;
  }
  readonly #j = o.fn("HostedSiteCoordinator.approvalDetails")(function* (
    this: HostedSiteCoordinator,
    aI: Q,
    aO: N,
  ): o.fn.Return<
    E & {
      action: n0.HostedSiteConversationEventAction;
    },
    HostedSiteOperationFailed
  > {
    const D = yield* f(() => parseSiteArguments({ mode: "approval", tool: aO }, aI.arguments));
    const a3 = D.siteId === null ? null : yield* this.#r(D.siteId);
    const at = hostedSiteEvent<E>({ op: "approvalDetails", tool: aO, parsed: D, site: a3 });
    return {
      ...at,
      action: D.action,
    };
  });
  readonly #r = o.fn("HostedSiteCoordinator.ownedSite")(function* (this: HostedSiteCoordinator, aJ: string) {
    const a4 = yield* f(() => this.#d());
    const { sites: aV } = yield* a4.list();
    const aP = aV.find((ac) => ac.id === aJ);
    if (aP) return aP;
    return yield* new HostedSiteOperationFailed({
      cause: new Error(A(109)),
    });
  });
  readonly #k = o.fn("HostedSiteCoordinator.executeMutation")(function* (
    this: HostedSiteCoordinator,
    v: HostedSiteMutationContext,
  ): o.fn.Return<L, HostedSiteOperationFailed> {
    const i = yield* f(() => parseSiteArguments({ mode: "mutation", action: v.action }, v.params.arguments));
    if (i.action === "delete") {
      const a6 = yield* f(() => this.#d());
      yield* a6.delete(i.siteId);
      return mutationResult("delete", i.siteId, null, v.eventDetails);
    }
    const au = yield* f(() => this.#e.requireKnownAgent(v.agentId));
    yield* z(au);
    const av = q(au, this.#s.sharedRoot);
    const aQ = yield* f(() => this.#d());
    const a5 = i.action === "publish" ? yield* aQ.publish(i.publish, av) : yield* aQ.replace(i.replace, av);
    return mutationResult(i.action, i.siteId, a5, null);
  });
  #q(
    aw: HostedSiteMutationContext,
    aK: n0.HostedSiteConversationEventStatus,
    ax: n0.HostedSiteConversationEventDetails,
    ad = new Date().toISOString(),
  ): void {
    let ay: unknown;
    for (let az = 0; az < 2; az += 1) {
      try {
        this.#v(aw, aK, ax, ad);
        return;
      } catch (aW) {
        ay = aW;
      }
    }
    throw ay;
  }
  #u(
    X: HostedSiteMutationContext,
    aL: n0.HostedSiteConversationEventStatus,
    aA: n0.HostedSiteConversationEventDetails,
    ae?: string,
  ): boolean {
    try {
      this.#q(X, aL, aA, ae);
      return true;
    } catch (aX) {
      this.#f(A(107), aX, X.agentId);
      return false;
    }
  }
  #c(
    Y: HostedSiteMutationContext,
    aM: Exclude<n0.HostedSiteConversationEventStatus, "running">,
    aB: n0.HostedSiteConversationEventDetails,
    J?: () => void,
  ): void {
    const aY = sv<b>(
      "htr",
      this.#p,
      Y,
      aM,
      aB,
      this.#s.ensureThreadIdNow(Y.agentId),
      new Date().toISOString(),
      J !== undefined,
    );
    if (J) this.#g.set(aY.markerCommandId, J);
    this.#b();
  }
  #h(): void {
    sv<null>("hrp", this.#p, this.#s.database.pendingHostedSiteTerminalEvents());
    this.#b();
  }
  #b(): void {
    for (const [aZ, u] of sv<[string, b][]>("hfe", this.#p)) {
      let aC = false;
      try {
        this.#s.database.recordPendingHostedSiteTerminalEvent(u);
        aC = true;
      } catch (a$) {
        this.#f(A(107), a$, u.agentId);
      }
      const aD = sv<HostedSiteMutationContext>("htc", u);
      const K = this.#u(aD, u.status, u.details, u.createdAt);
      if (sv<boolean>("hff", this.#p, aZ, aC, K)) {
        const Z = this.#g.get(aZ);
        this.#g.delete(aZ);
        if (Z) {
          try {
            Z();
          } catch (a_) {
            this.#f(A(106), a_, u.agentId);
          }
        }
      }
    }
    if (sv<boolean>("hhp", this.#p)) this.#l();
  }
  #l(): void {
    if (this.#a || this.#t()) return;
    this.#a = setTimeout(() => {
      this.#a = null;
      this.#b();
    }, 1_000);
    this.#a.unref?.();
  }
  #v(
    k: HostedSiteMutationContext,
    U: n0.HostedSiteConversationEventStatus,
    aE: n0.HostedSiteConversationEventDetails,
    af: string,
  ): void {
    const s = this.#s.database;
    this.#e.withConversationTransaction(k.agentId, ({ threadId: al, snapshot: l }) => {
      const $ = hostedSiteEvent<AppendPlan>({ op: "appendEventPlan", context: k, status: U, details: aE, threadId: al, createdAt: af });
      if (!l.messages.some((aF) => aF.id === $.append.message.id)) {
        l.messages.push($.append.message);
        n(l.messages);
        l.revision = s.appendConversationMessage({
          ...$.append,
          activeTurnId: l.activeTurnId,
        });
      }
      if ($.activeEvent) s.recordActiveHostedSiteConversationEvent($.activeEvent);
      else if (U !== "running") {
        s.deleteActiveHostedSiteConversationEvent(k.agentId, k.operationId);
        s.deletePendingHostedSiteTerminalEvent(k.agentId, k.operationId, U);
      }
      return {
        result: undefined,
        snapshot: l,
      };
    });
  }
  #i(): void {
    const M = this.#s.database.activeHostedSiteConversationEvents();
    const am = sv<HostedSiteMutationContext[]>("hrc", this.#p, M);
    for (const _ of am) {
      this.#c(_, "interrupted", _.eventDetails);
    }
  }
}
export class HostedSiteOperationFailed extends aR.TaggedError<HostedSiteOperationFailed>()(
  "HostedSiteOperationFailed",
  {
    cause: aR.Defect(),
  },
) {}
const { sync: f, rewrap: toHostedSiteOperationFailed } = ag(HostedSiteOperationFailed);

export { toHostedSiteOperationFailed };
