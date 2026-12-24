import { randomBytes as nx, randomUUID as nz } from "node:crypto";
import { mkdir as nH, rm as nL } from "node:fs/promises";
import { basename as nE, join as nG } from "node:path";
import { DISCORD_ORCHESTRATOR_AVATAR as m2 } from "@openbot/contracts/discord-app";
import { ATTACHMENT_LIMITS as m8, INPUT_LIMITS as ns } from "@openbot/contracts/input-limits";
import type * as mF from "@openbot/contracts/ipc";
import { MESSAGING_LIMITS as nd, WHATSAPP_AGENT_LIMIT as nh } from "@openbot/contracts/ipc";
import { type DynamicRecord as dD, isString as mT, isDynamicRecord as mU } from "@openbot/contracts/runtime-values";
import type { DiscordEmbed as ed } from "@openbot/contracts/signal-protocol/discord-api";
import { TELEGRAM_LINK_CODE_TTL_SECONDS as mZ } from "@openbot/contracts/signal-protocol/telegram-route";
import { SLACK_ORCHESTRATOR_AVATAR as m9 } from "@openbot/contracts/slack-app";
import { TELEGRAM_ORCHESTRATOR_AVATAR as m_ } from "@openbot/contracts/telegram-app";
import { WHATSAPP_ORCHESTRATOR_AVATAR as m$ } from "@openbot/contracts/whatsapp-app";
import { sourceText as mR } from "@openbot/i18n/source";
import { redactPostText as mW, redactText as nA, createOpenBotLogger as nj } from "@openbot/logging";
import {
  Effect as mQ,
  Scope as nB,
  Semaphore as nC,
  Schema as nD,
  Schedule as nF,
  Exit as nJ,
  Deferred as nl,
  Result as nm,
} from "effect";
import { causeHelpers as nt } from "../effect-boundary";
import type { MessagingOrigin as hk } from "../mailbox-store";
import type { MessagingRulesContract } from "../messaging-rust-contract";
import { requireNative as na, nativeDocument as ng } from "../native-request";
import { type BridgeValue as jO, bridgeValue as mY } from "../rust-backend";
import { rustLogic } from "../rust-logic";
import type { SidebarLayoutStore as f4 } from "../sidebar-layout-store";
import { type DiscordConnectFailed as fo, DiscordConnect as nq } from "./discord/discord-connect";
import { discordOrchestratorMemories as m3, discordOrchestratorProfile as m7 } from "./discord/discord-orchestrator";
import { mentionNames as nu } from "./messaging-mentions";
import type * as mr from "./messaging-prompt";
import * as mS from "./messaging-prompt-native";
import type {
  PendingApproval as bl,
  LiveConnection as dn,
  MessagingServiceOptions as ee,
  WhatsAppAgentErrorKey as eP,
  PostFileUpload as h2,
  MessagingAgents as hl,
} from "./messaging-service-types";
import {
  type PendingFinal as cq,
  type StatusPost as kt,
  type StopButton as ku,
  MessagingStatusPosts as ni,
} from "./messaging-status-posts";
import type { MessagingConnectionRecord as bL, MessagingLink as h3 } from "./messaging-store";
import * as nI from "./messaging-threads";
import * as nw from "./messaging-types";
import { type SlackConnectFailed as f5, SlackConnect as nv } from "./slack/slack-connect";
import { slackPingedUsersNative as mX } from "./slack/slack-native";
import { slackOrchestratorMemories as nb, slackOrchestratorProfile as nc } from "./slack/slack-orchestrator";
import { SlackApiError as nr, SlackWebApi as ny } from "./slack/slack-web-api";
import { type TelegramAppPort as hm, telegramLinkUrl as no } from "./telegram/telegram-connect";
import {
  telegramMigrationNative as ne,
  telegramRemovalNative as nf,
  telegramLinkNative as nn,
} from "./telegram/telegram-native";
import {
  telegramOrchestratorMemories as m0,
  telegramOrchestratorProfile as m4,
} from "./telegram/telegram-orchestrator";
import { parseTelegramUpdate as nk } from "./telegram/telegram-updates";
import { WHATSAPP_HISTORY_KEEP_MS as mV } from "./whatsapp/whatsapp-archive";

import { WhatsAppConnect as np } from "./whatsapp/whatsapp-connect";
import {
  whatsAppOrchestratorMemories as m1,
  whatsAppOrchestratorProfile as m6,
} from "./whatsapp/whatsapp-orchestrator";
import type { WhatsAppRuntime as hn } from "./whatsapp/whatsapp-runtime";
import * as nK from "./whatsapp-agent/whatsapp-agent-driver";

const rules = rustLogic<MessagingRulesContract>("messagingRules");
const nS = "Native operation is unavailable.",
  nW = "whatsapp-agent",
  nX = "telegram",
  n_ = "error.messaging.discordRelayUnavailable",
  n0 = "status.messaging.integrationsSection",
  n4 = "error.messaging.telegramNotConnected",
  n5 = "status.messaging.requestInactive",
  og = "discord",
  oh = "status.messaging.onlyRequester",
  oi = "turnMessagingLogic.legacy",
  oj = "status.messaging.noAnswer",
  ot = "status.messaging.stopped",
  ou = "status.messaging.failed",
  oH = "status.messaging.stop",
  oN = "whatsapp",
  o2 = "outboundPostFailure",
  pb = "unbounded",
  pK = "slack",
  pN = "outboundCaption",
  pV = "direct message",
  qn = "connecting";
type nM = string;
type nN = MessagingService;
type nO = null;
type nP = MessagingOperationFailed;
type nQ = boolean;
type nR = number;
type nU = mF.MessagingPlatform;
type nV = nw.MessageTarget;
type nY = OutError;
type nZ = undefined;
type n$ = nw.InboundFile;
type n1 = mF.MessagingOverview;
type n2 = mF.MessagingConnectPage;
type n3 = nw.MessagingAdapter;
type n6 = nw.MessagingIngress;
type n7 = nK.WhatsAppAgentRuntime;
type n8 = mF.ConnectWhatsAppAgentInput;
type n9 = mF.AddTelegramOrchestratorInput;
type oa = nw.HistoryFilter;
type ob = OutPosted;
type oc = nw.MessageBody;
type od = mr.MessagingTelegramNotReadySnapshot;
type oe = nI.MessagingPostPing;
type ol = mF.ConnectWhatsAppAgentResult;
type om = mF.AddMessagingOrchestratorInput;
type on = mF.DiscordAccess;
type oo = nw.IngressDelivery;
type or = nI.MessagingStopReason;
type os = mF.MessagingConnection;
type ow = nI.MessagingDiscordSend;
type ox = nI.MessagingTelegramSend;
type oy = nI.MessagingSlackSend;
type oz = nI.MessagingActivity;
type oA = mr.MessagingTooLargeSnapshot;
type oB = nw.MessagingAdapterError;
type oC = mr.MessagingRefusalSnapshot;
type oD = nw.RecentMessages;

const gJ = nj("messaging"),
  bV = "1 hour";
export interface MessagingCredentials {
  keys(): nM[];
  status(connectionId: nM): mF.MessagingCredentialState;
  get(connectionId: nM): Record<nM, nM> | nO;
  set(connectionId: nM, values: Record<nM, nM>): mQ.Effect<void, nP>;
  clear(connectionId: nM): mQ.Effect<void, nP>;
  retain(connectionIds: ReadonlySet<nM>): mQ.Effect<void, nP>;
}
type ConnectionPatch = Partial<Omit<bL, "connectionId" | "platform" | "workspaceId">>;
type OutPosted = {
  posted: true;
  messageId: nM;
  url?: nM;
  ping?: oe;
};
type OutPostedFile = {
  posted: true;
  messageId?: nM;
  skippedFiles?: nM[];
  ping?: oe;
};
type OutError = {
  error: nM;
  failure: "unknown";
};
type SendPlan =
  | {
      failure: "not-running";
    }
  | {
      react: nQ;
      target: nV;
    };
const ca = new FinalizationRegistry<nR>((a) => {
  try {
    mY({
      op: "messagingFlow.drop",
      instance: a,
    });
  } catch {
    return;
  }
});
function cb(b: nN): nR {
  const a = mY({
    op: "messagingFlow.create",
  });
  if (!mU(a) || typeof a.instance !== "number") throw new Error(nS);
  ca.register(b, a.instance, b);
  return a.instance;
}
function bt(a: nR, b: nM, c: dD = {}): jO {
  return mY({
    op: oi,
    m: "f",
    k: b,
    p: {
      instance: a,
      ...c,
    },
  });
}
function bR(b: nR, c: nM, d: dD = {}): dD {
  const a = bt(b, c, d);
  if (!mU(a)) throw new Error(nS);
  return a;
}
function bq(b: nR, c: nM, d: dD = {}): readonly jO[] {
  const a = bt(b, c, d);
  if (!Array.isArray(a)) throw new Error(nS);
  return a;
}
function cl(a: nR, b: nM, c: dD = {}): nQ {
  return bt(a, b, c) === true;
}
function bu(b: nR, c: nM, d: dD = {}): nR {
  const a = bt(b, c, d);
  if (typeof a !== "number") throw new Error(nS);
  return a;
}
function cc(b: nR, c: nM, d: dD = {}): nM {
  const a = bt(b, c, d);
  if (!mT(a)) throw new Error(nS);
  return a;
}
function be<T>(a: nM, b: dD = {}): T {
  return na(
    ng<T>(
      "json",
      JSON.stringify(
        mY({
          op: oi,
          m: "o",
          k: a,
          p: b,
        }),
      ),
    ),
  );
}
const gK = <T>(b: nM, ...c: unknown[]): T =>
  na(
    ng<T>(
      "json",
      JSON.stringify(
        mY({
          op: `turnMessagingLogic.${b}`,
          a: c,
        }),
      ),
    ),
  );
type KNA =
  | "status.messaging.discordNoAgent"
  | "status.messaging.telegramNoAgent"
  | "status.messaging.whatsappNoAgent"
  | "status.messaging.noAgent"
  | nO;
const bi = (a: unknown): Record<nM, nM> =>
    be<Record<nM, nM>>("g", {
      $7: a,
    }),
  bf = (a: unknown): ConnectionPatch =>
    be<ConnectionPatch>("6", {
      $7: a,
    }),
  dp = (a: dD): cq =>
    be<cq>("h", {
      $7: a,
    }),
  b1 = (a: unknown): bl[] =>
    be<bl[]>("2", {
      $7: a,
    }),
  c6 = (
    a: readonly jO[],
  ): {
    file: n$;
    label: nM;
  }[] =>
    be<
      {
        file: n$;
        label: nM;
      }[]
    >("c", {
      $7: a,
    });
export class MessagingService {
  readonly #d: nI.MessagingThreads;
  readonly #h: hl;
  readonly #i: MessagingCredentials;
  readonly #j: ReadonlyMap<nU, nw.MessagingDriver>;
  readonly #l: nM;
  readonly #n = new Map<nM, dn>();
  readonly #o = new Map<nM, Set<() => void>>();
  readonly #p: ni;
  readonly #q: Map<nM, kt>;
  readonly #s: Map<nM, ku>;
  readonly #v = new Map<nM, ReturnType<typeof setTimeout>>();
  readonly #w = new Map<nM, nl.Deferred<void>>();
  readonly #x = nC.makeUnsafe(1);
  readonly #y: Array<() => void> = [];
  readonly #z: n6 | nO;
  readonly #B: nv | nO;
  readonly #C: nq | nO;
  readonly #D: nM | nZ;
  readonly #E: hm | nO;
  readonly #F: np | nO;
  readonly #G: hn | nO;
  readonly #H: n7 | nO;
  readonly #I: Pick<f4, "getSnapshot" | "mutate" | "removeAgent"> | nO;
  readonly #J: nR;
  #K = false;
  #L = false;
  #M:
    | {
        release: () => void;
        timer: ReturnType<typeof setTimeout>;
      }
    | nO = null;
  #N = nB.makeUnsafe();
  constructor(a: ee) {
    this.#d = a.threads;
    this.#h = a.agents;
    this.#i = a.credentials;
    this.#j = new Map(a.drivers.map((a) => [a.platform, a]));
    this.#l = a.downloadsRoot;
    this.#z = a.ingress ?? null;
    this.#B = a.ingress && a.slackApp ? new nv(a.slackApp) : null;
    this.#C = a.ingress && a.discordApp ? new nq(a.discordApp) : null;
    this.#D = a.slackOrigin;
    this.#E = a.ingress && a.telegramApp ? a.telegramApp : null;
    this.#G = a.whatsapp ?? null;
    this.#F = a.whatsapp
      ? new np({
          runtime: a.whatsapp,
          store: a.threads.store,
          history: a.threads.history,
          credentials: a.credentials,
          hooks: {
            prepare: (a, b) => this.#O(a, b),
            finish: (a, b) => this.#P(a, b),
            dispatch: (a) => this.#Q(a),
          },
        })
      : null;
    this.#H = a.whatsappAgent ?? null;
    this.#H?.setSave((a, b) => this.#R(a, b));
    this.#I = a.sidebar ?? null;
    this.#p = new ni(a.statusPath ?? null);
    this.#q = this.#p.posts;
    this.#s = this.#p.stops;
    this.#J = cb(this);
  }
  readonly start = mQ
    .fn("MessagingService.start")(function* (this: nN): mQ.fn.Return<void, nP> {
      if (this.#K) return;
      this.#K = true;
      this.#N = nB.makeUnsafe();
      yield* mQ.forkIn(mQ.sync(() => this.#S()).pipe(mQ.repeat(nF.spaced(bV))), this.#N, {
        startImmediately: true,
      });
      this.#p.load(new Set(this.#d.store.connections().map((a) => a.connectionId)));
      this.#y.push(
        this.#d.onActivity((a) => {
          this.#Q(this.#U(a.link.linkId, this.#V(a)));
        }),
        this.#h.onEvent((a) => this.#W(a)),
      );
      const a = this.#z;
      if (a)
        this.#y.push(
          a.onState((a) => {
            if (a === "online") bt(this.#J, "1");
          }),
        );
      this.#d.setContextSource((a, b) => this.#X(a, b));
      this.#d.setOwnerPostSource((a) => this.#F?.postsAsOwner(a.connectionId, a.platformChannelId) === true);
      this.#d.setEveryMessageSource((a) => this.#F?.everyMessageGroup(a.connectionId, a.platformChannelId) === true);
      this.#d.setHistorySource((a, b, c, d) => this.#Y(a, b, c, d));
      this.#d.setOutbound({
        keysUnreadable: (b) => {
          const a = this.#d.store.connection(b);
          return a ? this.#Z(a).state === "secret_storage_unavailable" : false;
        },
        stopped: (a) => this.#_(a),
        places: (a) => this.#$(a),
        history: (a, b, c, d) => this.#aa(a, b, c, d),
        post: (a, b, c, d, e) => this.#ab(a, b, c, d, e),
        discord: (a, b) => this.#ac(a, b),
        telegram: (a, b) => this.#ad(a, b),
        slack: (a, b) => this.#ae(a, b),
      });
      this.#z?.handle((a, b) => this.deliver(a, b));
      const b = this.#d.store.connections();
      yield* this.#i.retain(new Set(b.map((a) => a.connectionId)));
      yield* mQ.forEach(
        b.filter((a) => a.enabled),
        (a) => this.#af(a),
        {
          concurrency: pb,
          discard: true,
        },
      );
      this.#L = true;
      for (const [a, b] of [...this.#o]) {
        if (!this.#n.has(a)) {
          for (const a of [...b]) a();
        }
      }
    })
    .bind(this);
  readonly stop = mQ
    .fn("MessagingService.stop")(function* (this: nN): mQ.fn.Return<void, nP> {
      this.#K = false;
      this.#L = false;
      for (const a of this.#y.splice(0)) a();
      for (const a of [...this.#o.values()]) {
        for (const b of [...a]) b();
      }
      this.#d.setContextSource(null);
      this.#d.setOwnerPostSource(null);
      this.#d.setEveryMessageSource(null);
      this.#d.setHistorySource(null);
      this.#d.setOutbound(null);
      this.#z?.handle(null);
      this.#ag();
      if (this.#F) yield* this.#F.cancelLink();
      for (const a of this.#v.values()) clearTimeout(a);
      this.#v.clear();
      yield* mQ.forEach(
        [...this.#n.values()],
        (b) => {
          const a = b.transport;
          return a ? a.stop() : mQ.void;
        },
        {
          concurrency: pb,
          discard: true,
        },
      );
      this.#n.clear();
      this.#G?.closeAll();
      yield* nB.close(this.#N, nJ.void);
    }, mQ.uninterruptible)
    .bind(this);
  hasLiveConnection(): nQ {
    return cl(this.#J, "m", {
      $3r: [...this.#n.values()].map((a) => a.state),
    });
  }
  resume(): void {
    this.#z?.reconnect();
    for (const a of this.#n.values()) a.transport?.reconnect();
  }
  slackOverview(): n1 {
    return this.#ah(pK);
  }
  discordOverview(): n1 {
    return this.#ah(og);
  }
  telegramOverview(): n1 {
    return this.#ah(nX);
  }
  whatsappOverview(): mF.WhatsAppOverview {
    return {
      ...this.#ah(oN),
      accounts: this.#F?.accounts() ?? [],
    };
  }
  whatsappLinkState(): mF.WhatsAppLinkState {
    return (
      this.#F?.linkState() ?? {
        status: "idle",
        qr: null,
        code: null,
        workspaceId: null,
        error: null,
      }
    );
  }
  readonly startWhatsAppLink = mQ
    .fn("MessagingService.startWhatsAppLink")(function* (this: nN, a: mF.StartWhatsAppLinkInput) {
      const b = yield* a7(() => this.#ai());
      return yield* b.startLink(a);
    })
    .bind(this);
  readonly cancelWhatsAppLink = mQ
    .fn("MessagingService.cancelWhatsAppLink")(function* (this: nN) {
      if (this.#F) yield* this.#F.cancelLink();
    })
    .bind(this);
  readonly listWhatsAppGroups = mQ
    .fn("MessagingService.listWhatsAppGroups")(function* (this: nN, a: nM) {
      const b = yield* a7(() => this.#ai());
      return yield* b.groups(a).pipe(a6);
    })
    .bind(this);
  readonly addWhatsAppSender = mQ
    .fn("MessagingService.addWhatsAppSender")(function* (this: nN, a: nM, b: mF.WhatsAppSender) {
      const c = yield* a7(() => this.#ai());
      yield* c.addSender(a, b).pipe(a6);
    })
    .bind(this);
  readonly removeWhatsAppSender = mQ
    .fn("MessagingService.removeWhatsAppSender")(function* (this: nN, a: nM, b: nM) {
      const c = yield* a7(() => this.#ai());
      yield* c.removeSender(a, b).pipe(a6);
    })
    .bind(this);
  readonly setWhatsAppSenderReadOnly = mQ
    .fn("MessagingService.setWhatsAppSenderReadOnly")(function* (this: nN, a: nM, b: nM, c: nQ) {
      const d = yield* a7(() => this.#ai());
      yield* d.setSenderReadOnly(a, b, c).pipe(a6);
    })
    .bind(this);
  readonly setWhatsAppGroupEveryMessage = mQ
    .fn("MessagingService.setWhatsAppGroupEveryMessage")(function* (this: nN, a: nM, b: nM, c: nQ) {
      const d = yield* a7(() => this.#ai());
      yield* d.setGroupEveryMessage(a, b, c).pipe(a6);
    })
    .bind(this);
  readonly answerWhatsAppRequest = mQ
    .fn("MessagingService.answerWhatsAppRequest")(function* (this: nN, a: nM, b: nM, c: nQ) {
      const d = yield* a7(() => this.#ai());
      yield* d.answerRequest(a, b, c).pipe(a6);
    })
    .bind(this);
  readonly setWhatsAppOwnNumber = mQ
    .fn("MessagingService.setWhatsAppOwnNumber")(function* (this: nN, a: nM, b: nQ) {
      const c = yield* a7(() => this.#ai());
      yield* c.setOwnNumber(a, b).pipe(a6);
    })
    .bind(this);
  readonly setWhatsAppStatusReactions = mQ
    .fn("MessagingService.setWhatsAppStatusReactions")(function* (this: nN, a: nM, b: nQ) {
      const c = yield* a7(() => this.#ai());
      yield* c.setStatusReactions(a, b).pipe(a6);
    })
    .bind(this);
  readonly setWhatsAppWorkingMessage = mQ
    .fn("MessagingService.setWhatsAppWorkingMessage")(function* (this: nN, a: nM, b: nQ) {
      const c = yield* a7(() => this.#ai());
      yield* c.setWorkingMessage(a, b).pipe(a6);
    })
    .bind(this);
  readonly disconnectWhatsAppNumber = mQ
    .fn("MessagingService.disconnectWhatsAppNumber")(function* (this: nN, e: nM) {
      const c = yield* a7(() => this.#ai() && this.#G),
        a = yield* a7(() => this.#aj(oN, e)),
        f = yield* this.#ak(a),
        b = this.#i.get(a.connectionId)?.storeId,
        g = b ? c?.get(b) : null;
      if (g) yield* g.session.logout();
      yield* this.#al(a.connectionId);
      if (b) c?.delete(b);
      yield* a7(() => {
        this.#d.history.forget(a.connectionId);
        c?.deleteFiles(a.connectionId);
      });
      yield* this.#i.clear(a.connectionId);
      yield* a7(() =>
        this.#d.store.updateConnection(a.connectionId, {
          enabled: false,
          lastErrorCode: null,
        }),
      );
      this.#F?.forget(e);
      if (f) yield* this.#am(f);
    }, mQ.uninterruptible)
    .bind(this);
  readonly #O = mQ.fn("MessagingService.prepareWhatsApp")(function* (this: nN, b: nM, c: nM) {
    const a = yield* a7(() => this.#d.store.ensureConnection(oN, b, c));
    yield* this.#al(a.connectionId);
    return a.connectionId;
  });
  readonly #P = mQ.fn("MessagingService.finishWhatsApp")(function* (this: nN, a: nM, e: Record<nM, nM>) {
    yield* this.#i.set(a, e);
    const b = this.#d.store.connection(a);
    if (!b) return;
    this.#d.store.updateConnection(a, {
      enabled: true,
      lastErrorCode: null,
      orchestratorAgentId: this.#an(b) ?? this.#ao(oN),
    });
    const c = this.#d.store.connection(a);
    if (c) yield* this.#af(c);
  }, mQ.uninterruptible);
  #ap(a: nM, b: nV): nQ {
    if (this.#d.store.connection(a)?.platform === "whatsapp-agent") return true;
    return this.#F?.postsStatus(a, b.platformChannelId) === false;
  }
  whatsappAgentOverview(): mF.WhatsAppAgentOverview {
    return this.#ah(nW);
  }
  readonly connectWhatsAppAgent = mQ
    .fn("MessagingService.connectWhatsAppAgent")(function* (this: nN, b: n8): mQ.fn.Return<ol, nP> {
      const f = yield* a7(() => this.#aq()),
        e = this.#h.listAgents().find((a) => a.id === b.agentId);
      if (!e) return yield* bw("error.messaging.whatsappAgentAgentMissing");
      const c = this.#ar(b),
        g = this.#ah(nW).connections.filter((a) => a.workspaceId !== c);
      if (g.length >= nh) return yield* bw("error.messaging.whatsappAgentLimit");
      const a = this.#d.store.connectionForWorkspace(nW, c);
      if (a) yield* this.#al(a.connectionId);
      const i = mQ
        .suspend(() => {
          const b = a?.enabled ? this.#d.store.connection(a.connectionId) : null;
          return b ? this.#af(b) : mQ.void;
        })
        .pipe(mQ.catch(() => mQ.void));
      return yield* this.#at(f, b, e, c).pipe(mQ.onError(() => i));
    }, mQ.uninterruptible)
    .bind(this);
  readonly #at = mQ.fn("MessagingService.linkWhatsAppAgent")(function* (
    this: nN,
    f: n7,
    g: n8,
    h: {
      id: nM;
      name: nM;
    },
    a: nM,
  ): mQ.fn.Return<ol, nP> {
    const e = yield* mQ.result(f.api(g.token).updates(null, 0));
    if (nm.isFailure(e))
      return yield* bw(
        e.failure.cause instanceof nw.MessagingConnectionError
          ? "error.messaging.whatsappAgentTokenRefused"
          : "error.messaging.whatsappAgentUnreachable",
      );
    const j = cc(this.#J, "k", {
        $1Z: h.name,
        max: nd.name,
        $0I: "WhatsApp",
      }),
      b = yield* a7(() => this.#d.store.ensureConnection(nW, a, j)),
      m = this.#i.get(b.connectionId);
    f.forget(a);
    const k = bR(this.#J, "a", {
      $41: j,
      $s: g.token,
      $1F: a,
      $5: h.id,
      $07: m ?? null,
      $20: e.success?.nextOffset ?? null,
    });
    yield* this.#i.set(b.connectionId, bi(k.c));
    this.#d.store.updateConnection(b.connectionId, bf(k.u));
    const l = this.#d.store.connection(b.connectionId);
    if (l) yield* this.#af(l);
    return {
      workspaceId: a,
    };
  });
  readonly disconnectWhatsAppAgent = mQ
    .fn("MessagingService.disconnectWhatsAppAgent")(function* (this: nN, b: nM) {
      const c = yield* a7(() => this.#aq()),
        a = yield* a7(() => this.#aj(nW, b));
      yield* this.#al(a.connectionId);
      yield* this.#i.clear(a.connectionId);
      yield* a7(() =>
        this.#d.store.updateConnection(a.connectionId, {
          enabled: false,
          lastErrorCode: null,
        }),
      );
      c.forget(b);
    }, mQ.uninterruptible)
    .bind(this);
  #R(b: nM, a: nK.WhatsAppAgentStatePatch): mQ.Effect<void> {
    return mQ
      .gen(
        {
          self: this,
        },
        function* () {
          const c = this.#d.store.connectionForWorkspace(nW, b),
            f = c ? this.#i.get(c.connectionId) : null,
            g =
              a.offset === undefined
                ? {
                    ...a,
                  }
                : a,
            e = bq(this.#J, "b", {
              $3s: f,
              $3N: g,
            });
          if (c && e[0] === true && mU(e[1])) yield* this.#i.set(c.connectionId, bi(e[1]));
        },
      )
      .pipe(mQ.catch(() => mQ.void));
  }
  #ar(a: n8): nM {
    const b = this.#d.store
      .connections()
      .filter((a) => a.platform === "whatsapp-agent")
      .map((a) => ({
        workspaceId: a.workspaceId,
        token: this.#i.get(a.connectionId)?.[nK.WHATSAPP_AGENT_CREDENTIAL] ?? null,
      }));
    return cc(this.#J, "7", {
      $A: b,
      $s: a.token,
      $W: a.replaceWorkspaceId ?? null,
      $S: nK.whatsAppAgentWorkspaceId(a.token),
    });
  }
  #aq(): n7 {
    if (!this.#H) throw new Error(mR("error.messaging.whatsappAgentUnsupported"));
    return this.#H;
  }
  #au(a: dn, c: nV, d: nM, e: nw.StatusReaction, b: nQ): mQ.Effect<void> {
    if (b && this.#F?.statusReactions(a.record.connectionId) === false) return mQ.void;
    if (b && this.#F?.everyMessageGroup(a.record.connectionId, c.platformChannelId)) return mQ.void;
    return a.adapter.react(c, d, e, b).pipe(mQ.catch(() => mQ.void));
  }
  #av(a: nM, b: nV): nQ {
    return this.#F?.postsAsOwner(a, b.platformChannelId) === true;
  }
  #ai(): np {
    if (!this.#F) throw new Error(mR("error.messaging.whatsappUnsupported"));
    return this.#F;
  }
  #ah(a: nU): n1 {
    return {
      connections: this.#d.store
        .connections()
        .filter((b) => b.platform === a && this.#i.status(b.connectionId) !== "missing")
        .map((a) => this.#Z(a)),
    };
  }
  readonly reconnect = mQ
    .fn("MessagingService.reconnect")(function* (this: nN, a: nU, e: nM, c: nQ): mQ.fn.Return<n2 | nO, nP> {
      const b = yield* a7(() => this.#aw(a, e));
      const d = rules("reconnectRoute", {
        platform: a,
        lastErrorCode: b.lastErrorCode,
        liveState: this.#n.get(b.connectionId)?.state ?? null,
        workspaceId: e,
      });
      if (d === "discordGuild") return yield* this.connectDiscordGuild(c);
      if (d === "slackWorkspace") return yield* this.connectSlackWorkspace(c);
      if (d === "telegramGroup") return yield* this.connectTelegramChat("group", c);
      if (d === "telegramDirect") return yield* this.connectTelegramChat("direct", c);
      yield* this.#al(b.connectionId);
      this.#d.store.updateConnection(b.connectionId, {
        enabled: true,
        lastErrorCode: null,
      });
      const f = this.#d.store.connection(b.connectionId);
      if (f) yield* this.#af(f);
      this.#z?.reconnect();
      return null;
    }, mQ.uninterruptible)
    .bind(this);
  readonly setEnabled = mQ
    .fn("MessagingService.setEnabled")(function* (this: nN, e: nU, f: nM, b: nQ): mQ.fn.Return<void, nP> {
      const a = yield* a7(() => this.#aw(e, f));
      yield* this.#al(a.connectionId);
      this.#d.store.updateConnection(a.connectionId, {
        enabled: b,
        lastErrorCode: null,
      });
      const c = this.#d.store.connection(a.connectionId);
      if (b && c) yield* this.#af(c);
    }, mQ.uninterruptible)
    .bind(this);
  readonly addOrchestrator = mQ
    .fn("MessagingService.addOrchestrator")(function* (this: nN, a: nU, b: om) {
      return yield* this.#x.withPermit(a === "whatsapp" ? this.#ax(a, b) : this.#ay(a, b));
    }, mQ.uninterruptible)
    .bind(this);
  readonly #ay = mQ.fn("MessagingService.addOwnOrchestrator")(function* (this: nN, b: nU, a: om) {
    const f = yield* a7(() => this.#aj(b, a.workspaceId)),
      d = this.#an(f) ?? this.#ao(b);
    if (d) {
      this.#az(b, d);
      return {
        agentId: d,
        sectionId: null,
      };
    }
    const e = b === "discord",
      c = yield* this.#h
        .createAgentProfile({
          ...(e ? m7() : nc()),
          ...(e ? m2 : m9),
          ...(a.provider
            ? {
                provider: a.provider,
              }
            : {}),
          ...(a.model
            ? {
                model: a.model,
              }
            : {}),
          ...(a.reasoningEffort
            ? {
                reasoningEffort: a.reasoningEffort,
              }
            : {}),
          startOnRunnableProvider: true,
        })
        .pipe(a6),
      g = e ? m3() : nb();
    for (const a of g)
      this.#h.createMemory({
        agentId: c.id,
        text: a,
      });
    this.#az(b, c.id);
    const i = yield* this.#aA(c.id).pipe(
      mQ.catch((a) => {
        this.#aB(a.cause);
        return mQ.succeed(null);
      }),
    );
    return {
      agentId: c.id,
      sectionId: i,
    };
  });
  readonly #aA = mQ.fn("MessagingService.placeInIntegrations")(function* (this: nN, a: nM) {
    const b = this.#I;
    if (!b) return null;
    const c = mR(n0),
      g = new Set(this.#h.listAgents().map((a) => a.id)),
      d = b.getSnapshot(),
      e = yield* mS.messagingIntegrationsSectionIndexNative(
        d.sections.map((a) => a.name),
        c,
      ),
      f = e !== null ? d.sections[e] : undefined,
      i = yield* b
        .mutate(
          f
            ? {
                type: "assign",
                agentId: a,
                sectionId: f.id,
              }
            : {
                type: "create",
                name: c,
                agentId: a,
              },
          g,
        )
        .pipe(a6);
    return i.agentAssignments[a] ?? null;
  });
  readonly #ak = mQ.fn("MessagingService.orphanedOrchestrator")(function* (this: nN, b: bL) {
    const a = this.#an(b);
    if (!a) return null;
    const c = this.#d.store
      .connections()
      .some(
        (c) =>
          c.connectionId !== b.connectionId &&
          c.orchestratorAgentId === a &&
          this.#i.status(c.connectionId) !== "missing",
      );
    if (c) return null;
    yield* this.#h.ensureDeletable(a).pipe(a6);
    return a;
  });
  readonly #am = mQ.fn("MessagingService.deleteOrchestrator")(function* (this: nN, a: nM) {
    yield* mQ
      .gen(
        {
          self: this,
        },
        function* () {
          yield* this.#h.deleteAgent(a).pipe(a6);
          const b = this.#I;
          if (!b) return;
          const c = yield* b.removeAgent(a).pipe(a6),
            e = yield* mS.messagingIntegrationsSectionIndexNative(
              c.sections.map((a) => a.name),
              mR(n0),
            ),
            d = e !== null ? c.sections[e] : undefined,
            f = this.#h.sidebarChatIds();
          if (d && !Object.entries(c.agentAssignments).some(([a, b]) => b === d.id && f.has(a)))
            yield* b
              .mutate(
                {
                  type: "delete",
                  sectionId: d.id,
                },
                f,
              )
              .pipe(a6);
        },
      )
      .pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
  });
  readonly connectSlackWorkspace = mQ
    .fn("MessagingService.connectSlackWorkspace")(function* (this: nN, a: nQ): mQ.fn.Return<n2, nP> {
      const b = yield* a7(() => this.#aC());
      return yield* b.start(a).pipe(a6);
    })
    .bind(this);
  readonly completeSlackWorkspace = mQ
    .fn("MessagingService.completeSlackWorkspace")(function* (this: nN, g: nM, h: nM): mQ.fn.Return<nQ, nP> {
      const j = yield* a7(() => this.#aC()),
        b = yield* j.complete(g, h).pipe(a6);
      if (!b) return false;
      const a = this.#d.store.ensureConnection(pK, b.workspaceId, b.workspaceName);
      yield* this.#al(a.connectionId);
      const e = bR(this.#J, "8", {
        $9: pK,
        $21: b,
        $8: this.#an(a) ?? this.#ao(pK),
      });
      yield* this.#i.set(a.connectionId, bi(e.c));
      this.#d.store.updateConnection(a.connectionId, bf(e.u));
      this.#z?.reconnect();
      const f = this.#d.store.connection(a.connectionId);
      if (f) yield* this.#af(f);
      return true;
    }, mQ.uninterruptible)
    .bind(this);
  readonly disconnectSlackWorkspace = mQ
    .fn("MessagingService.disconnectSlackWorkspace")(function* (this: nN, b: nM) {
      const a = yield* a7(() => this.#aj(pK, b)),
        c = yield* this.#ak(a);
      yield* this.#al(a.connectionId);
      const e = this.#i.get(a.connectionId)?.botToken;
      if (e)
        yield* new ny({
          token: e,
          origin: this.#D,
        })
          .call("auth.revoke")
          .pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
      yield* this.#i.clear(a.connectionId);
      yield* a7(() =>
        this.#d.store.updateConnection(a.connectionId, {
          enabled: false,
          lastErrorCode: null,
        }),
      );
      if (this.#B) yield* this.#B.unlink(b).pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
      this.#z?.reconnect();
      if (c) yield* this.#am(c);
    }, mQ.uninterruptible)
    .bind(this);
  readonly discordAccess = mQ
    .fn("MessagingService.discordAccess")(function* (this: nN, a: nM): mQ.fn.Return<on, nP> {
      const b = yield* a7(() => this.#aj(og, a));
      return {
        allowedRoles: this.#d.store.allowedRoles(b.connectionId),
      };
    })
    .bind(this);
  readonly listDiscordRoles = mQ
    .fn("MessagingService.listDiscordRoles")(function* (this: nN, d: nM): mQ.fn.Return<mF.DiscordRoleList, nP> {
      const e = yield* a7(() => this.#aj(og, d)),
        a = this.#n.get(e.connectionId),
        b = a?.identity ? a.adapter.roles?.() : undefined;
      if (!b)
        return yield* new MessagingOperationFailed({
          cause: new Error(mR(n_)),
        });
      const f = yield* b.pipe(
          mQ.mapError((a) => {
            const b = a.cause instanceof nw.DiscordApiError ? a.cause.code : null;
            return new MessagingOperationFailed({
              cause: new Error(mR(b === "invalid_request" ? "error.messaging.discordRolesUnsupported" : n_)),
            });
          }),
        ),
        c = [];
      for (const a of f)
        c.push({
          id: a.id,
          name: yield* mS.messagingRoleNameNative(a.name, nd.roleName),
        });
      return {
        roles: c,
      };
    })
    .bind(this);
  readonly setDiscordAccess = mQ
    .fn("MessagingService.setDiscordAccess")(function* (this: nN, a: mF.SetDiscordAccessInput): mQ.fn.Return<on, nP> {
      const b = yield* a7(() => this.#aj(og, a.workspaceId));
      yield* a7(() => this.#d.store.replaceAllowedRoles(b.connectionId, a.allowedRoles));
      return {
        allowedRoles: this.#d.store.allowedRoles(b.connectionId),
      };
    })
    .bind(this);
  readonly connectDiscordGuild = mQ
    .fn("MessagingService.connectDiscordGuild")(function* (this: nN, a: nQ): mQ.fn.Return<n2, nP> {
      const b = yield* a7(() => this.#aD());
      return yield* b.start(a).pipe(a6);
    })
    .bind(this);
  readonly completeDiscordGuild = mQ
    .fn("MessagingService.completeDiscordGuild")(function* (this: nN, g: nM, h: nM): mQ.fn.Return<nQ, nP> {
      const j = yield* a7(() => this.#aD()),
        b = yield* j.complete(g, h).pipe(a6);
      if (!b) return false;
      const a = this.#d.store.ensureConnection(og, b.guildId, b.guildName);
      yield* this.#al(a.connectionId);
      const e = bR(this.#J, "8", {
        $9: og,
        $21: b,
        $8: this.#an(a) ?? this.#ao(og),
      });
      yield* this.#i.set(a.connectionId, bi(e.c));
      this.#d.store.updateConnection(a.connectionId, bf(e.u));
      const f = this.#d.store.connection(a.connectionId);
      if (f) yield* this.#af(f);
      this.#z?.reconnect();
      return true;
    }, mQ.uninterruptible)
    .bind(this);
  readonly disconnectDiscordGuild = mQ
    .fn("MessagingService.disconnectDiscordGuild")(function* (this: nN, b: nM) {
      const a = yield* a7(() => this.#aj(og, b)),
        c = yield* this.#ak(a);
      if (this.#C) yield* this.#C.unlink(b).pipe(a6);
      yield* this.#al(a.connectionId);
      yield* this.#i.clear(a.connectionId);
      yield* a7(() =>
        this.#d.store.updateConnection(a.connectionId, {
          enabled: false,
          lastErrorCode: null,
        }),
      );
      this.#z?.reconnect();
      if (c) yield* this.#am(c);
    }, mQ.uninterruptible)
    .bind(this);
  readonly deliver = mQ
    .fn("MessagingService.deliver")(function* (this: nN, c: nM, a: oo): mQ.fn.Return<nw.IngressAnswer> {
      if (a.platform === "telegram") {
        yield* this.#aE(c, a).pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
        return {
          status: 200,
        };
      }
      const b = this.#d.store.connectionForWorkspace(a.platform, c);
      if (!b)
        return {
          status: 404,
        };
      if (!b.enabled)
        return {
          status: 200,
        };
      const e = yield* this.#aF(b, a.queued === true);
      if (!e?.deliver)
        return {
          status: 503,
        };
      return yield* e.deliver(a);
    })
    .bind(this);
  readonly addTelegramOrchestrator = mQ
    .fn("MessagingService.addTelegramOrchestrator")(function* (this: nN, a: n9) {
      return yield* this.#x.withPermit(this.#ax(nX, a));
    }, mQ.uninterruptible)
    .bind(this);
  readonly addWhatsAppOrchestrator = mQ
    .fn("MessagingService.addWhatsAppOrchestrator")(function* (this: nN, a: n9) {
      return yield* this.#x.withPermit(this.#ax(oN, a));
    }, mQ.uninterruptible)
    .bind(this);
  readonly #ax = mQ.fn("MessagingService.addSharedOrchestrator")(function* (
    this: nN,
    a: "telegram" | "whatsapp",
    b: n9,
  ) {
    const g = this.#d.store.connections().filter((b) => b.platform === a);
    if (!g.length)
      return yield* new MessagingOperationFailed({
        cause: new Error(mR(a === "telegram" ? n4 : "error.messaging.whatsappNotConnected")),
      });
    const e = this.#ao(a);
    if (e) {
      this.#aG(a, e);
      return {
        agentId: e,
        sectionId: null,
      };
    }
    const f = a === "telegram",
      c = yield* this.#h
        .createAgentProfile({
          ...(f ? m4() : m6()),
          ...(f ? m_ : m$),
          ...(b.provider
            ? {
                provider: b.provider,
              }
            : {}),
          ...(b.model
            ? {
                model: b.model,
              }
            : {}),
          ...(b.reasoningEffort
            ? {
                reasoningEffort: b.reasoningEffort,
              }
            : {}),
          startOnRunnableProvider: true,
        })
        .pipe(a6),
      i = f ? m0() : m1();
    for (const a of i)
      this.#h.createMemory({
        agentId: c.id,
        text: a,
      });
    this.#aG(a, c.id);
    const j = yield* this.#aA(c.id).pipe(
      mQ.catch((a) => {
        this.#aB(a.cause);
        return mQ.succeed(null);
      }),
    );
    return {
      agentId: c.id,
      sectionId: j,
    };
  });
  readonly connectTelegramChat = mQ
    .fn("MessagingService.connectTelegramChat")(function* (
      this: nN,
      f: mF.ConnectTelegramChatInput["place"],
      g: nQ,
    ): mQ.fn.Return<n2, nP> {
      const { app: a, ingress: b } = yield* a7(() => this.#aH());
      this.#ag();
      const h = b.acquire(nX),
        c = setTimeout(() => this.#ag(), mZ * 1_000);
      c.unref?.();
      this.#M = {
        release: h,
        timer: c,
      };
      const d = yield* mQ
          .all([this.#aI(b), a.createLink()], {
            concurrency: pb,
          })
          .pipe(
            mQ.map(([, a]) => a),
            mQ.onError(() => mQ.sync(() => this.#ag())),
          ),
        e = no(d.botUsername, d.code, f);
      if (g) yield* b2(() => a.openExternal(e));
      return {
        url: e,
        nonce: null,
      };
    })
    .bind(this);
  #aF(
    a: {
      connectionId: nM;
      enabled: nQ;
    },
    e: nQ,
  ): mQ.Effect<dn["transport"] | nZ> {
    const b = () => (a.enabled ? this.#n.get(a.connectionId)?.transport : undefined),
      c = this.#n.get(a.connectionId),
      d = bt(this.#J, "l", {
        $4: a.connectionId,
        $3b: a.enabled,
        $22: c !== undefined,
        $2p: c?.state ?? null,
        $X: this.#L,
        $1W: e,
        $23: Boolean(b()?.deliver),
        now: Date.now(),
      });
    if (typeof d !== "number") return mQ.sync(b);
    return mQ
      .callback<void>((d) => {
        const b = this.#o.get(a.connectionId) ?? new Set<() => void>(),
          c = () => d(mQ.void);
        b.add(c);
        this.#o.set(a.connectionId, b);
        return mQ.sync(() => {
          b.delete(c);
          if (b.size === 0) this.#o.delete(a.connectionId);
        });
      })
      .pipe(
        mQ.timeoutOrElse({
          duration: d,
          orElse: () => mQ.void,
        }),
        mQ.map(b),
      );
  }
  #aI(a: n6): mQ.Effect<void, nP> {
    const b = bu(this.#J, "s", {
      $0j: "telegramReady",
    });
    return mQ
      .callback<void, nP>((b) => {
        const c = (c: nw.IngressState) => {
          if (a.telegram.available()) b(mQ.void);
          else if (c === "online") b(bo(this.#aJ(c, null)));
          else return false;
          return true;
        };
        if (c(a.state())) return;
        const d = a.onState((a) => {
          if (c(a)) d();
        });
        return mQ.sync(d);
      })
      .pipe(
        mQ.timeoutOrElse({
          duration: b,
          orElse: () =>
            mQ.suspend(() => (a.telegram.available() ? mQ.void : bo(this.#aJ(a.state(), a.failure?.() ?? null)))),
        }),
      );
  }
  #ag(): void {
    const a = this.#M;
    this.#M = null;
    if (!a) return;
    clearTimeout(a.timer);
    a.release();
  }
  readonly disconnectTelegramChat = mQ
    .fn("MessagingService.disconnectTelegramChat")(function* (this: nN, b: nM) {
      const { app: g, ingress: c } = yield* a7(() => this.#aH()),
        a = yield* a7(() => this.#aj(nX, b)),
        e = yield* this.#ak(a),
        f = this.#i.get(a.connectionId)?.botId;
      yield* mQ.acquireUseRelease(
        mQ.sync(() => c.acquire(nX)),
        () =>
          mQ.gen(
            {
              self: this,
            },
            function* () {
              yield* this.#al(a.connectionId);
              if (f && a.lastErrorCode !== "removed")
                yield* c.telegram
                  .call(f, "leaveChat", {
                    chat_id: Number(b),
                  })
                  .pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
            },
          ),
        (a) => mQ.sync(a),
      );
      yield* a7(() => this.#d.history.forget(a.connectionId));
      yield* this.#i.clear(a.connectionId);
      yield* a7(() =>
        this.#d.store.updateConnection(a.connectionId, {
          enabled: false,
          lastErrorCode: null,
        }),
      );
      yield* g.unlink(b).pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
      if (e) yield* this.#am(e);
    }, mQ.uninterruptible)
    .bind(this);
  readonly #aE = mQ.fn("MessagingService.deliverTelegram")(function* (
    this: nN,
    b: nM,
    c: Extract<
      oo,
      {
        platform: "telegram";
      }
    >,
  ): mQ.fn.Return<void, nP> {
    const { botId: f } = c,
      e = nk(c.body);
    if (!e) return;
    const g = c.linked ? yield* nn(e) : null;
    if (g) return yield* this.#aK(f, b, g.title);
    const a = this.#d.store.connectionForWorkspace(nX, b);
    if (!a || (a.appId && a.appId !== f)) return;
    const h = yield* this.#aF(a, c.queued === true);
    if (h?.deliver) {
      yield* h.deliver(c);
      return;
    }
    const k = yield* nf(e, f, b);
    if (a.lastErrorCode === "removed" || this.#i.status(a.connectionId) === "missing" || !k) return;
    const j = yield* ne(e, b);
    if (j) yield* this.#aL(a.connectionId, j);
    yield* this.#al(a.connectionId);
    this.#d.store.updateConnection(a.connectionId, {
      enabled: true,
      lastErrorCode: "removed",
    });
    if (this.#E) yield* this.#E.unlink(b).pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
  });
  readonly #aK = mQ.fn("MessagingService.linkTelegramChat")(function* (this: nN, g: nM, f: nM, h: nM) {
    const { ingress: m } = yield* a7(() => this.#aH()),
      a = yield* a7(() => this.#d.store.ensureConnection(nX, f, h));
    yield* this.#al(a.connectionId);
    const o = yield* m.telegram.call(g, "getMe", {}).pipe(mQ.catch(() => mQ.succeed({}))),
      e = bR(this.#J, "n", {
        $3O: g,
        $3t: f,
        $2K: h,
        me: o,
        $8: this.#an(a) ?? this.#ao(nX),
      }),
      j = mT(e.b) ? e.b : "";
    yield* this.#i.set(a.connectionId, bi(e.c));
    this.#d.store.updateConnection(a.connectionId, bf(e.u));
    const k = this.#d.store.connection(a.connectionId);
    if (k) yield* this.#af(k);
    this.#ag();
    const l = this.#n.get(a.connectionId);
    if (l)
      yield* l.adapter
        .post(
          {
            platformChannelId: f,
            replyThreadId: null,
          },
          {
            text: mR("status.messaging.telegramLinked", {
              bot: j ? `@${j}` : "OpenBot",
            }),
          },
        )
        .pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
  }, mQ.uninterruptible);
  #ao(b: nU): nM | nO {
    const a = bt(this.#J, "3", {
      $A: this.#d.store.connections(),
      $0J: this.#h.listAgents().map((a) => a.id),
      $9: b,
    });
    return mT(a) ? a : null;
  }
  #az(a: nU, b: nM): void {
    const c = bq(this.#J, "c", {
      $A: this.#d.store.connections(),
      $0J: this.#h.listAgents().map((a) => a.id),
      $9: a,
    }).filter(mT);
    for (const a of c)
      this.#d.store.updateConnection(a, {
        orchestratorAgentId: b,
      });
  }
  #aG(b: "telegram" | "whatsapp", a: nM): void {
    const c = bq(this.#J, "0", {
      $A: this.#d.store.connections(),
      $9: b,
      $5: a,
    }).filter(mT);
    for (const b of c)
      this.#d.store.updateConnection(b, {
        orchestratorAgentId: a,
      });
  }
  readonly #af = mQ.fn("MessagingService.startConnection")(function* (this: nN, b: bL) {
    const f = this.#i.get(b.connectionId),
      c = this.#j.get(b.platform);
    if (!c || !f?.[c.requiredCredential]) return;
    if (b.lastErrorCode === "removed") return;
    const a: dn = {
      record: b,
      adapter: c.createAdapter(f, {
        connectionId: b.connectionId,
        rateLimited: (c) => {
          a.retryAt = c;
          this.#Q(this.#aM(a, "rate_limited"));
          const d = bu(this.#J, "h", {
              $3c: c,
              now: Date.now(),
            }),
            e = setTimeout(() => {
              if (this.#n.get(b.connectionId) !== a || a.retryAt !== c) return;
              a.retryAt = null;
              if (a.state === "rate_limited") this.#Q(this.#aM(a, a.reported));
            }, d);
          e.unref?.();
        },
      }),
      transport: null,
      identity: null,
      state: qn,
      reported: qn,
      retryAt: null,
    };
    this.#n.set(b.connectionId, a);
    const g = yield* mQ.result(a.adapter.identify().pipe(a6));
    if (nm.isFailure(g)) {
      const c = g.failure.cause;
      if (this.#n.get(b.connectionId) !== a) return;
      if (c instanceof nw.MessagingConnectionError) return yield* this.#aM(a, c.state);
      const e = bu(this.#J, "s", {
          $0j: "identify",
        }),
        d = setTimeout(() => {
          if (this.#n.get(b.connectionId) === a) this.#Q(this.#aN(b.connectionId));
        }, e);
      d.unref?.();
      a.transport = {
        start: () => undefined,
        reconnect: () => this.#Q(this.#aN(b.connectionId)),
        stop: () => mQ.sync(() => clearTimeout(d)),
      };
      return yield* this.#aM(a, "reconnecting");
    }
    a.identity = g.success;
    if (this.#n.get(b.connectionId) !== a) return;
    const e = a.identity;
    this.#d.store.updateConnection(b.connectionId, {
      workspaceName: e.workspaceName,
      botUserId: e.botUserId,
      appId: e.appId,
    });
    a.record = this.#d.store.connection(b.connectionId) ?? b;
    const h = c.createTransport(f, e);
    a.transport = h;
    h.start({
      state: (c, e) => {
        a.reported = c;
        if (c === "connected") a.retryAt = null;
        const d = e?.migratedTo;
        this.#Q(d ? this.#aL(b.connectionId, d).pipe(mQ.andThen(this.#aM(a, c))) : this.#aM(a, c));
      },
      message: (b) => this.#Q(this.#aO(a, b)),
      action: (b) => this.#Q(this.#aP(a, b)),
      renamed: (b) => this.#Q(this.#aQ(a, b)),
      placeCreated: (c) => {
        const b = a.adapter.joinPlace?.(c);
        if (b) this.#Q(b.pipe(a6));
      },
    });
    bt(this.#J, "2", {
      $4: b.connectionId,
    });
    for (const a of [...(this.#o.get(b.connectionId) ?? [])]) a();
    const k = a.adapter.joinPublicPlaces?.();
    if (k)
      yield* mQ.forkIn(k.pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause)))), this.#N, {
        startImmediately: true,
      });
  });
  readonly #aQ = mQ.fn("MessagingService.renamed")(function* (this: nN, a: dn, e: nM) {
    const b = cc(this.#J, "v", {
      $1Z: e,
      max: 256,
    });
    this.#d.store.updateConnection(a.record.connectionId, {
      workspaceName: b,
    });
    const c = this.#i.get(a.record.connectionId);
    if (c?.chatTitle !== undefined)
      yield* this.#i.set(a.record.connectionId, {
        ...c,
        chatTitle: b,
      });
  });
  readonly #aN = mQ.fn("MessagingService.restart")(function* (this: nN, a: nM): mQ.fn.Return<void, nP> {
    yield* this.#al(a);
    const b = this.#d.store.connection(a);
    if (b?.enabled) yield* this.#af(b);
  });
  readonly #al = mQ.fn("MessagingService.stopConnection")(function* (this: nN, a: nM): mQ.fn.Return<void, nP> {
    const c = this.#n.get(a);
    this.#n.delete(a);
    const b = c?.transport;
    if (b) yield* b.stop();
  });
  readonly #aM = mQ.fn("MessagingService.setState")(function* (this: nN, a: dn, b: mF.MessagingConnectionState) {
    const c = a.state === "connected";
    a.state = b;
    if (b === "connected" && !c && this.#n.get(a.record.connectionId) === a) this.#Q(this.#aR(a));
    if (
      cl(this.#J, "t", {
        $h: b,
      })
    ) {
      this.#d.store.updateConnection(a.record.connectionId, {
        lastErrorCode: b,
      });
      gJ.warn("A messaging connection stopped.", {
        platform: a.record.platform,
        state: b,
      });
      const c: mQ.Effect<void, fo | f5 | nP> | nZ =
        a.record.platform === "whatsapp" || a.record.platform === "whatsapp-agent"
          ? undefined
          : a.record.platform === "telegram"
            ? this.#E?.unlink(a.record.workspaceId)
            : a.record.platform === "discord"
              ? this.#C?.unlink(a.record.workspaceId)
              : this.#B?.unlink(a.record.workspaceId);
      if (c) yield* c.pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
      if (b === "removed" && this.#n.get(a.record.connectionId) === a) yield* this.#al(a.record.connectionId);
    }
  });
  readonly #aL = mQ.fn("MessagingService.rememberTelegramMove")(function* (this: nN, a: nM, c: nM) {
    const b = this.#i.get(a);
    if (b)
      yield* this.#i
        .set(a, {
          ...b,
          migratedTo: c,
        })
        .pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
  });
  #_(a: nM): or | nO {
    const b = this.#d.store.connection(a);
    if (!b?.enabled) return null;
    const c = this.#i.get(a)?.migratedTo,
      e = c ? this.#d.store.connectionForWorkspace(nX, c) : undefined;
    return gK<or | nO>(
      "connectionStopReason",
      this.#J,
      b.enabled,
      this.#Z(b).state,
      Boolean(this.#n.get(a)?.identity),
      this.#i.status(a),
      c ?? null,
      e?.enabled === true,
      e?.connectionId ?? null,
    );
  }
  #Z(a: bL): os {
    const b = this.#n.get(a.connectionId),
      c = this.#i.status(a.connectionId);
    return gK<os>(
      "connectionSummary",
      this.#J,
      a,
      c,
      c === "saved" ? this.#i.get(a.connectionId) : null,
      this.#j.get(a.platform)?.requiredCredential ?? null,
      b?.state ?? null,
      b?.retryAt ?? null,
      b?.identity?.missingScopes ?? [],
    );
  }
  readonly #aO = mQ.fn("MessagingService.receive")(function* (this: nN, b: dn, a: nw.InboundMessage) {
    if (!b.identity) return;
    const u = b.identity,
      g = this.#d.store,
      e = g.linkByKey(b.record.connectionId, a.platformChannelId, a.threadKey),
      [v, w, x, n, o, y, z] = gK<[nQ, nQ, nQ, nM | nO, KNA, nM | nO, dD | nO]>(
        "receiveEntry",
        this.#J,
        b.record.platform,
        a,
        e,
        u.botUserId,
        g.allowedRoles(b.record.connectionId),
        this.#an(b.record),
        this.#F?.everyMessageGroup(b.record.connectionId, a.platformChannelId) === true,
        this.#h.listAgents().map((a) => ({
          id: a.id,
          name: a.name,
        })),
        g.pings(b.record.connectionId, a.platformChannelId, a.threadKey),
      );
    if (!v || w) return;
    if (x && e) {
      if (yield* this.#d.stop(e.linkId, a.authorId).pipe(a6)) {
        yield* this.#au(b, a.target, a.platformMessageId, "stopped", true);
        return;
      }
    }
    const { adapter: c } = b,
      r = bu(this.#J, "s", {
        $0j: "receiveName",
      }),
      A = bu(this.#J, "s", {
        $0j: "receiveContext",
      }),
      [s, B, t, C] = yield* mQ.all(
        [
          c.authorName(a.authorId).pipe(
            a6,
            mQ.timeoutOrElse({
              duration: r,
              orElse: () => mQ.succeed(a.authorId),
            }),
          ),
          nu([...a.mentionedUserIds, ...(a.replyTo?.mentionedUserIds ?? [])], (a) => c.authorName(a)),
          a.isDirect
            ? mQ.succeed(null)
            : c.placeName(a.platformChannelId).pipe(
                a6,
                mQ.timeoutOrElse({
                  duration: r,
                  orElse: () => mQ.succeed(a.platformChannelId),
                }),
              ),
          (c.platform === "discord" || c.platform === "telegram") && !a.isDirect
            ? c.history(a.platformChannelId, a.threadKey, e?.historyCursor ?? null, a.platformMessageId).pipe(
                mQ.timeoutOrElse({
                  duration: A,
                  orElse: () => mQ.succeed([]),
                }),
                mQ.catch(() => mQ.succeed([])),
              )
            : mQ.succeed([]),
        ],
        {
          concurrency: pb,
        },
      ),
      i = a.replyTo,
      j = be<{
        named: nM;
        replyTo: hk["replyTo"] | nO;
        workflow:
          | {
              k: 0;
              mention: nI.MessagingDiscordMention;
            }
          | {
              k: 1;
              mention: nI.MessagingTelegramMention;
            }
          | {
              k: 2;
              mention: nI.MessagingSlackMention;
            }
          | {
              k: 3;
              mention: nO;
            };
      }>("i", {
        $0: this.#J,
        $a: a,
        $0K: [...B.entries()],
        $1G: Boolean(e),
        $42: z,
        $24: y,
        $9: b.record.platform,
        $4: b.record.connectionId,
        $10: b.record.workspaceName,
        $Y: s,
        $2L: t ?? a.platformChannelId,
        $25: new Date().toISOString(),
      }),
      D = j.named,
      E = j.replyTo,
      f = j.workflow;
    if (f.k !== 3) {
      const b =
        f.k === 0
          ? yield* this.#d.workflowMention(f.mention)
          : f.k === 1
            ? yield* this.#d.workflowTelegramMention(f.mention)
            : yield* this.#d.slackWorkflowMention(f.mention);
      if (b === "skipped") yield* c.react(a.target, a.platformMessageId, "failed", true).pipe(mQ.catch(() => mQ.void));
      if (b !== "none") return;
    }
    if (!n) {
      if (o)
        yield* c
          .post(a.target, {
            text: mR(o),
          })
          .pipe(a6);
      return;
    }
    const m = nG(this.#l, nz());
    yield* mQ.acquireUseRelease(
      mQ.succeed(m),
      () =>
        mQ.gen(
          {
            self: this,
          },
          function* () {
            const h = (c: nM) => this.#d.received(`messaging:${b.record.connectionId}:${a.platformChannelId}:${c}`),
              j = c6(
                bq(this.#J, "4", {
                  $0D: Boolean(e),
                  $3P: i ?? null,
                  $0L: Boolean(e && i?.messageId && h(i.messageId)),
                  $07: C.map((a) => ({
                    ...a,
                    delivered: h(a.id),
                  })),
                  $11: a.files.length,
                }),
              ),
              { paths: l, skipped: k } = yield* this.#aS(c, [...a.files, ...j.map((a) => a.file)], m),
              o = be<nI.MessagingReceiveInput>("l", {
                $0: this.#J,
                $4: b.record.connectionId,
                $5: n,
                $a: a,
                $Y: s,
                $3Q: D,
                $2L: t,
                $2M: l,
                $3d: E,
                $07: j.map((a) => ({
                  label: a.label,
                  skipped: k.has(a.file),
                })),
                $3R: a.files.map((a) => {
                  const b = k.get(a);
                  return b
                    ? {
                        name: a.name,
                        reason: b,
                      }
                    : {
                        name: a.name,
                      };
                }),
              }),
              f = yield* this.#d.receive(o).pipe(a6);
            if (f.status === "duplicate") return;
            const g = `${f.link.linkId}:${a.platformMessageId}`;
            if (f.status === "busy") {
              if (!this.#av(b.record.connectionId, a.target) && !this.#ap(b.record.connectionId, a.target))
                yield* c
                  .post(a.target, {
                    text: mR("status.messaging.busy"),
                  })
                  .pipe(a6);
              yield* this.#au(b, a.target, a.platformMessageId, "failed", true);
              return;
            }
            bt(this.#J, "q", {
              $k: g,
              $3u: a.target,
            });
            yield* this.#au(b, a.target, a.platformMessageId, "received", true);
            if (f.waiting)
              yield* this.#U(
                f.link.linkId,
                mQ.gen(
                  {
                    self: this,
                  },
                  function* () {
                    if (
                      this.#q.has(g) ||
                      !cl(this.#J, "w", {
                        $k: g,
                      }) ||
                      this.#ap(b.record.connectionId, a.target) ||
                      this.#av(b.record.connectionId, a.target)
                    )
                      return;
                    const d = yield* c
                      .post(a.target, {
                        text: mR("status.messaging.queued"),
                      })
                      .pipe(a6);
                    this.#q.set(g, {
                      connectionId: b.record.connectionId,
                      target: a.target,
                      messageId: d,
                      stopToken: null,
                    });
                    this.#p.restored.delete(g);
                    yield* this.#p.save();
                  },
                ),
              );
          },
        ),
      () =>
        b2(() =>
          nL(m, {
            recursive: true,
            force: true,
          }),
        ).pipe(mQ.orDie),
    );
  }, mQ.uninterruptible);
  #aT(c: nM, e: nM | nO): nM | nO {
    const [a, b] = gK<
      [
        (
          | "status.messaging.delegatedBehindOtherWork"
          | "status.messaging.delegated"
          | "status.messaging.delegatedToBusy"
          | "status.messaging.delegatedTo"
          | nO
        ),
        nM | nO,
      ]
    >(
      "delegatedStatus",
      this.#J,
      this.#d.teammateRequests(c, e),
      this.#h.listAgents().map((a) => ({
        id: a.id,
        name: a.name,
      })),
    );
    if (a === null) return null;
    if (a === "status.messaging.delegatedBehindOtherWork" || a === "status.messaging.delegated") return mR(a);
    if (!b) throw new Error(nS);
    return mR(a, {
      agent: b,
    });
  }
  #an(b: bL): nM | nO {
    const a = this.#d.store.connection(b.connectionId)?.orchestratorAgentId ?? null;
    return a && this.#h.listAgents().some((b) => b.id === a) ? a : null;
  }
  readonly #aS = mQ.fn("MessagingService.download")(function* (this: nN, d: n3, e: readonly n$[], c: nM) {
    const a: nM[] = [],
      b = new Map<n$, nM>();
    let f = 0;
    for (const [h, g] of e.entries()) {
      const e = bt(this.#J, "e", {
        $2M: a.length,
        $3S: f,
        $43: g.size,
        $2N: ns.attachments,
        $2q: m8.fileBytes,
        $26: m8.totalBytes,
      });
      if (mT(e)) {
        b.set(g, e);
        continue;
      }
      if (typeof e !== "number") throw new Error(nS);
      const i = yield* mQ.result(
        mQ.gen(function* () {
          yield* b2(() =>
            nH(nG(c, String(h)), {
              recursive: true,
              mode: 0o700,
            }),
          );
          const a = nG(c, String(h), nE(g.name) || "file");
          yield* d.download(g, a, e).pipe(a6);
          return a;
        }),
      );
      if (nm.isFailure(i)) {
        const a = i.failure.cause;
        b.set(
          g,
          (yield* mS.messagingTooLargeNative(this.#aU(a)))
            ? "too large"
            : "the download failed; the sender can send it again",
        );
        this.#aB(a, "A messaging file did not download.");
      } else {
        f += g.size;
        a.push(i.success);
      }
    }
    return {
      paths: a,
      skipped: b,
    };
  });
  readonly #X = mQ.fn("MessagingService.promptContext")(function* (this: nN, a: h3, c: hk) {
    const b = this.#n.get(a.connectionId),
      d = b?.record.workspaceName ?? null;
    if (!b)
      return {
        workspaceName: d,
        place: a.title,
        messages: [],
        cursor: null,
        skippedFiles: [],
      };
    const e = a.isDirect ? pV : yield* b.adapter.placeName(a.platformChannelId).pipe(a6),
      f = yield* b.adapter
        .history(a.platformChannelId, a.threadKey, a.historyCursor, c.platformMessageId)
        .pipe(mQ.catch(() => mQ.succeed([])));
    return {
      workspaceName: d,
      place: e,
      messages: f,
      cursor: c.platformMessageId,
      skippedFiles: [],
    };
  });
  readonly #Y = mQ.fn("MessagingService.recentMessages")(function* (
    this: nN,
    a: h3,
    c: nI.MessagingHistoryScope,
    d: nR,
    e: oa,
  ): mQ.fn.Return<nI.MessagingHistory | nO, nP> {
    const b = this.#n.get(a.connectionId);
    if (!b?.identity) return null;
    const f = a.isDirect ? pV : yield* b.adapter.placeName(a.platformChannelId).pipe(a6),
      g = yield* this.#aV(b.adapter, a.platformChannelId, c === "conversation" ? a.threadKey : null, d, e).pipe(a6);
    return {
      platform: b.record.platform,
      place: f,
      ...g,
    };
  });
  readonly #$ = mQ.fn("MessagingService.outboundPlaces")(function* (this: nN, c: nM) {
    const a = this.#n.get(c);
    if (!a?.identity)
      return {
        error: nI.MESSAGING_NOT_RUNNING,
      };
    const b = bt(this.#J, "u", {
      $9: a.record.platform,
      $1j: nI.TELEGRAM_LINKED_CHATS,
    });
    return yield* a.adapter.places().pipe(
      mQ.map((a) =>
        mT(b)
          ? {
              ...a,
              note: b,
            }
          : a,
      ),
      mQ.catch((a) =>
        mQ.map(mS.messagingRefusalNative(this.#aW(a)), (a) => ({
          error: a,
        })),
      ),
    );
  });
  readonly #aa = mQ.fn("MessagingService.outboundHistory")(function* (this: nN, c: nM, b: nM, d: nR, e: oa) {
    const a = this.#n.get(c);
    if (!a?.identity)
      return {
        error: nI.MESSAGING_NOT_RUNNING,
      };
    const f = a.record.platform;
    return yield* mQ
      .gen(
        {
          self: this,
        },
        function* () {
          const c = a.adapter.place
            ? yield* a.adapter.place(b)
            : (yield* a.adapter.places()).places.find((a) => a.id === b);
          if (!c)
            return {
              error:
                "This connection has no place with that id. Call openbot.messaging_list_places with the connection for the ids.",
            };
          const g = yield* this.#aV(a.adapter, b, null, d, e);
          return {
            history: {
              platform: f,
              place: c.name,
              ...g,
            },
          };
        },
      )
      .pipe(
        mQ.catch((a) =>
          mQ.map(mS.messagingRefusalNative(this.#aW(a)), (a) => ({
            error: `${a} When the platform limits reads, try again in a minute.`,
          })),
        ),
      );
  });
  readonly #ab = mQ.fn("MessagingService.outboundPost")(function* (
    this: nN,
    v: nM,
    j: nV,
    w: nM,
    c: nI.MessagingAnswerFile[] = [],
    f: ed[] = [],
  ) {
    const a = this.#n.get(v);
    if (!a?.identity)
      return {
        error: nI.MESSAGING_NOT_RUNNING,
        failure: "not-running" as const,
      };
    const l = a.adapter.postEmbeds,
      m = gK<
        | {
            k: false;
            e: nM;
          }
        | {
            k: true;
            t: nV;
            g: nM | nO;
          }
      >(
        "outboundPrecheck",
        this.#J,
        a.record.platform,
        a.identity,
        j,
        a.adapter.placeId?.(j.platformChannelId) ?? j.platformChannelId,
        f.length,
        Boolean(l),
      );
    if (!m.k)
      return {
        error: m.e,
        failure: "refused" as const,
      };
    const { t: b, g: o } = m,
      d = mW(w),
      x = a.identity.botUserId,
      y = a.record.platform === "slack" ? (yield* mX(d)).filter((a) => a !== x) : [],
      h = a.adapter.directChat?.(b) ?? null;
    if (!d.trim() && !f.length && c.length) {
      const d = yield* mQ.result(
        a.adapter.upload(b, c).pipe(mQ.provideService(nw.WhatsAppPostNeedsConfirmation, false)),
      );
      if (nm.isFailure(d)) {
        const a = yield* mS.messagingRefusalNative(this.#aW(d.failure));
        return {
          error: `${a} A file can be in the place already. Do not post it again only because of this error.`,
          failure: "unknown" as const,
        };
      }
      const [e, f, g] = gK<[nM | nO, nM | nO, OutPostedFile | nY]>(
        "outboundUploadDone",
        this.#J,
        c.map((a) => a.name),
        d.success.skipped,
        d.success.firstId,
        h,
        b.platformChannelId,
      );
      if (e && f) a.adapter.rememberPost?.(b, e, f);
      return g;
    }
    const i = c.length === 1 && !f.length ? c[0] : undefined;
    if (i && a.adapter.postFileWithText) {
      const c = yield* mQ.result(a.adapter.postFileWithText(b, d, i));
      if (nm.isFailure(c)) {
        const e = c.failure.cause,
          f = yield* mS.messagingRefusalNative(this.#aW(c.failure));
        if (!(e instanceof nw.WhatsAppPostUnconfirmed))
          return {
            error: f,
            failure: "unknown" as const,
          };
        const [g, j, k] = gK<[nM | nO, nM | nO, nY]>(
          pN,
          this.#J,
          "unconfirmed",
          d,
          i.name,
          o,
          b.platformChannelId,
          h,
          f,
          e.messageId,
        );
        if (g && j) a.adapter.rememberPost?.(b, g, j);
        return k;
      }
      if (c.success) {
        const [e, f, g] = gK<[nM | nO, nM | nO, ob]>(
          pN,
          this.#J,
          "success",
          d,
          i.name,
          o,
          b.platformChannelId,
          h,
          c.success,
        );
        if (e && f) a.adapter.rememberPost?.(b, e, f);
        return g;
      }
    }
    const q: mQ.Effect<h2> = c.length
        ? a.adapter.upload(b, c).pipe(
            mQ.provideService(nw.WhatsAppPostNeedsConfirmation, false),
            mQ.map((a) => ({
              skipped: a.skipped,
              reason: null,
            })),
            mQ.catch((a) =>
              mS.messagingRefusalNative(this.#aW(a)).pipe(
                mQ.tap(() => mQ.sync(() => this.#aB(a.cause))),
                mQ.map((a) => ({
                  skipped: c.map((a) => a.name),
                  reason: a,
                })),
              ),
            ),
          )
        : mQ.succeed({
            skipped: [],
            reason: null,
          }),
      p = yield* (l && f.length ? l.call(a.adapter, b, d, f.map(eQ)) : a.adapter.postAnswer(b, d, null)).pipe(
        mQ.map((a) => gK<ob>("outboundPosted", this.#J, d, a, o, b.platformChannelId, y, h)),
        mQ.catch((a) =>
          mQ.gen(
            {
              self: this,
            },
            function* () {
              const e = yield* mS.messagingRefusalNative(this.#aW(a));
              if (!(a.cause instanceof nw.WhatsAppPostUnconfirmed)) return gK<nY>(o2, this.#J, e);
              const f = yield* q,
                g = yield* mS.messagingUnconfirmedNoteNative(c.length, f.skipped);
              return gK<nY>(o2, this.#J, e, g, d, h, b.platformChannelId);
            },
          ),
        ),
      );
    if (!("posted" in p)) return p;
    const r = yield* q,
      [s, u, z] = gK<[nM | nO, nM | nO, ob | OutPostedFile | nY]>(
        "outboundFinish",
        this.#J,
        p,
        c.map((a) => a.name),
        r.skipped,
        r.reason,
        d,
      );
    if (s && u) a.adapter.rememberPost?.(b, s, u);
    return z;
  });
  readonly #ac = mQ.fn("MessagingService.outboundDiscord")(function* (this: nN, a: nM, b: ow) {
    return yield* this.#aX(a, og, b);
  });
  readonly #ad = mQ.fn("MessagingService.outboundTelegram")(function* (this: nN, a: nM, b: ox) {
    return yield* this.#aX(a, nX, b);
  });
  readonly #ae = mQ.fn("MessagingService.outboundSlack")(function* (this: nN, a: nM, b: oy) {
    return yield* this.#aX(a, pK, b);
  });
  readonly #aX = mQ.fn("MessagingService.outboundSend")(function* (
    this: nN,
    e: nM,
    g: "discord" | "telegram" | "slack",
    a: ow | ox | oy,
  ) {
    const b = this.#n.get(e),
      d = b?.adapter.addEmoji,
      c = be<SendPlan>("m", {
        $0: this.#J,
        $9: g,
        $2O: b?.identity ?? null,
        $0M: b?.record.platform ?? null,
        $1H: Boolean(d),
        $44: a,
      });
    if ("failure" in c || !b || !d)
      return {
        failure: "not-running" as const,
      };
    if (c.react) {
      if (!("messageId" in a) || !("emoji" in a))
        return {
          failure: "refused" as const,
        };
      return yield* d(c.target, a.messageId, a.emoji).pipe(
        mQ.as({
          posted: true as const,
        }),
        mQ.catch((a) =>
          mQ.sync(() => {
            this.#aB(a.cause);
            return {
              failure: "refused" as const,
            };
          }),
        ),
      );
    }
    if (!("text" in a))
      return {
        failure: "refused" as const,
      };
    const f = yield* this.#ab(e, c.target, a.text);
    return "posted" in f
      ? {
          posted: true as const,
        }
      : {
          failure: f.failure,
        };
  });
  readonly #V = mQ.fn("MessagingService.activity")(function* (this: nN, a: oz) {
    if (!a.origin) return;
    const b = this.#n.get(a.link.connectionId),
      h = a.origin,
      e = `${a.link.linkId}:${h.platformMessageId}`,
      c = be<nV>("j", {
        $0: this.#J,
        $k: e,
        $3v: a.link,
      }),
      f = this.#q.get(e);
    if (a.type === "progress") {
      if (!b || !f?.messageId || !f.stopToken || f.final) return;
      const d = f.messageId,
        h = be<oc>("n", {
          $0: this.#J,
          $1Z: mW(a.text),
          $3T: mR(oH),
          $s: f.stopToken,
        }),
        g = yield* this.#aY(b.adapter, c, d, h).pipe(
          mQ.catch((a) =>
            mQ.sync(() => {
              this.#aB(a.cause);
              return d;
            }),
          ),
        );
      if (g !== d && this.#q.get(e) === f) {
        this.#q.set(e, {
          ...f,
          messageId: g,
        });
        yield* this.#p.save();
      }
      return;
    }
    if (a.type === "started") {
      if (!b) return;
      if (
        !f?.messageId &&
        (a.teammateRequest || this.#ap(b.record.connectionId, c) || this.#av(b.record.connectionId, c))
      ) {
        this.#q.set(e, {
          connectionId: b.record.connectionId,
          target: c,
          messageId: null,
          stopToken: null,
        });
        this.#p.restored.delete(e);
        yield* this.#p.save();
        return;
      }
      const d = f6();
      this.#s.set(d, {
        linkId: a.link.linkId,
        authorId: h.authorId,
        connectionId: b.record.connectionId,
      });
      if (f?.stopToken) this.#s.delete(f.stopToken);
      const i = be<oc>("q", {
          $0: this.#J,
          $1k: mR("status.messaging.working"),
          $2r: mR(oH),
          $s: d,
        }),
        g = f?.messageId ?? null;
      this.#q.set(e, {
        connectionId: b.record.connectionId,
        target: c,
        messageId: g,
        stopToken: d,
      });
      this.#p.restored.delete(e);
      const j = g ? yield* this.#aY(b.adapter, c, g, i).pipe(a6) : yield* b.adapter.post(c, i).pipe(a6);
      this.#q.set(e, {
        connectionId: b.record.connectionId,
        target: c,
        messageId: j,
        stopToken: d,
      });
      yield* this.#p.save();
      return;
    }
    bt(this.#J, "o", {
      $k: e,
    });
    const g = yield* this.#aZ(
      a,
      () => this.#aT(a.link.linkId, a.origin?.platformMessageId ?? null),
      this.#av(a.link.connectionId, c),
      this.#ap(a.link.connectionId, c),
      b !== undefined,
    );
    if (g.answer && b?.record.platform === "slack") {
      const e = b.identity?.botUserId,
        c = (yield* mX(g.text)).filter((a) => a !== e);
      if (c.length)
        yield* this.#d.recordPings({
          connectionId: a.link.connectionId,
          platformChannelId: a.link.platformChannelId,
          threadKey: a.link.threadKey,
          userIds: c,
          agentId: a.link.agentId,
          text: g.text,
        });
    }
    const i: kt = {
      connectionId: a.link.connectionId,
      target: c,
      messageId: f?.messageId ?? null,
      stopToken: f?.stopToken ?? null,
      final: g,
    };
    this.#q.set(e, i);
    this.#p.restored.delete(e);
    yield* this.#p.save();
    if (!b) return;
    yield* this.#a_(b, e, i);
    if (a.type === "finished" && a.status === "completed" && a.files.length) {
      const { adapter: e } = b,
        { skipped: f, firstId: g } = yield* e.upload(c, a.files).pipe(a6),
        d = bq(this.#J, "x", {
          $3U: a.files.map((a) => a.name),
          $3e: f,
        });
      if (g && mT(d[1])) e.rememberPost?.(c, g, d[1]);
      if (f.length && mT(d[2]))
        yield* e
          .post(c, {
            text: mR("status.messaging.filesSkipped", {
              names: d[2],
            }),
          })
          .pipe(a6);
    }
  });
  readonly #aZ = mQ.fn("MessagingService.finalPost")(function* (
    this: nN,
    a: Exclude<
      oz,
      {
        type: "started" | "progress";
      }
    >,
    c: () => nM | nO,
    d: nQ,
    e: nQ,
    f: nQ,
  ): mQ.fn.Return<cq> {
    const b = "answer" in a && typeof a.answer === "string" ? a.answer : "",
      g = b ? yield* mS.messagingQuietAnswerNative(b) : false;
    return be<cq>("s", {
      $0: this.#J,
      $2P: a,
      $0B: d,
      $27: e,
      $28: f,
      $1I: g,
      $3w: a.type !== "cancelled" && b ? mW(b) : "",
      $12: a.type === "cancelled" || a.followUp ? null : c(),
      $1J: mR(ot),
      $Z: mR(ou),
      $1l: mR(oj),
    });
  });
  readonly #a_ = mQ.fn("MessagingService.deliverFinal")(function* (this: nN, f: dn, c: nM, a: kt) {
    const b = a.final;
    if (!b || this.#q.get(c) !== a) return;
    const { adapter: d } = f,
      g = bt(this.#J, "f", {
        $k: c,
        $0k: a.messageId,
      }),
      e = mT(g) ? g : null;
    yield* mQ
      .gen(
        {
          self: this,
        },
        function* () {
          if (b.reaction) {
            const d = c.slice(c.indexOf(":") + 1);
            yield* this.#au(f, a.target, d, "received", false);
            yield* this.#au(f, a.target, d, b.reaction, true);
          }
          if (b.answer) {
            const c = yield* d.postAnswer(a.target, b.text, e).pipe(a6);
            if (c) d.rememberPost?.(a.target, c, b.text);
          } else if (b.text) yield* this.#a$(d, a.target, e, b.text);
          else if (e && d.remove) yield* d.remove(a.target, e).pipe(a6);
          else if (e) yield* this.#a$(d, a.target, e, mR(oj));
        },
      )
      .pipe(
        mQ.tapError((d) =>
          mQ.gen(
            {
              self: this,
            },
            function* () {
              const g = d instanceof MessagingOperationFailed ? d.cause : null,
                h = g instanceof nw.WhatsAppAnswerPartlySent,
                e = bq(this.#J, "d", {
                  $k: c,
                  $3f: (h ? g.cause : g) instanceof nw.WhatsAppRefusedError,
                  $29: h,
                  $1K: b.answer,
                  $0N: Boolean(b.replacesAnswer),
                  $0B: b.answer && this.#av(f.record.connectionId, a.target),
                  $Z: mR(ou),
                });
              if (e[1] === true) this.#a0(c, e[2] === true);
              if (e[0] === "forget") return yield* this.#a1(c, a);
              let i = a;
              if (b.answer && mU(e[4])) {
                i = {
                  ...a,
                  final: dp(e[4]),
                };
                this.#q.set(c, i);
                yield* this.#p.save();
              }
              if (e[0] === "settle") return this.#a2(f.record.connectionId);
              yield* this.#a1(c, i);
            },
          ),
        ),
      );
    yield* this.#a1(c, a);
  });
  #a0(a: nM, b: nQ): void {
    try {
      this.#d.noteUndelivered(
        a.slice(0, a.indexOf(":")),
        mR(b ? "status.messaging.whatsappPartlyDelivered" : "status.messaging.whatsappNotDelivered"),
      );
    } catch (a) {
      this.#aB(a, "Could not mark a WhatsApp answer as not delivered.");
    }
  }
  readonly #a1 = mQ.fn("MessagingService.forgetPost")(function* (this: nN, a: nM, b: kt) {
    bt(this.#J, "r", {
      $k: a,
    });
    if (this.#q.get(a) === b) this.#q.delete(a);
    if (b.stopToken) this.#s.delete(b.stopToken);
    yield* this.#p.save();
  });
  #aR(a: dn): mQ.Effect<void, nP> {
    return mQ.sync(() => {
      const b = a.record.connectionId;
      for (const [c, e] of [...this.#q]) {
        if (e.connectionId !== b) continue;
        const g = c.slice(0, c.indexOf(":"));
        let f = e;
        if (!f.final) {
          if (!this.#p.restored.has(c)) continue;
          if (this.#d.isPending(g, c.slice(g.length + 1))) continue;
          this.#p.restored.delete(c);
          const a = this.#ap(b, f.target) || this.#av(b, f.target),
            e = a ? "" : mR(ot);
          f = {
            ...f,
            final: {
              answer: false,
              text: e,
              reaction: "stopped",
            },
          };
          this.#q.set(c, f);
        }
        this.#Q(this.#U(g, this.#a_(a, c, f)));
      }
      const c = b1(
        bt(this.#J, "g", {
          $4: b,
        }),
      );
      for (const b of c) this.#Q(this.#a3(a, b));
    });
  }
  #a2(a: nM): void {
    if (!this.#K || this.#v.has(a)) return;
    const c = bu(this.#J, "s", {
        $0j: "settle",
      }),
      b = setTimeout(() => {
        this.#v.delete(a);
        const b = this.#n.get(a);
        if (b?.state === "connected") this.#Q(this.#aR(b));
        else if (b) this.#a2(a);
      }, c);
    b.unref?.();
    this.#v.set(a, b);
  }
  readonly #a$ = mQ.fn("MessagingService.say")(function* (this: nN, a: n3, b: nV, c: nM | nO, d: nM) {
    if (c)
      yield* this.#aY(a, b, c, {
        text: d,
      }).pipe(a6);
    else
      yield* a
        .post(b, {
          text: d,
        })
        .pipe(a6);
  });
  readonly #aY = mQ.fn("MessagingService.replaceStatus")(function* (this: nN, a: n3, c: nV, b: nM, e: oc) {
    const d = yield* a.edit(c, b, e);
    if (d !== b && a.remove) yield* a.remove(c, b).pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
    return d;
  });
  #Q<A>(a: mQ.Effect<A, nP>): void {
    if (!this.#K) return;
    mQ.runFork(
      a.pipe(
        mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))),
        mQ.uninterruptible,
        mQ.forkIn(this.#N, {
          startImmediately: true,
        }),
      ),
    );
  }
  #W(a: mF.AgentEvent): void {
    if (a.type === "approval")
      this.#Q(this.#a4(a.approval, this.#h.approvalExecutionThreadId(a.approval.requestId) ?? a.approval.threadId));
    else if (a.type === "agent-input-resolved" && a.kind === "approval") this.#Q(this.#a5(a.requestId));
  }
  readonly #a4 = mQ.fn("MessagingService.approval")(function* (this: nN, a: mF.AgentApproval, l: nM) {
    const i = this.#d.store.linkForThread(l),
      e = i ? null : this.#d.teammateRequest(a.agentId, a.turnId),
      b = i ?? e?.link;
    if (!b) return;
    const f = e?.origin ?? this.#d.runningOrigin(b.linkId)?.origin,
      g = f ? `${b.linkId}:${f.platformMessageId}` : null,
      m = (g ? this.#q.get(g)?.target : undefined) ?? null,
      o = e ? this.#h.listAgents().find((b) => b.id === a.agentId)?.name : null,
      c = be<
        | {
            kindKey:
              | "status.messaging.approvalCommand"
              | "status.messaging.approvalFileChange"
              | "status.messaging.approvalPermissions";
            titleKey: "status.messaging.approvalTitleTeammate";
            agent: nM;
          }
        | {
            kindKey:
              | "status.messaging.approvalCommand"
              | "status.messaging.approvalFileChange"
              | "status.messaging.approvalPermissions";
            titleKey: "status.messaging.approvalTitle";
            agent: nO;
          }
      >("o", {
        $0: this.#J,
        $0j: a.kind,
        $1m: o ?? null,
      }),
      j = be<bl | nO>("d", {
        $0: this.#J,
        $0l: a.requestId,
        $4: b.connectionId,
        $k: g,
        $2a: m,
        $3v: b,
        $13: f?.authorId ?? null,
        $00: f6(),
        $3g: f6(),
        $2K:
          c.titleKey === "status.messaging.approvalTitle"
            ? mR(c.titleKey)
            : mR(c.titleKey, {
                agent: c.agent,
              }),
        $0j: mR(c.kindKey),
        $3x: nA([a.command, a.cwd, a.reason].filter(Boolean).join("\n")),
      });
    if (!j) return;
    const k = this.#n.get(b.connectionId);
    if (k) yield* this.#a3(k, j);
  });
  readonly #a3 = mQ.fn("MessagingService.postApproval")(function* (this: nN, b: dn, a: bl) {
    bt(this.#J, "5", {
      $00: a.accept,
    });
    yield* b.adapter
      .post(a.target, {
        text: a.text,
        buttons: [
          {
            action: "accept",
            label: mR("status.messaging.approve"),
            token: a.accept,
            style: "primary",
          },
          {
            action: "decline",
            label: mR("status.messaging.deny"),
            token: a.decline,
            style: "danger",
          },
        ],
      })
      .pipe(
        a6,
        mQ.tap((b) =>
          mQ.sync(() => {
            bt(this.#J, "i", {
              $00: a.accept,
              $0k: b,
            });
          }),
        ),
        mQ.tapError(() => mQ.sync(() => this.#a2(a.connectionId))),
        mQ.ensuring(
          mQ.sync(() => {
            bt(this.#J, "9", {
              $00: a.accept,
            });
          }),
        ),
      );
  });
  readonly #a5 = mQ.fn("MessagingService.approvalResolved")(function* (this: nN, d: nM | nR) {
    const a = be<bl | nO>("8", {
      $0: this.#J,
      $0l: d,
    });
    if (!a) return;
    const b = this.#n.get(a.connectionId),
      c = a.messageId;
    if (!c || !b) return;
    yield* b.adapter
      .edit(a.target, c, {
        text: `${a.text}\n${mR("status.messaging.answeredOnHost")}`,
      })
      .pipe(a6);
  });
  readonly #aP = mQ.fn("MessagingService.action")(function* (this: nN, g: dn, a: nw.InboundAction) {
    const { adapter: c } = g,
      i = a.type === "stop" ? (this.#s.get(a.token) ?? null) : null,
      b = bq(this.#J, "j", {
        $3p: a.type,
        $4: g.record.connectionId,
        $3h: a.actorId,
        $s: a.token,
        $45: i,
      }),
      e = b[0];
    if (e === 0) return;
    if (e === 1) {
      yield* c
        .postPrivate(
          a.target,
          a.actorId,
          mR(oh, {
            user: c.mention(mT(b[3]) ? b[3] : ""),
          }),
          a.replyHandle,
        )
        .pipe(a6);
      return;
    }
    if (e === 2) {
      yield* this.#d.stop(mT(b[1]) ? b[1] : "", mT(b[2]) ? b[2] : "").pipe(a6);
      return;
    }
    if (e === 3) {
      yield* c
        .edit(a.target, a.platformMessageId, {
          text: mR(n5),
        })
        .pipe(mQ.catch(() => mQ.void));
      return;
    }
    if (e === 4) {
      const d = mT(b[3]) ? b[3] : null;
      yield* c
        .postPrivate(
          a.target,
          a.actorId,
          d
            ? mR(oh, {
                user: c.mention(d),
              })
            : mR("status.messaging.hostOnly"),
          a.replyHandle,
        )
        .pipe(a6);
      return;
    }
    if (e !== 5 || a.type !== "approval") return;
    const f = be<bl | nO>("4", {
      $0: this.#J,
      $s: a.token,
    });
    if (!f) return;
    const j = yield* mQ.result(
        this.#h
          .respondToApproval({
            requestId: f.requestId,
            decision: a.decision,
          })
          .pipe(a6),
      ),
      k = nm.isFailure(j)
        ? mR(n5)
        : mR(a.decision === "accept" ? "status.messaging.approvedBy" : "status.messaging.deniedBy", {
            user: c.mention(a.actorId),
          });
    bt(this.#J, "6", {
      $s: a.token,
    });
    yield* c
      .edit(f.target, f.messageId ?? a.platformMessageId, {
        text: `${f.text}\n${k}`,
      })
      .pipe(a6);
  }, mQ.uninterruptible);
  readonly #U = mQ.fn("MessagingService.serial")(function* (this: nN, a: nM, d: mQ.Effect<void, nP>) {
    const c = this.#w.get(a),
      b = nl.makeUnsafe<void>();
    this.#w.set(a, b);
    yield* mQ.forkIn(
      mQ
        .gen(
          {
            self: this,
          },
          function* () {
            if (c) yield* nl.await(c);
            yield* d.pipe(mQ.catch((a) => mQ.sync(() => this.#aB(a.cause))));
          },
        )
        .pipe(
          mQ.ensuring(
            mQ.sync(() => {
              nl.doneUnsafe(b, mQ.void);
              if (this.#w.get(a) === b) this.#w.delete(a);
            }),
          ),
        ),
      this.#N,
      {
        startImmediately: true,
        uninterruptible: true,
      },
    );
  });
  #aj(a: nU, c: nM): bL {
    const b = this.#d.store.connectionForWorkspace(a, c);
    if (b) return b;
    throw new Error(
      mR(
        gK<
          | "error.messaging.discordNotConnected"
          | "error.messaging.telegramNotConnected"
          | "error.messaging.whatsappNotConnected"
          | "error.messaging.notConnected"
        >("requireConnectionError", a),
      ),
    );
  }
  #aw(b: nU, c: nM): bL {
    const a = this.#aj(b, c);
    if (a.lastErrorCode === "removed") throw new Error(mR(n4));
    return a;
  }
  #aH(): {
    app: hm;
    ingress: n6;
  } {
    if (!this.#E || !this.#z) throw new Error(mR("error.messaging.telegramUnsupported"));
    return {
      app: this.#E,
      ingress: this.#z,
    };
  }
  #aC(): nv {
    if (!this.#B) throw new Error(mR("error.messaging.unsupported"));
    return this.#B;
  }
  #aD(): nq {
    if (!this.#C) throw new Error(mR("error.messaging.discordUnsupported"));
    return this.#C;
  }
  #aU(a: unknown): oA {
    return be<oA>("9", {
      $0: this.#J,
      $1n: a instanceof Error,
      $46: mU(a) && mT(a.code) ? a.code : null,
      $a: a instanceof Error ? a.message : "",
    });
  }
  #aJ(a: nw.IngressState, b: nw.IngressFailure | nO): od {
    return be<od>("0", {
      $0: this.#J,
      $h: a,
      $3i: b,
      $J: mR("error.messaging.telegramRelayUnavailable"),
      $B: mR("error.messaging.telegramServiceUnavailable"),
      $K: mR("error.messaging.telegramRelayCertificate"),
      $L: mR("error.messaging.telegramRelayUnreachable"),
    });
  }
  #aW(b: oB): oC {
    const a = b.cause;
    return be<oC>("e", {
      $0: this.#J,
      $T: a instanceof nw.WhatsAppRefusedError ? a.code : null,
      $1n: a instanceof Error,
      $a: a instanceof Error ? a.message : null,
      $1L: a instanceof nw.DiscordApiError ? a.code : null,
      $1o: a instanceof nw.TelegramCallError ? a.code : null,
      $0w: a instanceof nw.TelegramCallError ? a.message : null,
      $3j: a instanceof nr || a instanceof nw.DiscordApiError || a instanceof nw.TelegramCallError ? a.code : null,
      $1p: mR("error.messaging.whatsappNumberNotFound"),
    });
  }
  #aV(b: n3, d: nM, e: nM | nO, c: nR, a: oa): mQ.Effect<oD, oB> {
    if (
      cl(this.#J, "p", {
        $0x: Boolean(b.searchesHistory),
        $2Q: Boolean(a.query),
        $2s: Boolean(a.before),
      })
    )
      return b.recent(d, e, c, a);
    return b.recent(d, e, c).pipe(
      mQ.map((b) =>
        be<oD>("p", {
          $0: this.#J,
          $F: b.messages,
          $2B: b.note ?? null,
          $2A: c,
          $3y: a,
        }),
      ),
    );
  }
  #S(): void {
    try {
      const b = Date.now() - mV,
        e = this.#d.history.prune(new Date(b).toISOString());
      this.#G?.deleteSavedFiles(e);
      this.#G?.pruneFiles(b);
    } catch (a) {
      this.#aB(a);
    }
  }
  #aB(a: unknown, c = "A messaging action failed."): void {
    const b = mU(a) && mT(a.code) ? a.code : undefined;
    gJ.warn(c, {
      error: a instanceof Error ? a.name : "unknown",
      ...(b
        ? {
            code: b,
          }
        : {}),
    });
  }
}
function eQ(a: ed): ed {
  const r = mW,
    m = (a: nM | nZ) => (a === undefined ? undefined : r(a));
  return gK<ed>("redactEmbed", a, {
    title: m(a.title),
    description: m(a.description),
    url: m(a.url),
    authorName: a.author ? r(a.author.name) : null,
    authorUrl: a.author ? m(a.author.url) : null,
    authorIconUrl: a.author ? m(a.author.icon_url) : null,
    footerText: a.footer ? r(a.footer.text) : null,
    footerIconUrl: a.footer ? m(a.footer.icon_url) : null,
    thumbnailUrl: a.thumbnail ? m(a.thumbnail.url) : null,
    imageUrl: a.image ? m(a.image.url) : null,
    fields: a.fields?.map((f) => ({
      name: r(f.name),
      value: r(f.value),
    })),
  });
}
const bo = (a: od) =>
    mQ.flatMap(mS.messagingTelegramNotReadyNative(a), (a) =>
      mQ.fail(
        new MessagingOperationFailed({
          cause: new Error(a),
        }),
      ),
    ),
  f6 = (): nM => nx(16).toString("hex");
export class MessagingOperationFailed extends nD.TaggedError<nP>()("MessagingOperationFailed", {
  cause: nD.Defect(),
}) {}
const { io: b2, sync: a7, rewrap: a6 } = nt(MessagingOperationFailed),
  bw = (a: eP): mQ.Effect<never, nP> =>
    mQ.fail(
      new MessagingOperationFailed({
        cause: new Error(mR(a)),
      }),
    );
