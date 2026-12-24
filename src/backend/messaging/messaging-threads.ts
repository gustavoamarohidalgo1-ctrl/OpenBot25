import { randomUUID as ay } from "node:crypto";
import type { AgentProviderRef as at } from "@openbot/contracts/agent-providers";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type {
  ConversationSnapshot as al,
  MessagingPlatform as ar,
  AgentEvent as az,
  ConversationMessage as H,
  RoutineResultConnectionOption as N,
} from "@openbot/contracts/ipc";
import type { DynamicRecord as F } from "@openbot/contracts/runtime-values";
import { sourceText as aA } from "@openbot/i18n/source";
import { createOpenBotLogger as ao } from "@openbot/logging";
import { Result as aB, Schema as aC, Deferred as ai, Effect as j, type Scope } from "effect";
import { type OpenBotToolResponse as I, openBotToolResult as L, openBotToolFailure as y } from "../agent/routine-tools";
import type { AttachmentOperationError as S } from "../attachment-effects";
import { causeHelpers as ax } from "../effect-boundary";
import type { MailboxStore as ac, MessagingOrigin as C } from "../mailbox-store";
import { nativeDocument as ah, requireNative as aj } from "../native-request";
import type { OpenBotDatabase as ae } from "../openbot-database";
import { bridgeValue as ad } from "../rust-backend";
import { type MessagingHistoryStore, messagingHistoryStore } from "./messaging-history-store";
import { messagingMemoryStore, type MessagingMemoryStore as O } from "./messaging-memory-store";
import { type MessagingPromptInput as am, REPLY_CHARACTERS as au } from "./messaging-prompt";
import { messagingStoppedTextNative as P, messagingPromptTextNative as R } from "./messaging-prompt-native";
import type { MessagingOperationFailed as E } from "./messaging-service";
import { type MessagingLink as A, type MessagingPingInput as Q, MessagingStore as Z } from "./messaging-store";
import type {
  MessagingAnswerFile as aa,
  MessagingOutbound as ab,
  TeammateRequest as af,
  MessagingActivity as B,
  MessagingPostFailure as D,
  MessagingPromptContext as G,
  MessagingTelegramMention as J,
  MessagingDiscordMention as K,
  MessagingSlackMention as M,
  MessagingHistory as U,
  MessagingReceiveResult as V,
  MessagingHistoryScope as X,
  MessagingMentionResult as z,
} from "./messaging-threads-types";
import { parseMessagingOutboundTool as ag, parseMessagingTool as aq } from "./messaging-tools";
import * as n0 from "./messaging-types";

export type {
  MessagingActivity,
  MessagingAnswerFile,
  MessagingDiscordMention,
  MessagingDiscordSend,
  MessagingHistory,
  MessagingHistoryScope,
  MessagingMentionResult,
  MessagingPostFailure,
  MessagingPostPing,
  MessagingReceiveInput,
  MessagingSlackMention,
  MessagingSlackSend,
  MessagingStopReason,
  MessagingTelegramMention,
  MessagingTelegramSend,
} from "./messaging-threads-types";

export interface MessagingThreadsHooks {
  schedule(eP: string): void;
  queueChanged(eQ: string): void;
  busy(eR: string, fe: string): boolean;
  laneBusy(eS: string, fq: string | null): boolean;
  interrupt(eT: string, ff: string, ey: string): j.Effect<void, MessagingThreadFailed>;
  forgetThread(ez: string): j.Effect<void, MessagingThreadFailed>;
  ownChat(eA: string): boolean;
  appendSystemMessage(eU: string, dM: string | null, eV: H): void;
  contextSession(eW: string, eB: string): string | null;
  progressUpdates(eX: string): at | null;
}

const dN = ao("messaging-threads");
const aZ = 5_000;
const aF = 15_000;
const aK = "The platform did not answer, or it limits reads now. Try again in a minute.";

const aP = new FinalizationRegistry<number>((cR) => {
  try {
    ad({ op: "messagingThreadsFlow.drop", i: cR });
  } catch {
    return;
  }
});

function aD<T>(op: string, dr: F): T {
  return aj(ah<T>("json", JSON.stringify(ad({ op: `backendMediumLogic.${op}`, ...dr }))));
}

function aG<T = undefined>(eC: string, ds: F = {}): T {
  return aj(ah<T>("json", JSON.stringify(ad({ op: `messagingThreadsFlow.${eC}`, ...ds }))));
}

const aY = (dt: U, ev: "channel" | "conversation"): I => aD<I>("messagingHistoryResult", { h: dt, s: ev });

export const MESSAGING_NOT_RUNNING = "This connection does not run now.";
export const TELEGRAM_LINKED_CHATS =
  "Each Telegram connection is one chat that the user linked in OpenBot. A group where somebody added the bot in Telegram is not linked, and a mention or /start there does not link it. For a Telegram chat that is not here, tell the user to open Marketplace > Apps > Telegram, select Link a chat, then Add to a group or Open a direct chat, and select the chat in Telegram. It then shows as a new connection.";
export const PLATFORM_NAMES: Record<ar, string> = {
  slack: "Slack",
  discord: "Discord",
  telegram: "Telegram",
  whatsapp: "WhatsApp",
  "whatsapp-agent": "WhatsApp",
};

export class MessagingThreads {
  readonly store: Z;
  readonly memories: O;
  readonly history: MessagingHistoryStore;
  #r: ae;
  #a: ac;
  #d: MessagingThreadsHooks;
  #b: number;
  #n = new Set<(eD: B) => void>();
  #h = new Map<string, ai.Deferred<void>>();
  #s = false;
  #i: ((fr: A, fg: C) => j.Effect<G, E>) | null = null;
  #o: ((fs: A) => boolean) | null = null;
  #l: ((ft: A) => boolean) | null = null;
  #j: ((fu: A, fk: X, fl: number, fh: n0.HistoryFilter) => j.Effect<U | null, E>) | null = null;
  #f: ab | null = null;
  #g: ((eY: K) => j.Effect<z>) | null = null;
  #c: ((eZ: J) => j.Effect<z>) | null = null;
  #e: ((fa: M) => j.Effect<z>) | null = null;

  constructor(aT: ae, du: ac, ew: MessagingThreadsHooks) {
    this.store = new Z(aT);
    this.memories = messagingMemoryStore(aT);
    this.history = messagingHistoryStore(aT);
    this.#r = aT;
    this.#a = du;
    this.#d = ew;
    const cd = aG<{ instance: number }>("create");
    if (typeof cd.instance !== "number") {
      throw new Error("Native operation is unavailable.");
    }
    this.#b = cd.instance;
    aP.register(this, this.#b, this);
  }

  dispose() {
    if (this.#s) {
      return;
    }
    this.#s = true;
    aP.unregister(this);
    aG("drop", { i: this.#b });
  }

  onActivity(bE: (eE: B) => void): () => void {
    this.#n.add(bE);
    return () => this.#n.delete(bE);
  }

  setContextSource(dO: ((fv: A, fi: C) => j.Effect<G, E>) | null) {
    this.#i = dO;
  }

  setOwnerPostSource(dP: ((fw: A) => boolean) | null) {
    this.#o = dP;
  }

  setEveryMessageSource(dQ: ((fx: A) => boolean) | null) {
    this.#l = dQ;
  }

  setHistorySource(dR: ((fy: A, fm: X, fo: number, fj: n0.HistoryFilter) => j.Effect<U | null, E>) | null) {
    this.#j = dR;
  }

  setOutbound(cS: ab | null) {
    this.#f = cS;
  }

  keysUnreadable(bF: string): boolean {
    return this.#f?.keysUnreadable(bF) === true;
  }

  setMentionHandler(dv: ((fb: K) => j.Effect<z>) | null) {
    this.#g = dv;
  }

  workflowMention(dw: K): j.Effect<z> {
    return this.#g ? this.#g(dw) : j.succeed("none");
  }

  setSlackMentionHandler(dx: ((fc: M) => j.Effect<z>) | null) {
    this.#e = dx;
  }

  slackWorkflowMention(dy: M): j.Effect<z> {
    return this.#e ? this.#e(dy) : j.succeed("none");
  }

  readonly discordSend = j.fn("MessagingThreads.discordSend")(function* (
    this: MessagingThreads,
    ba,
    eF,
  ): j.fn.Return<{ posted: true } | { failure: D }> {
    const cy = this.store.connection(ba);
    if (!cy?.enabled || cy.platform !== "discord") {
      return { failure: "gone" };
    }
    const bG = this.#f;
    if (!bG) {
      return { failure: "not-running" };
    }
    return yield* bG.discord(ba, eF);
  });

  setTelegramMentionHandler(dz: ((fd: J) => j.Effect<z>) | null) {
    this.#c = dz;
  }

  workflowTelegramMention(dA: J): j.Effect<z> {
    return this.#c ? this.#c(dA) : j.succeed("none");
  }

  readonly telegramSend = j.fn("MessagingThreads.telegramSend")(function* (
    this: MessagingThreads,
    bb,
    eG,
  ): j.fn.Return<{ posted: true } | { failure: D }> {
    const cz = this.store.connection(bb);
    if (!cz?.enabled || cz.platform !== "telegram") {
      return { failure: "gone" };
    }
    const bH = this.#f;
    if (!bH) {
      return { failure: "not-running" };
    }
    return yield* bH.telegram(bb, eG);
  });

  readonly slackSend = j.fn("MessagingThreads.slackSend")(function* (
    this: MessagingThreads,
    bc,
    eH,
  ): j.fn.Return<{ posted: true } | { failure: D }> {
    const cA = this.store.connection(bc);
    if (!cA?.enabled || cA.platform !== "slack") {
      return { failure: "gone" };
    }
    const bI = this.#f;
    if (!bI) {
      return { failure: "not-running" };
    }
    return yield* bI.slack(bc, eH);
  });

  readonly outboundTool = j.fn("MessagingThreads.outboundTool")(function* (
    this: MessagingThreads,
    ce,
    dS,
    dT,
    eI,
    cB,
  ): j.fn.Return<I, S> {
    if (
      dT === "messaging_history" &&
      (this.store.linkForThread(dS.threadId) || this.#a.turnServesExternalChat(ce, dS.turnId))
    ) {
      return y(aG<string>("ee"));
    }
    const aH = ag(dT, eI);
    if ("error" in aH) {
      return y(aH.error);
    }
    const cf = this.store.connections().filter((dU) => dU.enabled);
    if (aH.tool === "messaging_list_places" && !aH.connection) {
      const bj = [];
      for (const bJ of cf) {
        const cC = this.#f?.stopped(bJ.connectionId);
        bj.push({
          record: bJ,
          stopped: cC ? yield* P(PLATFORM_NAMES[bJ.platform], cC) : null,
        });
      }
      return L(
        aG<F>("pl", {
          c: bj,
          n: TELEGRAM_LINKED_CHATS,
        }),
      );
    }
    const aM = cf.find((cD) => cD.connectionId === aH.connection);
    if (!aM) {
      return y(aG<string>("ne"));
    }
    const aN = this.#f;
    if (!aN) {
      return y(MESSAGING_NOT_RUNNING);
    }
    const cE = aN.stopped(aM.connectionId);
    if (cE) {
      return y(yield* P(PLATFORM_NAMES[aM.platform], cE));
    }
    if (aH.tool === "messaging_history") {
      const cT = yield* aN.history(aM.connectionId, aH.place, aH.limit, aH.filter).pipe(
        j.timeout(aF),
        j.catch(() => j.succeed({ error: aK })),
      );
      if ("error" in cT) {
        return y(cT.error);
      }
      return aY(cT.history, "channel");
    }
    const dV =
      aH.tool === "messaging_list_places"
        ? yield* aN.places(aM.connectionId).pipe(
            j.timeout(aF),
            j.catch(() => j.succeed({ error: "The platform did not answer. Try again in a minute." })),
          )
        : yield* aN
            .post(
              aM.connectionId,
              { platformChannelId: aH.place, replyThreadId: aH.replyTo },
              aH.text,
              aH.files.length ? yield* cB(aH.files) : [],
              aH.embeds,
            )
            .pipe(j.provideService(n0.WhatsAppPostNeedsConfirmation, true));
    const bK = aD<{ e: string | null; p: Q | null; r: F }>("messagingOutboundPlan", {
      c: aH,
      r: aM,
      a: ce,
      w: dV,
    });
    if (bK.p) {
      yield* this.recordPings(bK.p);
    }
    if (bK.e !== null) {
      return y(bK.e);
    }
    return L(bK.r);
  });

  readonly recordPings = j.fn("MessagingThreads.recordPings")(function* (this: MessagingThreads, dl) {
    yield* j
      .try(() => {
        const { connectionId: bd, platformChannelId: aL, threadKey: bB } = dl;
        const eJ = this.store.linkByKey(bd, aL, bB) !== null && !this.store.pings(bd, aL, bB).length;
        const cg = aD<Q | null>("messagingPingPlan", {
          v: dl,
          s: eJ,
          l: au,
        });
        if (cg) {
          this.store.savePings(cg);
        }
      })
      .pipe(
        j.catch((ch) =>
          j.sync(() =>
            dN.warn("A ping was not recorded.", {
              error: ch.cause instanceof Error ? ch.cause.name : "unknown",
            }),
          ),
        ),
      );
  });

  readonly deliver = j.fn("MessagingThreads.deliver")(function* (
    this: MessagingThreads,
    be,
    dB,
    cU,
  ): j.fn.Return<{ posted: true } | { failure: D }> {
    if (!this.store.connection(be)?.enabled) {
      return { failure: "gone" };
    }
    const bL = this.#f;
    if (!bL) {
      return { failure: "not-running" };
    }
    const dW = yield* bL.post(be, { platformChannelId: dB, replyThreadId: null }, cU, []);
    return aD<{ posted: true } | { failure: D }>("messagingDeliverResult", { a: dW });
  });

  readonly destinationOptions = j.fn("MessagingThreads.destinationOptions")(function* (
    this: MessagingThreads,
  ): j.fn.Return<N[]> {
    const bM = this.#f;
    const ci = this.store.connections().filter((dX) => dX.enabled);
    const dC = yield* j.forEach(
      ci,
      (dY) =>
        bM
          ? bM.places(dY.connectionId).pipe(
              j.timeout(aF),
              j.catch(() => j.succeed({ error: MESSAGING_NOT_RUNNING })),
            )
          : j.succeed({ error: MESSAGING_NOT_RUNNING }),
      { concurrency: "unbounded" },
    );
    return aD<N[]>("messagingDestinationOptions", {
      r: ci,
      a: dC,
    });
  });

  readonly tool = j.fn("MessagingThreads.tool")(function* (this: MessagingThreads, bN, dZ, ea, eK, eL): j.fn.Return<I> {
    const aU = aq(eK, eL);
    if ("error" in aU) {
      return y(aU.error);
    }
    switch (aU.tool) {
      case "messaging_remember": {
        const cV = aD<{ e: string | null; i: Parameters<O["saveAutomatic"]>[1] }>("messagingRememberPlan", {
          l: bN,
          c: aU,
          t: dZ,
          d: ea,
        });
        if (cV.e !== null) {
          return y(cV.e);
        }
        const bn = aB.try(() => this.memories.saveAutomatic(bN.connectionId, cV.i));
        if (aB.isFailure(bn)) {
          return y(bn.failure instanceof Error ? bn.failure.message : String(bn.failure));
        }
        return L({
          accepted: true,
          memoryId: bn.success.id,
          count: this.memories.count(bN.connectionId),
          limit: INPUT_LIMITS.messagingMemories,
        });
      }
      case "messaging_forget_memory":
        return L(
          aG<F>("fm", {
            d: this.memories.delete(bN.connectionId, aU.memoryId),
          }),
        );
      case "messaging_history": {
        const cF = this.#j;
        const bv = cF
          ? yield* cF(bN, aU.scope, aU.limit, aU.filter).pipe(
              j.timeout(aF),
              j.map((ex) => ({ value: ex })),
              j.catch(() => j.succeed(null)),
            )
          : null;
        if (!bv) {
          return y(aK);
        }
        if (!bv.value) {
          return y(MESSAGING_NOT_RUNNING);
        }
        return aY(bv.value, aU.scope);
      }
    }
  });

  readonly receive = j.fn("MessagingThreads.receive")(function* (
    this: MessagingThreads,
    cm,
  ): j.fn.Return<V, MessagingThreadFailed> {
    if (this.#a.deliveryForKey(cm.idempotencyKey)) {
      return { status: "duplicate" };
    }
    const eb = this.store.ensureLink(aD<Parameters<Z["ensureLink"]>[0]>("messagingLinkInput", { i: cm }));
    const aQ = eb.agentId;
    const bO = this.#h.get(aQ);
    const bf = ai.makeUnsafe<void>();
    this.#h.set(aQ, bf);
    return yield* j
      .gen({ self: this }, function* () {
        if (bO) {
          yield* ai.await(bO);
        }
        return yield* this.#v(aQ, eb, cm);
      })
      .pipe(
        j.ensuring(
          j.sync(() => {
            ai.doneUnsafe(bf, j.void);
            if (this.#h.get(aQ) === bf) {
              this.#h.delete(aQ);
            }
          }),
        ),
      );
  }, j.uninterruptible);

  #v = j.fn("MessagingThreads.admit")(function* (
    this: MessagingThreads,
    bw,
    bP,
    dm,
  ): j.fn.Return<V, MessagingThreadFailed> {
    const bQ = yield* aJ(() => this.store.links(bw).flatMap((cG) => this.#a.unresolvedMessagingDeliveries(cG.linkId)));
    const cH = bQ.map(({ delivery: cW }) => this.#a.messagingOrigin(cW.id)?.authorId ?? null);
    if (
      aG<boolean>("qb", {
        c: bQ,
        a: cH,
        u: dm.origin.authorId,
      })
    ) {
      return { status: "busy", link: bP };
    }
    const dD = this.#d.busy(bw, bP.linkId);
    const dE = yield* this.#a
      .enqueue(aD<Parameters<ac["enqueue"]>[0]>("messagingEnqueueInput", { i: dm, l: bP }))
      .pipe(toMessagingThreadFailed);
    const bo = dE.deliveries[0]?.id;
    if (!bo) {
      return yield* new MessagingThreadFailed({
        cause: new Error(aA("error.agent.queuedMessageCreateFailed")),
      });
    }
    yield* aJ(() => this.store.touch(bP.linkId));
    this.#d.schedule(bw);
    return { status: "queued", link: bP, deliveryId: bo, waiting: dD };
  });

  threadForDelivery(cn: string): string | null {
    const cI = this.#a.messagingOrigin(cn);
    return cI ? (this.store.link(cI.linkId)?.threadId ?? null) : null;
  }

  received(bx: string): boolean {
    return this.#a.deliveryForKey(bx) !== null;
  }

  ownsDelivery(co: string): boolean {
    return this.#a.messagingOrigin(co) !== null;
  }

  readonly prepare = j.fn("MessagingThreads.prepare")(function* (
    this: MessagingThreads,
    aR,
  ): j.fn.Return<{ threadId: string; text: string } | null, MessagingThreadFailed> {
    const bp = this.#a.messagingOrigin(aR.delivery.id);
    if (!bp) {
      return null;
    }
    const aI = this.store.link(bp.linkId);
    if (!aI) {
      return null;
    }
    if (aR.delivery.sender.kind === "agent") {
      return { threadId: aI.threadId, text: aR.delivery.text };
    }
    const bR = yield* this.#q(aI, bp);
    if (bR.cursor) {
      this.store.touch(aI.linkId, bR.cursor);
    }
    const cX = this.memories.list(aI.connectionId);
    const cp = aD<{ p: am; m: string; d: string | null }>("messagingPromptPlan", {
      i: this.#b,
      c: this.store.connection(aI.connectionId),
      l: aI,
      o: bp,
      p: bR,
      m: cX,
      u: this.#o?.(aI) === true,
      e: this.#l?.(aI) === true,
      t: aR.delivery.text,
      s: this.#d.contextSession(aI.agentId, aI.threadId),
    });
    const bk = cp.p;
    const dn =
      cp.d !== null
        ? {
            s: cp.d,
            t: yield* R({ ...bk, guidanceRead: true }),
          }
        : undefined;
    aG("p2", {
      i: this.#b,
      d: aR.delivery.id,
      l: aI.linkId,
      m: cp.m,
      ...(dn ? { x: dn } : {}),
    });
    return {
      threadId: aI.threadId,
      text: yield* R({ ...bk, guidanceRead: false }),
    };
  });

  delta(cq: string): { sessionId: string; text: string } | undefined {
    return (
      aD<{ sessionId: string; text: string } | null>("messagingPreparedDelta", {
        i: this.#b,
        d: cq,
      }) ?? undefined
    );
  }

  sendsDelta(cr: string, cJ: string): boolean {
    return aG<boolean>("sd", { i: this.#b, d: cr, s: cJ });
  }

  accepted(cs: string, cK: string) {
    aG("ac", { i: this.#b, d: cs, s: cK });
  }

  contextCompacted(cL: string) {
    aG("cc", { i: this.#b, s: cL });
  }

  #q = j.fn("MessagingThreads.promptContext")(function* (this: MessagingThreads, ec, ed): j.fn.Return<G> {
    const bS = aD<G>("messagingPromptFallback", { t: ec.title });
    const cM = this.#i;
    if (!cM) {
      return bS;
    }
    return yield* cM(ec, ed).pipe(
      j.timeout(aZ),
      j.catch(() => j.succeed(bS)),
    );
  });

  event(aE: az, dp: Scope.Scope): boolean {
    switch (aE.type) {
      case "conversation":
        if (aE.snapshot.threadId === null) {
          return false;
        }
        this.#p(aE.snapshot);
        return this.#u(aE.snapshot.threadId);
      case "conversation-delta":
      case "turn-progress":
        return this.#u(aE.threadId);
      case "turn-started": {
        const bT = this.store.linkForThread(aE.threadId);
        if (!bT) {
          return false;
        }
        const cj = this.#d.ownChat(aE.threadId);
        const cY = this.#a.unresolvedMessagingDeliveries(bT.linkId).map(({ delivery: aV }) => ({
          v: aV,
          o: this.#a.messagingOrigin(aV.id),
          u: aV.replyToMessageId ? this.#a.followsUpOwnAnswer(aV) : false,
        }));
        const cZ = aD<{ a: B | null; s: boolean }>("messagingStartedPlan", {
          i: this.#b,
          l: bT,
          t: aE.turnId,
          c: cY,
          o: aE.origin,
          w: cj,
        });
        if (cZ.a) {
          this.#k(cZ.a);
        }
        if (cZ.s) {
          j.runFork(
            this.#d
              .interrupt(bT.agentId, aE.turnId, bT.threadId)
              .pipe(j.uninterruptible, j.forkIn(dp, { startImmediately: true })),
          );
        }
        return !cj;
      }
      case "turn-completed": {
        const ct = this.store.linkForThread(aE.threadId);
        if (!ct) {
          return false;
        }
        const aS = aD<{ s: F; d: string[]; o: C | null; f: boolean; m: boolean }>("messagingTurnCompletedBegin", {
          i: this.#b,
          t: aE.turnId,
        });
        const cu = aS.d.map((id) => this.#a.getDelivery(id)?.delivery ?? null);
        const bU = aD<{ d: boolean; e: string | null }>("messagingTurnCompletedFinish", {
          i: this.#b,
          t: aE.turnId,
          s: aE.status,
          a: aS.s,
          d: cu,
        });
        if (bU.d) {
          this.store.touch(ct.linkId);
          return !this.#d.ownChat(aE.threadId);
        }
        this.store.touch(ct.linkId);
        const ee = bU.e !== null ? n0.chatFailureReason(bU.e) : null;
        j.runFork(
          this.#t(ct, aE.turnId, aE.status, { origin: aS.o, followUp: aS.f, teammateRequest: aS.m }, ee).pipe(
            j.uninterruptible,
            j.forkIn(dp, { startImmediately: true }),
          ),
        );
        return !this.#d.ownChat(aE.threadId);
      }
      default:
        return false;
    }
  }

  noteUndelivered(ef: string, eM: string) {
    const cv = this.store.link(ef);
    if (!cv) {
      return;
    }
    const dF = aD<H>("messagingUndeliveredMessage", {
      i: ay(),
      c: new Date().toISOString(),
      t: eM,
    });
    this.#d.appendSystemMessage(cv.agentId, this.#d.ownChat(cv.threadId) ? null : cv.threadId, dF);
  }

  #u(bV: string) {
    return this.store.linkForThread(bV) !== null && !this.#d.ownChat(bV);
  }

  inMessagingLane(dG: string, bW: string): boolean {
    const eg = this.store.linkForThread(bW);
    return eg !== null && !this.#d.ownChat(bW) && this.#a.inMessagingLane(dG, eg.linkId);
  }

  #p(aO: al) {
    const da = aO.threadId !== null ? this.store.linkForThread(aO.threadId) : null;
    const bX = da ? this.#d.progressUpdates(da.agentId) : null;
    const bY = aD<B | null>("messagingProgressActivity", {
      i: this.#b,
      m: aO.messages,
      t: aO.activeTurnId ?? null,
      h: aO.threadId !== null,
      l: da,
      q: bX !== null,
      p: bX ?? null,
    });
    if (bY) {
      this.#k(bY);
    }
  }

  deliveryFailed(cw: string, eh: string | null) {
    this.deliverySettled(cw, "failed", eh);
  }

  deliverySettled(aW: string, cN: "completed" | "failed" | "interrupted", ei: string | null = null) {
    aG("fd", { i: this.#b, d: aW });
    const bq = this.#a.messagingOrigin(aW);
    const db = bq ? this.store.link(bq.linkId) : null;
    if (!bq || !db) {
      return;
    }
    const aX = this.#a.getDelivery(aW)?.delivery;
    const br = aX?.turnId ?? null;
    if (!aG<boolean>("dt", { i: this.#b, t: br })) {
      return;
    }
    const dc = cN === "completed" && br ? this.#m(db, br) : null;
    const ck = aD<B | null>("messagingDeliverySettled", {
      l: db,
      o: bq,
      t: br,
      d: aX ?? null,
      s: cN,
      r: ei,
      m: dc,
      f: aX?.replyToMessageId ? this.#a.followsUpOwnAnswer(aX) : false,
    });
    if (ck) {
      this.#k(ck);
    }
  }

  isPending(ej: string, bh: string): boolean {
    return this.#a
      .unresolvedMessagingDeliveries(ej)
      .some(({ delivery: dd }) => this.#a.messagingOrigin(dd.id)?.platformMessageId === bh);
  }

  runningOrigin(ek: string): { turnId: string; origin: C } | null {
    const bg = this.#a
      .unresolvedMessagingDeliveries(ek)
      .find((cl) => cl.delivery.status === "running" && cl.delivery.turnId);
    const cO = bg ? this.#a.messagingOrigin(bg.delivery.id) : null;
    return bg?.delivery.turnId && cO ? { turnId: bg.delivery.turnId, origin: cO } : null;
  }

  teammateRequest(dH: string, el: string): { link: A; origin: C } | null {
    const bs = this.#a.messagingRequestOrigin(dH, el);
    const em = bs ? this.store.link(bs.linkId) : null;
    return em && bs ? { link: em, origin: bs } : null;
  }

  readonly stop = j.fn("MessagingThreads.stop")(function* (
    this: MessagingThreads,
    cP,
    de,
  ): j.fn.Return<boolean, MessagingThreadFailed> {
    const bm = this.store.link(cP);
    if (!bm) {
      return false;
    }
    const df = this.#a.unresolvedMessagingDeliveries(cP).map(({ delivery: bZ }) => ({
      v: bZ,
      o: this.#a.messagingOrigin(bZ.id),
    }));
    const cx = aD<{ s: boolean; a: { k: "c" | "i" | "d"; i: string; a?: B | null }[] }>("messagingStopPlan", {
      i: this.#b,
      l: bm,
      a: de,
      c: df,
    });
    for (const bt of cx.a) {
      if (bt.k === "c") {
        yield* this.#a.cancel(bm.agentId, bt.i).pipe(toMessagingThreadFailed);
        this.#d.queueChanged(bm.agentId);
        if (bt.a) {
          this.#k(bt.a);
        }
      } else if (bt.k === "i") {
        yield* this.#d.interrupt(bm.agentId, bt.i, bm.threadId).pipe(toMessagingThreadFailed);
      } else {
        aG("ds", { i: this.#b, d: bt.i });
      }
    }
    if (cx.s) {
      this.#d.schedule(bm.agentId);
    }
    return cx.s;
  });

  teammateRequests(en: string, bi: string | null): af[] {
    const by = this.#a.pendingMessagingReturns(en, bi);
    if (!by.length) {
      return [];
    }
    const eN = by.map(({ agentId: dJ, lane: eO, started: dK }) => (dK ? false : this.#d.laneBusy(dJ, eO)));
    return aD<af[]>("messagingTeammateRequests", { r: by, b: eN });
  }

  readonly deleteForAgent = j.fn("MessagingThreads.deleteForAgent")(function* (
    this: MessagingThreads,
    bz,
  ): j.fn.Return<string[], MessagingThreadFailed> {
    for (const dg of this.store.threadIdsForAgent(bz)) {
      yield* this.#d.forgetThread(dg).pipe(toMessagingThreadFailed);
    }
    aG("fl", { i: this.#b, l: this.store.links(bz) });
    return yield* aJ(() => this.store.deleteForAgent(bz));
  });

  #t = j.fn("MessagingThreads.finished")(function* (
    this: MessagingThreads,
    eo,
    cQ,
    ep,
    { origin: eq, followUp: dh, teammateRequest: bu },
    er,
  ): j.fn.Return<void, MessagingThreadFailed> {
    const di = yield* aJ(() => this.#m(eo, cQ));
    const es = aD<{ a: F; i: string[] }>("messagingFinishedPlan", {
      l: eo,
      t: cQ,
      s: ep,
      o: eq,
      u: dh,
      m: bu,
      r: er,
      g: di,
    });
    const dq: aa[] = [];
    for (const ca of es.i) {
      const cb = yield* this.#a.resolveAttachment(ca).pipe(toMessagingThreadFailed);
      if (cb) {
        dq.push(cb);
      }
    }
    const cc = aD<B | null>("messagingActivityWithFiles", { v: es.a, f: dq });
    if (cc) {
      this.#k(cc);
    }
  });

  #m(et: A, eu: string) {
    return this.#r.readConversation(et.agentId, et.threadId).messages.filter((dL) => dL.turnId === eu);
  }

  #k(dj: B) {
    for (const dk of this.#n) {
      dk(dj);
    }
  }
}

export const isAnswer = (bA: H): boolean =>
  aG<boolean>("an", {
    a: bA.author,
    t: bA.itemType ?? null,
    x: bA.text,
  });

export class MessagingThreadFailed extends aC.TaggedError<MessagingThreadFailed>()("MessagingThreadFailed", {
  cause: aC.Defect(),
}) {}

const { sync: aJ, rewrap: toMessagingThreadFailed } = ax(MessagingThreadFailed);

export { toMessagingThreadFailed };
