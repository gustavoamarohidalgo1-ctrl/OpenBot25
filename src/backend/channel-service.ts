import { randomUUID } from "node:crypto";
import { realpathSync } from "node:fs";
import { basename, dirname, isAbsolute, join, normalize, sep } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import * as n0 from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { isFixedSourceText, matchingSourceKeys, sourceText } from "@openbot/i18n/source";
import { createOpenBotLogger } from "@openbot/logging";
import type { CauseCode } from "@openbot/telemetry";
import { Deferred, Effect, Exit, Fiber, Result, Schema, Scope } from "effect";
import { CHANNEL_LANGUAGE_RULE } from "./agent/openbot-personality";
import { setChannelFolderSource } from "./agent/workspace-sandbox";
import { type ChannelOperationError, channelFailure, channelResult, channelSync } from "./channel-effects";
import * as n1 from "./channel-history";
import type { ChannelImages } from "./channel-images";
import * as n2 from "./channel-management";
import { type ChannelMemoryStore, channelMemoryStore, deleteMemoryByText } from "./channel-memory-store";
import { CHANNEL_REPLY_ID_PREFIX, isReplyTask } from "./channel-replies";
import type { ChannelHandoffCommand, ChannelServiceCommand } from "./channel-service-types";
import { type ChannelAssignment, type ChannelContext, ChannelStore } from "./channel-store";
import type { DeliveryContext, MailboxStore } from "./mailbox-store";
import { type MessageDeleteAccess, MessageDeleteRefused } from "./message-delete";
import type { NativeRecord, Records } from "./native-protocol-types";

import { nativeDocument, requireNative } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { bridgeValue } from "./rust-backend";
import { rustRules } from "./rust-logic";

const ba = createOpenBotLogger("channel-service");
const rules = rustRules("coordinationRules");
type CE = ChannelOperationError;
type DR = DynamicRecord;
type NR<K extends keyof Records, P extends readonly unknown[] = []> = NativeRecord<K, P>;
type CC = ChannelAssignment;
function dv<T>(op: string, tr: DR): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `channelFlow.${op}`, ...tr }))));
}
function c<T>(op: string, ts: DR = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `channelLogic.${op}`, ...ts }))));
}
const a = channelSync;
const l = channelFailure;
const lq = channelResult;
const st = sourceText;
const ap = randomUUID;
function lr<T>(op: string, tt: DR): T {
  return dv<T>(`capture.${op}`, tt);
}
function bb<T>(op: string, tu: DR): T {
  return dv<T>(`service.${op}`, tu);
}
const dw = (aay: DR): string => bb<{ text: string }>("resultToolText", aay).text;
const y = <A>(yc: Effect.Effect<A, CE>) => yc.pipe(Effect.result, Effect.map(lq));
type WR =
  | { kind: "wait"; wait: n0.ChannelTaskWait | null }
  | { kind: "resource"; task: n0.ChannelTask; agentId: string };
type RH = Array<{ stale?: string; taskId?: string; resource?: string; agentId?: string }>;
type SV = { error: string | null };
type ST = { tasks: n0.ChannelTask[]; removed: n0.ChannelTask[] };
type AT = { error: string | null; tasks: n0.ChannelTask[]; interrupted: n0.ChannelTask[] };
type SU = {
  complete: boolean;
  turnId: string | null;
  assignment: CC;
  tasks: n0.ChannelTask[];
};
type RD = { channel: n0.Channel | null };
type RP = { prompt: string; tooLong: boolean; keys: [string, string][] };
type CR = {
  refusal: { reason: string; logReason: string } | null;
  taskLabel: string;
  instruction: string;
};
type CP =
  | { action: "apply"; state: "completed" | "interrupted" | "failed"; updatedTasks: n0.ChannelTask[] }
  | { action: "none" };
type HP = {
  refusal: { reason: string; logReason: string } | null;
  recipientAgentId: string;
  sourceMessageIds: string[];
  resources: string[];
  dependencies: string[];
};
type HL =
  | { kind: "refusal"; refusal: { reason: string; logReason: string } }
  | { kind: "limit"; tasks: n0.ChannelTask[]; interrupted: n0.ChannelTask[]; reason: string }
  | { kind: "accepted"; tasks: n0.ChannelTask[]; message: n0.ChannelMessage; taskId: string; instruction: string };
type TT = { affected: n0.ChannelTask[]; updated: n0.ChannelTask[] };
type SP = {
  continued: n0.ChannelTask[];
  resumed: n0.ChannelTask[];
  interrupted: n0.ChannelTask[];
  stopped: n0.ChannelTask[];
  continuedIds: string[];
  message: n0.ChannelMessage;
  newTasks: n0.ChannelTask[];
  updateTasks: n0.ChannelTask[];
};
type RC = {
  tasks: n0.ChannelTask[];
  messages: n0.ChannelMessage[];
  affected: n0.ChannelTask[];
};
type RA = { tasks: n0.ChannelTask[]; messages: n0.ChannelMessage[] };
type RCM = {
  update: { messages: n0.ChannelMessage[]; tasks?: n0.ChannelTask[]; assignments?: CC[] };
  wake: boolean;
};
type RPC = { tasks: n0.ChannelTask[]; messages: n0.ChannelMessage[]; messageId: string };
type HGP = { messages: n0.ChannelMessage[]; olderCursor: number | null };
type CTM = { tasks: n0.ChannelTask[]; message: n0.ChannelMessage };
type SC = {
  accepted: boolean;
  pendingOutcome: string | null;
  assignment: CC;
  tasks: n0.ChannelTask[];
};
type DF = { assignments: CC[]; tasks: n0.ChannelTask[] };
type AU = {
  assignments: CC[];
  tasks: n0.ChannelTask[];
  messages: n0.ChannelMessage[];
};
export interface ChannelHooks {
  agents(): n0.AgentSummary[];
  generate: n1.ChannelTextModel;
  schedule(adm: string): void;
  awaitDrain?(adn: string): Effect.Effect<void, CE> | undefined;
  interrupt(ado: string, agt: string, acy: string): Effect.Effect<void, CE>;
  settleUnconfirmedStart?(zs: string): Effect.Effect<void>;
  busy(adp: string, aaz: string): boolean;
  channelTurnLimit?(adq: string): number;
  usageLimited?(adr: string): boolean;
  retry?(ads: string): void;
  skipAtLimit?(aha: n0.ChannelTask): boolean;
  quietRoutineRequest?(rn: string): boolean;
  usageLimitBackup?(adt: string): boolean;
  failedOver?(adu: string): boolean;
  contextCharacters?(adv: string, acz: string): number;
  spareGeneration?(): boolean;
  reportsCompactions?(adw: string): boolean;
  provisionalAnswers?(adx: string): boolean;
  quietTurn?(agu: string): boolean;
  channelNote?(agv: string, aba: string): "result" | "pending" | "running" | null;
  loadedSnapshot?(ada: string): n0.ConversationSnapshot | undefined;
  forgetThread?(adb: string): Effect.Effect<void, CE>;
  steersWhenBusy?(ady: string): boolean;
  steer?(
    adz: string,
    adc: string,
    agw: string,
    abb: string,
    ahb: string,
  ): Effect.Effect<"accepted" | "rejected" | "uncertain", CE>;
  releaseQuestions?(aea: string, ade: string, agx: string): void;
  changed(abc: string, adf: number, yb?: boolean): void;
  queueHoldChanged?(): void;
  memberFoldersChanged?(adg: readonly string[]): void;
  memoriesChanged?(abd: string): void;
  personAgentLevel?(adh: string, aeb: string): n0.AgentAccessLevel;
  remotePerson?(adi: string): boolean;
  routines?: n2.ChannelRoutineToolPort;
  error(agz: unknown): void;
  routingFailed?(aec: { channelId: string; taskId: string; lead: n0.AgentSummary | undefined; error: unknown }): void;
}
class r extends Schema.TaggedError<r>()("ChannelRoutingError", {
  message: Schema.String,
}) {
  constructor(tv: string) {
    super({ message: tv });
  }
}
const gw = [
  Schema.Struct({
    agentIds: Schema.NonEmptyArray(Schema.NonEmptyString).check(Schema.isMaxLength(INPUT_LIMITS.hostAgents)),
  }),
  Schema.Struct({ taskId: Schema.NonEmptyString }),
  Schema.Struct({ idle: Schema.Literal(true) }),
] as const;
const de = Schema.toJsonSchemaDocument(Schema.Union(gw));
const ev = JSON.stringify({ ...de.schema, $defs: de.definitions });
const bg = "agent:";
const ia = (tw: n0.Channel): n0.Channel => c<n0.Channel>("withoutFolders", { channel: tw });
const df = (tx: string): string => c<string>("handoffAuthorId", { prefix: bg, agentId: tx });
export const channelHandoffSenderAgentId = (mx: n0.ChannelMessage): string | null =>
  c<string | null>("handoffSenderAgentId", { kind: mx.author.kind, id: mx.author.id });
export const channelHandoffSenderTaskId = (dy: n0.ChannelMessage): string | null =>
  c<string | null>("handoffSenderTaskId", {
    present: "senderTaskId" in dy && isString(dy.senderTaskId),
    value: "senderTaskId" in dy && isString(dy.senderTaskId) ? dy.senderTaskId : "",
  });
type ResourceHold = { agentId: string; resource: string; taskId?: string };
type FindHold = (ahc: n0.ChannelTask, ahd?: boolean) => ResourceHold | null;
const bv = new FinalizationRegistry<number>((ss) => {
  try {
    bridgeValue({ op: "channelServiceState.drop", instance: ss });
  } catch {
    return;
  }
});

type ChannelServiceStatePayload = {
  instance?: number;
  bucket?: string;
  key?: string;
  keys?: string[];
  value?: unknown;
  waiterId?: string;
  channelId?: string;
  deliveryId?: string;
  sessionId?: string;
};

function d<T>(op: string, tz: ChannelServiceStatePayload): T {
  const my = JSON.parse(JSON.stringify({ op, ...tz }));
  if (!isDynamicRecord(my)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(my)));
}

function cc(abq: ChannelService): number {
  const fz = bridgeValue({ op: "channelServiceState.create" });
  if (!isDynamicRecord(fz) || typeof fz.instance !== "number") throw new Error("Native operation is unavailable.");
  bv.register(abq, fz.instance);
  return fz.instance;
}

export class ChannelService {
  readonly #state = cc(this);
  readonly store: ChannelStore;
  readonly memories: ChannelMemoryStore;
  readonly #history: n1.ChannelHistory;
  #scope = Scope.makeUnsafe();
  readonly #pumps = new Map<string, Fiber.Fiber<void>>();
  readonly #commands = new Map<string, Deferred.Deferred<void>>();
  readonly #commandFibers = new Set<Fiber.Fiber<n0.Channel | void, CE | MessageDeleteRefused>>();
  readonly #interrupts = new Set<Fiber.Fiber<void>>();
  readonly #events = new Set<Fiber.Fiber<void>>();
  readonly #summaries = new Map<string, Fiber.Fiber<void>>();
  #stopped = false;
  readonly #assignmentTerminalWaiters = new Map<string, Set<() => void>>();
  constructor(
    ko: OpenBotDatabase,
    readonly mailbox: MailboxStore,
    readonly images: ChannelImages,
    readonly hooks: ChannelHooks,
  ) {
    this.store = new ChannelStore(ko, (su) => hooks.memberFoldersChanged?.(su));
    setChannelFolderSource((ua) => this.store.memberFolders(ua));
    this.memories = channelMemoryStore(ko);
    this.#history = new n1.ChannelHistory(this.store, hooks.generate, this.memories);
  }
  committed(ub: string, ls: string): boolean {
    return this.store.database.commandResult(`channels:${ub}:${ls}`) !== undefined;
  }
  readonly command = Effect.fn("ChannelService.command")(
    (
      dz: n0.ChannelCommand,
      abr: { id: string; name: string },
      lt: (aed: n0.ChannelCommand) => n0.ChannelCommand | null = (yd) => yd,
    ) => {
      const io = Effect.suspend(() => {
        const zt = lt(dz);
        return zt ? this.apply(zt, abr) : a(() => this.store.get(dz.channelId));
      });
      return dz.type === "stop" || dz.type === "archive" ? io : this.#serialize(dz.channelId, io);
    },
  );
  handoffTargets(fa = false): Array<NR<"ChannelServiceHandoffTargets">> {
    const abs = new Map(this.hooks.agents().map((uc) => [uc.id, uc.name] as const));
    const kp = this.store.archivedIds();
    const sv = this.store
      .ids()
      .filter((id) => kp.has(id) === fa)
      .map((id) => this.store.get(id));
    return c<Array<NR<"ChannelServiceHandoffTargets">>>("handoffTargets", {
      archivedOnly: fa,
      archivedIds: [...kp],
      channels: sv,
      agentNames: [...abs].map(([id, name]) => [id, name]),
    });
  }
  readonly handoff = Effect.fn("ChannelService.handoff")(function* (
    this: ChannelService,
    pz: NR<"ChannelServiceHandoffInput">,
  ) {
    const ud = c<ChannelHandoffCommand>("handoffCommand", { ...pz });
    const abt = this.agentActor(pz.senderAgentId);
    return yield* this.#serialize(
      pz.channelId,
      Effect.suspend(() => this.apply(ud, abt)),
    );
  });
  readonly postNote = Effect.fn("ChannelService.postNote")(function* (
    this: ChannelService,
    fh: { operationId: string; channelId: string; author: { id: string; name: string }; text: string },
  ) {
    let lu: "posted" | "missing" | "archived" = "posted";
    yield* this.#serialize(
      fh.channelId,
      a(() => {
        const ga = `note:${fh.author.id}:${fh.operationId}`;
        if (this.store.database.commandResult(`channels:${ga}`) !== undefined) return;
        if (!this.store.exists(fh.channelId)) {
          lu = "missing";
          return;
        }
        const gb = this.store.get(fh.channelId);
        if (gb.archived) {
          lu = "archived";
          return;
        }
        const ye = { kind: "coordinator" as const, ...fh.author };
        this.store.update(gb, { messages: [this.message(gb.id, null, ye, fh.text)] }, ga);
        this.publish(gb.id);
      }),
    );
    return lu;
  });
  readonly #serialize = Effect.fn("ChannelService.serialize")(
    <A extends n0.Channel | void, E extends CE | MessageDeleteRefused = CE>(dp: string, qa: Effect.Effect<A, E>) =>
      Effect.uninterruptibleMask((ue) =>
        Effect.gen({ self: this }, function* () {
          const uf = this.#commands.get(dp);
          const ug = yield* Deferred.make<void>();
          this.#commands.set(dp, ug);
          const aee = (uf ? Deferred.await(uf) : Effect.void).pipe(
            Effect.andThen(qa),
            Effect.ensuring(
              Effect.gen({ self: this }, function* () {
                if (this.#commands.get(dp) === ug) this.#commands.delete(dp);
                yield* Deferred.succeed(ug, undefined);
              }),
            ),
          );
          const lv = yield* Effect.forkIn(aee, this.#scope, { startImmediately: false, uninterruptible: false });
          this.#commandFibers.add(lv);
          lv.addObserver(() => this.#commandFibers.delete(lv));
          return yield* ue(Fiber.join(lv));
        }),
      ),
  );
  readonly setImage = Effect.fn("ChannelService.setImage")((dq: string, uh: n0.AvatarImageInput | null) =>
    this.#serialize(
      dq,
      Effect.gen({ self: this }, function* () {
        const ii = this.images;
        const mz = yield* a(() => this.store.get(dq));
        const kq = ii.resolve(mz);
        const ip = uh ? yield* ii.write(dq, uh) : null;
        const yf = yield* a(() => this.store.update({ ...mz, imageUrl: ip?.url ?? null })).pipe(
          Effect.tapError(() => (ip ? ii.remove(ip.path) : Effect.void)),
        );
        if (kq) yield* ii.remove(kq.path);
        this.publish(dq);
        return yf;
      }).pipe(Effect.uninterruptible),
    ),
  );
  readonly setFolders = Effect.fn("ChannelService.setFolders")((fi: string, na: readonly string[]) =>
    this.#serialize(
      fi,
      Effect.gen({ self: this }, function* () {
        const nb = yield* a(() => this.store.get(fi));
        const yg = yield* a(() => this.store.update(na.length ? { ...nb, folders: [...na] } : ia(nb)));
        this.publish(fi);
        return yg;
      }).pipe(Effect.uninterruptible),
    ),
  );
  readonly clearContext = Effect.fn("ChannelService.clearContext")(function* (
    this: ChannelService,
    v: string,
    person: { id: string; name: string },
    iq: {
      busy: (adj: ReadonlyArray<{ agentId: string; threadId: string }>) => boolean;
      end: (abu: readonly string[]) => Effect.Effect<void>;
    },
  ) {
    yield* this.#serialize(
      v,
      Effect.gen({ self: this }, function* () {
        const nc = yield* a(() => this.store.get(v));
        if (nc.archived) return yield* l(new Error(st("error.backend.channelArchived")));
        yield* this.#requireIdle(v, "error.backend.channelWaitBeforeNewConversation");
        const kr = yield* a(() => this.store.contexts(v));
        if (iq.busy(kr)) return yield* l(new Error(st("error.backend.channelWaitBeforeNewConversation")));
        const nd = kr.map((ui) => ui.threadId);
        const ro = (yield* a(() => this.store.messages(v, undefined, 1)))[0];
        if (!ro) return;
        if (n0.isContextResetMarker(ro.message)) {
          yield* a(() => {
            const ne = this.store.summary(v);
            if (ne.throughSequence < ro.sequence)
              this.store.saveSummary(v, {
                version: ne.version + 1,
                throughSequence: ro.sequence,
                text: "",
              });
          });
          return yield* iq.end(nd);
        }
        const id = `context-reset-${ap()}`;
        const yh = c<n0.ChannelMessage>("contextResetMarker", {
          id,
          channelId: v,
          person,
          text: st("status.agent.contextCleared"),
          createdAt: new Date().toISOString(),
        });
        yield* a(() => {
          this.store.update(nc, { messages: [yh] }, `context-reset:${v}:${id}`);
          const sw = this.store.message(v, id)?.sequence ?? 0;
          const uj = this.store.summary(v);
          this.store.saveSummary(v, { version: uj.version + 1, throughSequence: sw, text: "" });
        });
        yield* iq.end(nd);
      }).pipe(Effect.uninterruptible),
    );
    this.publish(v);
  });
  readonly deleteHistory = Effect.fn("ChannelService.deleteHistory")(function* (
    this: ChannelService,
    au: string,
    nf: {
      busy: (adk: ReadonlyArray<{ agentId: string; threadId: string }>) => boolean;
      forget: (adl: ReadonlyArray<{ agentId: string; threadId: string }>) => Effect.Effect<void, CE>;
    },
  ) {
    yield* this.#serialize(
      au,
      Effect.gen({ self: this }, function* () {
        if (this.#csSetHas("deletedChannels", au)) return yield* l(new Error(st("error.backend.channelNotFound")));
        const ng = yield* a(() => this.store.get(au));
        if (ng.archived) return yield* l(new Error(st("error.backend.channelArchived")));
        yield* this.#requireIdle(au, "error.backend.channelWaitBeforeDeleteHistory");
        const ks = yield* a(() => this.store.contexts(au));
        if (nf.busy(ks)) return yield* l(new Error(st("error.backend.channelWaitBeforeDeleteHistory")));
        yield* a(() => this.store.deleteHistory(ng));
        yield* this.mailbox.deleteChannelMessageCopies(au, "all").pipe(Effect.mapError(l));
        yield* nf.forget(ks);
      }).pipe(Effect.uninterruptible),
    );
    this.publish(au);
  });
  readonly compactTargets = Effect.fn("ChannelService.compactTargets")(function* (this: ChannelService, ir: string) {
    const uk = yield* a(() => this.store.get(ir));
    if (uk.archived) return yield* l(new Error(st("error.backend.channelArchived")));
    return yield* a(() => this.store.contexts(ir));
  });
  compactionBlocked(it: string): boolean {
    return (
      this.store.tasks(it).some((aef) => aef.state === "running") ||
      this.store
        .assignments(it)
        .some((ea) => ea.state === "running" || (ea.state === "starting" && this.#deliveryStarted(ea.deliveryId)))
    );
  }
  #deliveryStarted(hj: string | null): boolean {
    const rp = hj ? this.mailbox.getDelivery(hj)?.delivery.status : undefined;
    return rp === "starting" || rp === "running";
  }
  #requireIdle(
    qb: string,
    key: "error.backend.channelWaitBeforeNewConversation" | "error.backend.channelWaitBeforeDeleteHistory",
  ): Effect.Effect<void, CE> {
    return a(() => this.store.tasks(qb)).pipe(
      Effect.flatMap((abv) =>
        abv.some((ul) => ul.state === "queued" || ul.state === "running" || ul.state === "waiting")
          ? l(new Error(st(key)))
          : Effect.void,
      ),
    );
  }
  readonly agentSave = Effect.fn("ChannelService.agentSave")(
    (
      eb: { channelId: string; operationId: string; agentId: string; create: boolean },
      um: (agy: n0.Channel | null) => n0.ChannelDraft,
    ) =>
      this.#serialize(
        eb.channelId,
        Effect.gen({ self: this }, function* () {
          const lw = (yield* a(() => this.store.exists(eb.channelId)))
            ? yield* a(() => this.store.get(eb.channelId))
            : null;
          const un = this.agentActor(eb.agentId);
          const aeg =
            (yield* a(() => this.store.database.commandResult(`channels:${un.id}:${eb.operationId}`))) !== undefined;
          const draft: n0.ChannelDraft = aeg && lw ? lw : yield* a(() => um(lw));
          return yield* this.apply(
            {
              type: "save",
              operationId: eb.operationId,
              channelId: eb.channelId,
              draft,
              ...(eb.create ? {} : { update: true }),
            },
            un,
          );
        }),
      ),
  );
  agentActor(nh: string): { id: string; name: string } {
    return { id: df(nh), name: this.memberName(nh) };
  }
  readonly deleteChannel = Effect.fn("ChannelService.deleteChannel")((j: string) =>
    this.#serialize(
      j,
      Effect.gen({ self: this }, function* () {
        if (this.#csSetHas("deletedChannels", j)) return;
        const uo = yield* a(() => this.store.get(j));
        const zu = this.#pumps.get(j);
        this.#csSetAdd("deletedChannels", j);
        const ni = this.#summaries.get(j);
        if (ni) yield* Fiber.interrupt(ni);
        yield* Effect.gen({ self: this }, function* () {
          const up = yield* a(() => this.store.tasks(j));
          this.#csSetDeleteMany(
            "tryTasks",
            up.map((aeh) => aeh.id),
          );
          yield* this.interruptTasks(
            j,
            up.filter((aei) => !gx(aei)),
          );
          if (zu) yield* Fiber.await(zu);
          const kt = new Set(active(yield* a(() => this.store.assignments(j))).map((nj) => nj.agentId));
          yield* Effect.forEach(
            kt,
            (uq) => (this.hooks.awaitDrain?.(uq) ?? Effect.void).pipe(Effect.catch(() => Effect.void)),
            { concurrency: "unbounded", discard: true },
          );
          const qc = (yield* a(() => this.store.assignments(j))).find((cr) => {
            if (cr.state !== "starting" || cr.turnId || !cr.deliveryId) return false;
            return this.mailbox.getDelivery(cr.deliveryId)?.delivery.status === "starting";
          });
          if (qc) return yield* l(new Error(st("error.backend.channelUnconfirmedStart")));
          yield* this.interruptTasks(
            j,
            (yield* a(() => this.store.tasks(j))).filter((aej) => !gx(aej)),
          );
          const iu = yield* a(() => this.store.contextThreads(j));
          yield* this.mailbox.deleteChannelData(j, iu).pipe(Effect.mapError(l));
          for (const sx of iu) yield* this.hooks.forgetThread?.(sx) ?? Effect.void;
          yield* a(() => this.store.delete(j));
          yield* this.images.removeAll(j);
          this.#pumps.delete(j);
          this.#csSetDelete("wakeAgain", j);
          this.#csSetDelete("waitingForAgents", j);
          yield* this.#releaseHeldAgents(kt);
          this.hooks.changed(j, uo.revision + 1);
        }).pipe(Effect.ensuring(Effect.sync(() => this.#csSetDelete("deletedChannels", j))));
      }),
    ),
  );
  readonly deleteMessage = Effect.fn("ChannelService.deleteMessage")(
    (ec: n0.DeleteChannelMessageInput, access: MessageDeleteAccess) =>
      this.#serialize(
        ec.channelId,
        Effect.gen({ self: this }, function* () {
          if (this.#csSetHas("deletedChannels", ec.channelId))
            return yield* new MessageDeleteRefused({ reason: "not-found" });
          const ed = yield* a(() => this.store.message(ec.channelId, ec.messageId));
          if (!ed) return yield* new MessageDeleteRefused({ reason: "not-found" });
          if (c<boolean>("deleteMessageAccess", { message: ed, access }))
            return yield* new MessageDeleteRefused({ reason: "forbidden" });
          const tasks = yield* a(() => this.store.tasks(ec.channelId));
          if (c<boolean>("deleteMessageBusy", { message: ed, tasks }))
            return yield* new MessageDeleteRefused({ reason: "busy" });
          const ur = yield* a(() => this.store.get(ec.channelId));
          yield* a(() => this.store.deleteMessage(ur, ed));
          yield* this.mailbox.deleteChannelMessageCopy(ec.channelId, ed.id).pipe(Effect.mapError(l));
          this.publish(ec.channelId);
        }),
      ),
  );
  private readonly apply = Effect.fn("ChannelService.apply")(function* (
    this: ChannelService,
    f: ChannelServiceCommand,
    gy: { id: string; name: string },
    abw: n0.ChannelMessage[] = [],
  ): Effect.fn.Return<n0.Channel, CE> {
    const ab = `${gy.id}:${f.operationId}`;
    const us = yield* a(() => this.store.database.commandResult(`channels:${ab}`));
    if (us !== undefined) return yield* this.#finishCommitted(f.channelId);
    const abx = this.hooks.agents();
    if (f.type === "save") {
      const et = (yield* a(() => this.store.exists(f.channelId))) ? yield* a(() => this.store.get(f.channelId)) : null;
      const hk = c<SV>("saveValidation", {
        existing: et,
        update: Boolean(f.update),
        draft: f.draft,
        instructionsLimit: INPUT_LIMITS.agentDescription,
        knownAgents: abx,
      });
      if (hk.error)
        return yield* l(
          new Error(
            st(
              c<
                | "error.backend.channelNotFound"
                | "error.backend.channelInstructionsTooLong"
                | "error.backend.channelMemberUnavailable"
              >("saveValidationErrorKey", { error: hk.error }),
            ),
          ),
        );
      const ee = et ?? (yield* a(() => this.store.create(f.channelId, f.draft)));
      const hl = c<ST>("saveTasks", {
        tasks: yield* a(() => this.store.tasks(ee.id)),
        draft: f.draft,
        existingLeadAgentId: et?.leadAgentId ?? null,
        existingArchived: et?.archived === true,
        leadRequiredText: st("error.backend.channelLeadRequired"),
        assigneeRemovedText: st("error.backend.channelAssigneeRemoved"),
      });
      const yi = yield* a(() => this.store.update({ ...ee, ...f.draft }, { messages: abw, tasks: hl.tasks }, ab));
      this.publish(ee.id);
      yield* this.interruptTasks(ee.id, hl.removed);
      yield* this.wake(ee.id);
      return yi;
    }
    const k = yield* a(() => this.store.get(f.channelId));
    if (f.type === "read") {
      const yj = yield* a(() => this.store.markRead(k.id, gy.id, f.throughSequence, f.operationId));
      this.publish(k.id);
      return yj;
    }
    if (f.type === "archive" || f.type === "restore") {
      const gz = bb<AT>("archiveTasks", {
        mode: f.type,
        tasks: yield* a(() => this.store.tasks(k.id)),
        stoppedText: st("error.backend.channelTaskStopped"),
      });
      if (gz.error) return yield* l(new Error(st("error.backend.channelArchiveRunning")));
      const yk = yield* a(() => this.store.update({ ...k, archived: f.type === "archive" }, { tasks: gz.tasks }, ab));
      this.publish(k.id);
      yield* this.interruptTasks(k.id, gz.interrupted);
      return yk;
    }
    if (k.archived) return yield* l(new Error(st("error.backend.channelArchived")));
    if (f.type === "send") {
      const cs = f.recipientAgentId;
      if (cs) yield* a(() => this.requireMember(k, cs));
      const id = ap();
      const af = f.attachmentDraftIds.length
        ? yield* this.mailbox
            .commitChannelAttachments({
              channelId: k.id,
              messageId: id,
              text: f.text,
              draftIds: f.attachmentDraftIds,
              assertOpen: () => {
                if (this.store.get(k.id).archived) throw new Error(st("error.backend.channelArchived"));
              },
            })
            .pipe(Effect.mapError(l))
        : null;
      const yl = yield* Effect.gen({ self: this }, function* () {
        const aj = af ? yield* a(() => this.store.get(k.id)) : k;
        if (aj.archived) return yield* l(new Error(st("error.backend.channelArchived")));
        const text = af?.text ?? f.text;
        const ct = f.replyToMessageId;
        const ef = ct ? ((yield* a(() => this.store.message(aj.id, ct))) ?? undefined) : undefined;
        if (f.replyToMessageId && !ef) return yield* l(new Error(st("error.backend.channelReferenceUnavailable")));
        const allTasks = yield* a(() => this.store.tasks(aj.id));
        const ha = this.eligibleMembers(aj);
        const eg = this.#recipients(ha, text, f.recipientAgentId);
        const bz = c<{
          runningRequest: string | null;
          runningOwner: string | null;
          sourceIds: string[];
        }>("sendRunningRequest", { allTasks });
        const dx = bz.runningRequest;
        const dr = dx ? yield* a(() => this.store.message(aj.id, dx)) : null;
        const ds = c<{ ownRequest: boolean; running: string | null; addressed: boolean }>("sendAddressPlan", {
          runningRequest: bz.runningRequest,
          runningRequestMessage: dr,
          actor: gy,
          recipients: eg,
          channel: aj,
          eligible: ha,
          runningOwner: bz.runningOwner,
        });
        const ib =
          !ef && !af && ds.addressed && ds.running !== null && this.hooks.steersWhenBusy?.(ds.running) === true;
        const ic = yield* a(() => this.store.messagesById(aj.id, bz.sourceIds));
        const gc = c<SP>("sendPlan", {
          channelId: aj.id,
          allTasks,
          sourceMessages: ic,
          text,
          recipients: eg,
          referenced: ef ?? null,
          committed: Boolean(af),
          actor: gy,
          eligible: ha,
          steersWhenBusy: ib,
          requestMessageId: id,
          newTaskId: ap(),
          otherTaskIds: eg.slice(1).map(() => ap()),
          createdAt: new Date().toISOString(),
          replyToMessageId: f.replyToMessageId,
          attachments: af ? af.attachments : null,
        });
        const fj = yield* a(() => this.store.messagesMentioning(aj.id, 0, gc.continuedIds));
        const gd = c<n0.ChannelMessage[]>("continuedMessageUpdates", {
          messages: fj,
          continuedIds: gc.continuedIds,
        });
        const result = yield* a(() =>
          this.store.update(
            aj,
            {
              messages: [...gd, gc.message],
              tasks: gc.updateTasks,
            },
            ab,
          ),
        );
        return {
          current: aj,
          continued: gc.continued,
          resumed: gc.resumed,
          interrupted: gc.interrupted,
          message: gc.message,
          result,
          tasks: gc.newTasks,
        };
      }).pipe(
        Effect.onExit((aek) =>
          af
            ? Exit.isSuccess(aek)
              ? af.accept
              : af.revert.pipe(Effect.catch((ut) => Effect.sync(() => this.hooks.error(ut.cause))))
            : Effect.void,
        ),
      );
      const { current: aq, continued, resumed, interrupted: lx, message: uu, result, tasks } = yl;
      this.#csSetAddMany(
        "tryTasks",
        tasks.map((ael) => ael.id),
      );
      if (aq.leadAgentId && tasks.some((aem) => !aem.ownerAgentId)) this.hooks.retry?.(aq.leadAgentId);
      this.publish(aq.id);
      const iv = new Set(c<string[]>("queuedFor", { tasks, continued }));
      const cu = this.hooks.releaseQuestions;
      if (iv.size && cu)
        yield* Effect.gen({ self: this }, function* () {
          const uv = (yield* a(() => this.store.assignments(aq.id))).filter(
            (zv) => zv.state === "running" && iv.has(zv.agentId),
          );
          for (const { agentId: nk, turnId: rq, requestMessageId: cv } of uv) {
            if (!rq || !cv) continue;
            const nl = yield* a(() => this.store.message(aq.id, cv));
            if (nl?.author.kind !== "member" || nl.author.id !== gy.id) continue;
            const { threadId: sy } = yield* a(() => this.store.context(aq.id, nk));
            yield* a(() => cu(nk, sy, rq));
          }
        }).pipe(Effect.catch((uw) => Effect.sync(() => this.hooks.error(uw.cause))));
      yield* this.interruptTasks(aq.id, lx);
      yield* Effect.forEach(
        c<{ item: n0.ChannelTask; stopped: boolean }[]>("resumePlan", { resumed, continued }),
        ({ item, stopped: ux }) =>
          Effect.gen({ self: this }, function* () {
            const uy = ux
              ? false
              : yield* this.#steerEffect(aq.id, item, uu).pipe(
                  Effect.catch((uz) =>
                    Effect.sync(() => {
                      this.hooks.error(uz.cause);
                      return false;
                    }),
                  ),
                );
            if (!uy) yield* this.interruptTasks(aq.id, [item], { staleOnly: true });
          }),
        { concurrency: "unbounded", discard: true },
      );
      yield* this.wake(aq.id);
      return result;
    }
    if (f.type === "request") {
      const bc = f.recipientAgentId;
      if (bc) yield* a(() => this.requireMember(k, bc));
      const hm = this.#recipients(this.eligibleMembers(k), f.text, bc);
      const ku = c<CTM>("commandTasksMessage", {
        channelId: k.id,
        id: f.requestMessageId,
        text: f.text,
        recipients: hm,
        actor: { id: `routine:${f.origin.routineId}`, name: f.origin.routineName },
        newTaskId: ap(),
        otherTaskIds: hm.slice(1).map(() => ap()),
        createdAt: new Date().toISOString(),
        attachments: null,
        senderTaskId: null,
      });
      const ym = yield* a(() => this.store.update(k, { messages: [ku.message], tasks: ku.tasks }, ab));
      this.publish(k.id);
      yield* this.wake(k.id);
      return ym;
    }
    if (f.type === "handoff") return yield* this.#applyHandoff(k, f, gy, ab);
    const qd = yield* a(() => this.store.tasks(k.id));
    const cb = rules<TaskCommand>("taskCommand", {
      type: f.type,
      taskId: f.taskId,
      recipientAgentId: f.recipientAgentId,
      tasks: qd.map(({ id, parentTaskId, rootTaskId, state }: n0.ChannelTask) => ({
        id,
        parentTaskId,
        rootTaskId,
        state,
      })),
    });
    if (cb.refusal !== null) return yield* l(new Error(st(TASK_REFUSALS[cb.refusal])));
    if (cb.action === "cancel") {
      const iw = cb.family.flatMap((aen) => qd[aen] ?? []);
      const yn = yield* this.#cancelTasks(k, iw, ab);
      yield* this.#settleUnconfirmedStarts(k.id, iw);
      return yn;
    }
    const ge = cb.action === "reassign" ? f.recipientAgentId : null;
    if (ge !== null) yield* a(() => this.requireMember(k, ge));
    const hn = dv<TT>("taskTransition", {
      mode: f.type,
      tasks: qd,
      selectedId: f.taskId,
      recipientAgentId: ge,
      stoppedText: st("error.backend.channelTaskStopped"),
    });
    const kv = hn.affected;
    const yo = yield* a(() => this.store.update(k, { tasks: hn.updated }, ab));
    this.publish(k.id);
    yield* this.interruptTasks(k.id, kv);
    if (f.type !== "stop") yield* this.#settleUnconfirmedStarts(k.id, kv);
    yield* this.wake(k.id);
    return yo;
  }).bind(this);
  #settleUnconfirmedStarts(qe: string, aby: readonly n0.ChannelTask[]): Effect.Effect<void, CE> {
    const rr = this.hooks.settleUnconfirmedStart;
    if (!rr) return Effect.void;
    return a(() => this.store.assignments(qe)).pipe(
      Effect.flatMap((lz) =>
        Effect.forEach(
          rules<string[]>("unconfirmedStarts", {
            taskIds: aby.map((aeo) => aeo.id),
            assignments: lz.map(({ deliveryId, turnId, state, taskId }: CC) => ({
              deliveryId,
              turnId,
              state,
              taskId,
            })),
          }),
          (nm) => rr(nm),
          { discard: true },
        ),
      ),
    );
  }
  readonly #applyHandoff = Effect.fn("ChannelService.applyHandoff")(function* (
    this: ChannelService,
    bd: n0.Channel,
    ar: ChannelHandoffCommand,
    actor: { id: string; name: string },
    ma: string,
  ) {
    for (const va of ar.recipientAgentIds) yield* a(() => this.requireMember(bd, va));
    if (
      !ar.recipientAgentIds.length &&
      !bd.leadAgentId &&
      !this.#recipients(this.eligibleMembers(bd), ar.text, null).length
    )
      return yield* l(new Error(st("error.backend.channelLeadRequired")));
    const id = ap();
    const av = ar.sourcePaths.length
      ? yield* this.mailbox
          .commitChannelAttachments({
            channelId: bd.id,
            messageId: id,
            text: ar.text,
            draftIds: [],
            sourcePaths: ar.sourcePaths,
            sender: { kind: "agent", agentId: ar.senderAgentId },
            assertOpen: () => {
              if (this.store.get(bd.id).archived) throw new Error(st("error.backend.channelArchived"));
            },
          })
          .pipe(Effect.mapError(l))
      : null;
    const yp = yield* Effect.gen({ self: this }, function* () {
      const gf = av ? yield* a(() => this.store.get(bd.id)) : bd;
      if (gf.archived) return yield* l(new Error(st("error.backend.channelArchived")));
      const text = av?.text ?? ar.text;
      const ho = [...new Set([...ar.recipientAgentIds, ...this.#recipients(this.eligibleMembers(gf), text, null)])];
      const kw = c<CTM>("commandTasksMessage", {
        channelId: gf.id,
        id,
        text,
        recipients: ho,
        actor,
        newTaskId: ap(),
        otherTaskIds: ho.slice(1).map(() => ap()),
        createdAt: new Date().toISOString(),
        attachments: av ? av.attachments : null,
        senderTaskId: ar.senderTaskId ?? null,
      });
      return yield* a(() => this.store.update(gf, { messages: [kw.message], tasks: kw.tasks }, ma));
    }).pipe(
      Effect.onExit((aep) =>
        av
          ? Exit.isSuccess(aep)
            ? av.accept
            : av.revert.pipe(Effect.catch((vb) => Effect.sync(() => this.hooks.error(vb.cause))))
          : Effect.void,
      ),
    );
    this.publish(bd.id);
    yield* this.wake(bd.id);
    return yp;
  });
  #scheduling() {
    const ids = this.store.ids();
    const vc = new Map(ids.flatMap((id) => this.store.tasks(id)).map((zw) => [zw.id, zw]));
    const kx = [...vc.values()];
    const gg = ids
      .flatMap((id) => this.store.assignmentsInStates(id, h))
      .map(({ taskId, channelId, agentId, resources }) => ({ taskId, channelId, agentId, resources }));
    const nn = (task: n0.ChannelTask, vd: string) =>
      c<boolean>("workBlocked", {
        task,
        tasks: kx,
        assignments: gg,
        owner: vd,
        parallelLimit: n0.CHANNEL_PARALLEL_LIMIT,
        turnLimit: this.#channelTurnLimit(vd),
      });
    const ve = (id: string) => {
      const ix = vc.get(id);
      const fk = ix?.ownerAgentId;
      if (!ix || !fk || ix.state !== "queued" || this.#csSetHas("deletedChannels", ix.channelId) || nn(ix, fk)) return;
      if (this.hooks.busy(fk, ix.channelId) || this.hooks.usageLimited?.(fk)) return;
      const no = this.store.get(ix.channelId);
      if (
        !no.archived &&
        no.members.some((yq) => yq.agentId === fk) &&
        this.hooks.agents().some((abz) => abz.id === fk)
      )
        return fk;
    };
    const hold: FindHold = (zx, page = false) => {
      const aca = c<RH>("resourceHolds", {
        taskId: zx.id,
        resources: zx.resources,
        assignments: gg,
        queueIds: this.#csSetValues("queuePlaces"),
        tasks: kx,
        page,
        sep,
      });
      for (const { stale: vf, taskId, resource, agentId } of aca) {
        if (isString(vf)) this.#csSetDelete("queuePlaces", vf);
        else if (isString(resource)) {
          if (isString(agentId)) return { agentId, resource };
          if (isString(taskId)) {
            const vg = ve(taskId);
            if (vg) return { agentId: vg, resource, taskId };
          }
        }
      }
      return null;
    };
    return { blocked: nn, ready: ve, hold };
  }
  #channelTurnLimit(vh: string): number {
    return this.hooks.channelTurnLimit?.(vh) ?? 1;
  }
  #wakeHeldBehind(): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      const gh = d<[string, string[]][]>("channelServiceState.heldBehindEntries", {
        instance: this.#state,
      });
      if (!gh.length) return;
      const { ready } = yield* a(() => this.#scheduling());
      for (const [waiterId, np] of gh) {
        if (yield* a(() => ready(waiterId))) continue;
        d<boolean>("channelServiceState.heldBehindDelete", { instance: this.#state, waiterId });
        for (const qf of np) yield* this.wake(qf);
      }
    });
  }
  #releaseHeldAgents(sz: Iterable<string>): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      yield* this.wake();
      for (const vi of new Set(sz)) this.hooks.schedule(vi);
    });
  }
  readonly wake = Effect.fn("ChannelService.wake")(
    (iy?: string): Effect.Effect<void, CE> =>
      Effect.gen({ self: this }, function* () {
        if (this.#stopped) return;
        const ta = yield* a(() => this.store.archivedIds());
        for (const id of yield* a(() => this.store.ids())) {
          if (this.#csSetHas("deletedChannels", id)) continue;
          if (ta.has(id) || (iy && iy !== id)) continue;
          if (this.#pumps.has(id)) {
            this.#csSetAdd("wakeAgain", id);
            continue;
          }
          const aeq = this.pump(id).pipe(
            Effect.catch((vj) => Effect.sync(() => this.hooks.error(vj.cause))),
            Effect.ensuring(
              Effect.gen({ self: this }, function* () {
                this.#pumps.delete(id);
                yield* this.#wakeHeldBehind().pipe(Effect.catch((vk) => Effect.sync(() => this.hooks.error(vk.cause))));
                if (this.#csSetDelete("wakeAgain", id))
                  yield* this.wake(id).pipe(Effect.catch((vl) => Effect.sync(() => this.hooks.error(vl.cause))));
              }),
            ),
          );
          const acb = yield* Effect.forkIn(aeq, this.#scope, { startImmediately: false });
          this.#pumps.set(id, acb);
        }
      }),
  );
  private routingState(fl: string): string {
    return c<string>("routingState", {
      channel: this.store.get(fl),
      tasks: this.store.tasks(fl),
      assignments: this.store.assignments(fl).filter(g),
    });
  }
  #recipients(tb: readonly string[], text: string, gi: string | null | undefined): string[] {
    return c<string[]>("recipients", {
      eligible: [...tb],
      text,
      recipientAgentId: gi ?? null,
      agents: this.hooks.agents(),
    });
  }
  private eligibleMembers(vm: n0.Channel): string[] {
    return c<string[]>("eligibleMembers", { channel: vm, agents: this.hooks.agents() });
  }
  #peers(tasks: readonly n0.ChannelTask[], task: n0.ChannelTask): string[] {
    return c<string[]>("peers", { tasks, task, agents: this.hooks.agents() });
  }
  private memberName(nq: string): string {
    return this.hooks.agents().find((acc) => acc.id === nq)?.name ?? nq;
  }
  #dispatchOrder(iz: string, qg: readonly n0.ChannelTask[]): readonly n0.ChannelTask[] {
    const vn = this.store
      .assignments(iz)
      .filter(g)
      .map((nr) => nr.taskId);
    const tc = qg.map((aer) => this.store.message(iz, aer.requestMessageId));
    const acd = c<number[]>("dispatchOrderFromTasks", { tasks: qg, requests: tc, running: vn });
    return acd.map((ace) => qg[ace]).filter((aes) => aes !== undefined);
  }
  private readonly pump = Effect.fn("ChannelService.pump")(function* (
    this: ChannelService,
    b: string,
  ): Effect.fn.Return<void, CE> {
    const yr = yield* a(() => this.store.tasks(b));
    for (const qh of yield* a(() => this.#dispatchOrder(b, yr))) {
      const cd = yield* a(() => this.store.task(b, qh.id));
      if (cd?.state !== "queued") continue;
      let s = yield* a(() => this.store.get(b));
      let q = cd;
      const aet = yield* a(() => this.store.task(b, q.rootTaskId));
      const vo = c<{ action: "return" | "continue" | "assign" | "proceed"; task?: n0.ChannelTask }>("pumpCandidate", {
        stopped: this.#stopped,
        deleted: this.#csSetHas("deletedChannels", b),
        candidateTask: cd,
        channel: s,
        root: aet ?? null,
        eligible: this.eligibleMembers(s),
      });
      if (vo.action === "return") return;
      if (vo.action === "continue") continue;
      if (vo.action === "assign" && vo.task) {
        q = vo.task;
        yield* a(() => this.store.update(s, { tasks: [q] }));
        s = yield* a(() => this.store.get(b));
      }
      if (!q.ownerAgentId) {
        const ky = this.routingState(b);
        const rs = this.hooks.agents();
        const w = rs.find((acf) => acf.id === s.leadAgentId);
        if (w && (this.hooks.usageLimited?.(w.id) || this.hooks.failedOver?.(w.id))) {
          yield* a(() => this.#heldByLimit(b, q, w.id));
          continue;
        }
        try {
          if (!w) throw new r(st("error.backend.channelLeadRequired"));
          const ns = yield* y(a(() => this.store.summary(b)));
          const reset = yield* y(a(() => this.store.contextResetSequence(b)));
          const eh = rs.filter((acg) => s.members.some((ys) => ys.agentId === acg.id));
          const ie = yield* y(a(() => this.store.messages(b, undefined, 6)));
          const fb = yield* y(a(() => this.store.tasks(b)));
          const rt = bb<RP>("routingPrompt", {
            routingDescription: ev,
            channel: s,
            lead: w,
            agents: eh,
            task: q,
            summaryText: ns.text,
            reset,
            summaryThroughSequence: ns.throughSequence,
            recentMessages: ie,
            channelTasks: fb,
            maxPromptCharacters: 120_000,
          });
          if (rt.tooLong) throw new r(st("error.backend.channelRoutingTooLong"));
          const ce = yield* Effect.result(
            this.hooks
              .generate(
                w,
                rt.prompt,
                eh.filter((ach) => ach.id !== w.id),
              )
              .pipe(Effect.mapError(l)),
          );
          const kz = Result.isFailure(ce) && hb(ce.failure.cause);
          const la = Result.isFailure(ce) && hc(ce.failure.cause);
          const td = kz || la ? "" : lq(ce);
          if (this.#csSetHas("deletedChannels", b)) return;
          if (this.routingState(b) !== ky) {
            this.#csSetAdd("wakeAgain", b);
            continue;
          }
          s = yield* y(a(() => this.store.get(b)));
          const te = this.eligibleMembers(s);
          const ew = q.rootTaskId === q.id ? yield* y(a(() => this.store.message(b, q.requestMessageId))) : null;
          const cf = c<{
            kind: "continue" | "completeIdle" | "refusal" | "assign";
            warning: "timedOut" | "usedTool" | "unreadable" | null;
            reason: string | null;
            characters: number;
            fields: string[];
            existing?: n0.ChannelTask;
            ownerAgentId?: string;
            memberRequired?: string;
            selection?: {
              owner: string;
              others: string[];
              leadFallback: boolean;
              pickedLength: number;
              memberRequired: null;
            };
          }>("routingTurnPlan", {
            response: td,
            timedOut: kz,
            usedTool: la,
            leadId: w.id,
            channel: s,
            task: q,
            tasks: fb,
            agents: this.hooks.agents(),
            eligible: te,
            rootRequestMessage: ew,
          });
          if (cf.warning === "timedOut")
            ba.warn("A routing turn did not answer in time, so the lead takes the request.", {
              channelId: b,
              provider: w.provider,
              model: w.model,
            });
          else if (cf.warning === "usedTool")
            ba.warn("A routing turn tried to use a tool, so the lead takes the request.", {
              channelId: b,
              provider: w.provider,
              model: w.model,
            });
          else if (cf.warning === "unreadable")
            ba.warn("A routing answer was unreadable, so the lead takes the request.", {
              channelId: b,
              provider: w.provider,
              model: w.model,
              reason: cf.reason,
              characters: cf.characters,
              fields: cf.fields,
            });
          if (cf.kind === "continue" && cf.existing && cf.ownerAgentId) {
            const dc = cf.ownerAgentId;
            yield* a(() => this.requireMember(s, dc));
            const yt = yield* y(a(() => this.store.message(b, q.requestMessageId)));
            const fm = dv<RC>("routingContinue", {
              channelId: b,
              existing: cf.existing,
              task: q,
              tasks: yield* y(a(() => this.store.tasks(b))),
              source: yt ?? null,
              lead: { id: w.id, name: w.name },
              ownerAgentId: dc,
              targetName: this.memberName(dc),
              messageId: ap(),
              createdAt: new Date().toISOString(),
            });
            yield* y(a(() => this.store.update(s, { tasks: fm.tasks, messages: fm.messages })));
            this.publish(b);
            yield* y(this.interruptTasks(b, fm.affected));
            this.#csSetAdd("wakeAgain", b);
            continue;
          }
          if (cf.kind === "completeIdle") {
            yield* y(a(() => this.store.update(s, { tasks: [{ ...q, state: "completed" }] })));
            this.publish(b);
            continue;
          }
          if (cf.kind === "refusal") {
            if (cf.memberRequired === "member") throw new Error(st("error.backend.channelMemberRequired"));
            throw new r(st("error.backend.channelTaskMemberRequired"));
          }
          const ak = cf.selection;
          if (!ak) throw new r(st("error.backend.channelTaskMemberRequired"));
          if (ak.leadFallback)
            ba.warn("A routing answer named no member who can take work, so the lead takes the request.", {
              channelId: b,
              provider: w.provider,
              model: w.model,
              named: ak.pickedLength,
            });
          const ei = ak.others.map(() => ap());
          const nt = [...ak.others.map(() => ap()), ap()];
          const hd = c<RA>("routingAssign", {
            channelId: b,
            task: q,
            owner: ak.owner,
            otherAgentIds: ak.others,
            siblingIds: ei,
            messageIds: nt,
            lead: { id: w.id, name: w.name },
            agents: this.hooks.agents(),
            createdAt: new Date().toISOString(),
          });
          q = hd.tasks[0] ?? { ...q, ownerAgentId: ak.owner };
          yield* y(a(() => this.store.update(s, { tasks: hd.tasks, messages: hd.messages })));
          if (this.#csSetHas("tryTasks", q.id)) this.#csSetAddMany("tryTasks", ei);
          this.publish(b);
          if (ei.length) this.#csSetAdd("wakeAgain", b);
          s = yield* y(a(() => this.store.get(b)));
        } catch (ja) {
          const fc = ja instanceof r;
          const dg = w && this.hooks.agents().find((aci) => aci.id === w.id);
          const jb = c<{ action: "wake" | "held" | "reroute" | "pause" }>("routingFailureDecision", {
            routingChanged: this.routingState(b) !== ky,
            errorIsRouting: fc,
            leadPresent: w !== undefined,
            usageLimited: w ? this.hooks.usageLimited?.(w.id) === true : false,
            failedOver: w ? this.hooks.failedOver?.(w.id) === true : false,
            leadNowPresent: dg !== undefined,
            modelMoved: w && dg ? !n0.sameAgentModelChoice(w, dg) : false,
          });
          if (jb.action === "wake") {
            this.#csSetAdd("wakeAgain", b);
            continue;
          }
          if (jb.action === "held" && w) {
            yield* a(() => this.#heldByLimit(b, q, w.id));
            continue;
          }
          if (jb.action === "reroute" && dg) {
            ba.info("The lead moved to another model during a routing turn, so the request is routed again.", {
              channelId: b,
              provider: dg.provider,
              model: dg.model,
            });
            this.#csSetAdd("wakeAgain", b);
            continue;
          }
          s = yield* a(() => this.store.get(b));
          const vp = fc ? ja.message : ex(ja);
          this.hooks.routingFailed?.({ channelId: b, taskId: q.id, lead: w, error: ja });
          if (vp === null) this.hooks.error(ja);
          this.#csSetDelete("tryTasks", q.id);
          const yu = c<{ tasks: n0.ChannelTask[]; messages: n0.ChannelMessage[] }>("routingPausedUpdate", {
            channelId: b,
            task: q,
            detail: vp ?? st("error.backend.channelRoutingFailed"),
            messageId: ap(),
            createdAt: new Date().toISOString(),
          });
          yield* a(() => this.store.update(s, yu));
          this.publish(b);
          continue;
        }
      }
      const jc = q.ownerAgentId;
      if (jc && this.#csSetDelete("tryTasks", q.id)) this.hooks.retry?.(jc);
      if (jc && this.hooks.usageLimited?.(jc)) {
        yield* a(() => this.#heldByLimit(b, q, jc));
        continue;
      }
      if (!q.ownerAgentId) continue;
      if (this.hooks.busy(q.ownerAgentId, b)) {
        this.#csSetAdd("waitingForAgents", b);
        continue;
      }
      if (
        !c<boolean>("assigneeAvailable", {
          channel: s,
          agentId: q.ownerAgentId,
          agents: this.hooks.agents(),
        })
      ) {
        yield* a(() =>
          this.store.update(s, {
            tasks: [{ ...q, state: "paused", error: st("error.backend.channelAssigneeReassign") }],
          }),
        );
        this.publish(b);
        continue;
      }
      const { blocked: vq, hold } = yield* a(() => this.#scheduling());
      if (vq(q, q.ownerAgentId)) continue;
      const mb = yield* a(() => hold(q));
      if (mb) {
        this.#csSetAdd("queuePlaces", q.id);
        if (mb.taskId !== undefined) {
          d<null>("channelServiceState.heldBehindAdd", {
            instance: this.#state,
            waiterId: mb.taskId,
            channelId: b,
          });
        }
        continue;
      }
      this.#csSetDelete("queuePlaces", q.id);
      const n = dv<CC>("newAssignment", { id: ap(), channelId: b, task: q });
      yield* a(() => this.store.update(s, { assignments: [n] }));
      const cg = yield* a(() => this.store.message(b, q.requestMessageId));
      const he = q.sourceMessageIds[0];
      const yv = !he || he === q.requestMessageId ? cg : yield* a(() => this.store.message(b, he));
      const vr = c<{ ownsRequest: boolean; committing: boolean; answersRequest: boolean }>("assignmentDeliveryFlags", {
        task: q,
        request: cg,
      });
      const cw = vr.committing;
      try {
        const mc =
          vr.answersRequest && !cw ? lq(yield* Effect.result(this.#requestAttachmentPaths(cg ?? undefined))) : [];
        const vs = lq(
          yield* Effect.result(
            this.mailbox
              .enqueue({
                sender: { kind: "user" },
                recipientAgentIds: [n.agentId],
                text: n1.assignmentText(q, cg, yv),
                draftIds: q.attachmentDraftIds,
                sourcePaths: mc,
                channelId: b,
                idempotencyKey: `channel-assignment:${n.id}`,
              })
              .pipe(Effect.mapError(l)),
          ),
        );
        if (this.#csSetHas("deletedChannels", b)) return;
        const bh = vs.deliveries[0];
        if (!bh) throw new Error(st("error.backend.channelDeliveryNotCreated"));
        n.deliveryId = bh.id;
        const ch = this.mailbox.queuedDeliveryIds(n.agentId);
        if (ch[0] !== bh.id)
          lq(
            yield* Effect.result(
              this.mailbox
                .reorderQueue(n.agentId, c<string[]>("reorderQueueIds", { deliveryId: bh.id, queuedDeliveryIds: ch }))
                .pipe(Effect.mapError(l)),
            ),
          );
        if (this.#csSetHas("deletedChannels", b)) return;
        const ij = lq(yield* Effect.result(a(() => this.store.tasks(b)))).find((aeu) => aeu.id === q.id);
        const tf =
          ij !== undefined &&
          c<boolean>("assignmentLatestOk", {
            task: q,
            latest: ij,
            archived: lq(yield* Effect.result(a(() => this.store.get(b)))).archived,
          });
        if (!tf) {
          lq(yield* Effect.result(this.mailbox.cancel(n.agentId, bh.id).pipe(Effect.mapError(l))));
          const vt = this.mailbox.getDelivery(bh.id);
          const md = c<AU>("assignmentInterruptedPlan", {
            assignment: n,
            latest: ij ?? null,
            request: cg ?? null,
            context: vt ?? null,
            committing: cw,
          });
          yield* y(a(() => this.store.update(this.store.get(b), md)));
          this.#csSetAdd("wakeAgain", b);
          yield* this.#releaseHeldAgents([n.agentId]);
          continue;
        }
        const vu = this.mailbox.getDelivery(bh.id);
        const vv = c<AU>("assignmentUpdatedPlan", {
          assignment: n,
          latest: ij,
          request: cg ?? null,
          context: vu ?? null,
          committing: cw,
        });
        yield* y(a(() => this.store.update(this.store.get(b), vv)));
        this.publish(b);
        this.hooks.schedule(n.agentId);
      } catch {
        const bp = n.deliveryId;
        if (bp && this.mailbox.getDelivery(bp)?.delivery.status === "queued") {
          const jd = yield* Effect.result(a(() => this.mailbox.cancelNow(n.agentId, bp)));
          if (Result.isFailure(jd)) this.hooks.error(jd.failure.cause);
        }
        yield* a(() => {
          const vw = bp ? this.mailbox.getDelivery(bp) : null;
          const vx = c<AU>("assignmentFailurePlan", {
            assignment: n,
            task: q,
            tasks: this.store.tasks(b),
            request: cg ?? null,
            context: vw ?? null,
            committing: cw,
          });
          return this.store.update(this.store.get(b), vx);
        });
        this.publish(b);
        yield* this.#releaseHeldAgents([n.agentId]);
      }
    }
  }).bind(this);
  readonly #requestAttachmentPaths = Effect.fn("ChannelService.requestAttachmentPaths")(function* (
    this: ChannelService,
    vy: n0.ChannelMessage | undefined,
  ): Effect.fn.Return<string[], CE> {
    const me = vy?.message.attachments ?? [];
    const tg = yield* Effect.forEach(me, (aev) => this.mailbox.resolveAttachment(aev.id), {
      concurrency: "unbounded",
    }).pipe(Effect.mapError(l));
    return tg.flatMap((zy) => (zy ? [zy.path] : []));
  });
  mayDrain(vz: string): boolean {
    return !this.store.hasAgentAssignmentInState(vz, h);
  }
  hasActiveWork(): boolean {
    return this.store.hasAssignmentInState(h) || this.store.hasTaskInState(["queued", "running"]);
  }
  queueHold(wa: string): n0.QueueHold | null {
    const [ci] = this.store.agentWork(wa, h);
    if (!ci) return null;
    return {
      reason: "channel-task",
      channelId: ci.channel.id,
      channelName: ci.channel.title.trim() || ci.channel.name,
      agentId: ci.assignment.agentId,
    };
  }
  page(fo: string, ru?: number): n0.ChannelPage {
    const mf = this.store.page(fo, ru);
    if (ru !== undefined) return mf;
    const wb = { ...mf, tasks: this.store.withSeenDependencies(fo, mf.tasks) };
    const wc = this.taskWaits(fo, wb.tasks);
    return wc.length ? { ...wb, waits: wc } : wb;
  }
  taskWaits(cj: string, wd: readonly n0.ChannelTask[]): n0.ChannelTaskWait[] {
    const mg = this.store.assignmentsInStates(cj, h);
    const rv = [...new Set(wd.flatMap((we) => (we.state === "queued" && we.ownerAgentId ? [we.ownerAgentId] : [])))];
    const kj = rv.filter((id) => this.hooks.usageLimited?.(id) === true);
    const je: Record<string, [string, string][]> = {};
    const hp: Record<string, number> = {};
    for (const id of rv) {
      const zz = this.store.agentWork(id, h).filter((aew) => aew.channel.id !== cj);
      je[id] = zz.map(({ channel: nu }): [string, string] => [nu.id, nu.name]);
      if (zz.length) hp[id] = this.#channelTurnLimit(id);
    }
    const aex = this.store.get(cj);
    const aey = dv<WR[]>("waitRows", {
      tasks: wd,
      allTasks: this.store.tasks(cj),
      assignments: mg,
      usageLimited: kj,
      elsewhere: je,
      turnLimits: hp,
      channelId: cj,
      channelName: aex.name,
      parallelLimit: n0.CHANNEL_PARALLEL_LIMIT,
    });
    let lb: FindHold | undefined;
    const qi: n0.ChannelTaskWait[] = [];
    for (const wf of aey) {
      if (wf.kind === "wait") {
        if (wf.wait) qi.push(wf.wait);
        continue;
      }
      lb ??= this.#scheduling().hold;
      const aaa = c<n0.ChannelTaskWait | null>("resourceWait", {
        row: wf,
        held: lb(wf.task, true),
      });
      if (aaa) qi.push(aaa);
    }
    return qi;
  }
  deliveryFailed(hq: string, reason: string): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      this.#csClearDelivery(hq);
      const ae = yield* a(() => this.store.assignmentForDelivery(hq));
      if (!ae || !g(ae)) return;
      const wg = yield* a(() => this.store.tasks(ae.channelId));
      const aez = wg.find((afa) => afa.id === ae.taskId);
      const aab = dv<DF>("deliveryFailedPlan", {
        assignment: ae,
        tasks: wg,
        task: aez ?? null,
        reason,
      });
      yield* a(() =>
        this.store.update(this.store.get(ae.channelId), { assignments: aab.assignments, tasks: aab.tasks }),
      );
      this.publish(ae.channelId);
      yield* this.#releaseHeldAgents([ae.agentId]);
    });
  }
  readonly requeueForLimit = Effect.fn("ChannelService.requeueForLimit")(function* (
    this: ChannelService,
    nv: string,
    kk = false,
  ) {
    const x = this.store.assignmentForDelivery(nv);
    if (!x) return false;
    const jf = this.store.tasks(x.channelId).find((afb) => afb.id === x.taskId);
    const mh = c<{ eligible: boolean; current: boolean }>("requeueState", {
      assignment: x,
      task: jf ?? null,
    });
    if (!mh.eligible) return false;
    const nw = jf && mh.current && this.hooks.skipAtLimit?.(jf) ? this.#skippedTasks(jf) : null;
    if (kk) {
      if (!jf || !mh.current || nw) return false;
      this.#keepAssignment(x, jf);
      return true;
    }
    const yw = c<{ assignments: CC[]; tasks: n0.ChannelTask[] }>("requeueUpdate", {
      assignment: x,
      task: jf ?? null,
      current: mh.current,
      skipped: nw,
    });
    this.store.update(this.store.get(x.channelId), yw);
    this.resolveAssignmentTerminal(x.id);
    this.publish(x.channelId);
    yield* this.#forkEvent(this.#releaseHeldAgents([x.agentId]));
    return true;
  });
  keepForRetry(nx: string): Effect.Effect<boolean> {
    return Effect.sync(() => {
      const bq = this.store.assignmentForDelivery(nx);
      if (!bq) return false;
      const wh = this.store.tasks(bq.channelId).find((afc) => afc.id === bq.taskId);
      const wi = c<{ eligible: boolean; current: boolean }>("requeueState", {
        assignment: bq,
        task: wh ?? null,
      });
      if (!wi.eligible || !wi.current || !wh) return false;
      this.#keepAssignment(bq, wh);
      return true;
    });
  }
  #keepAssignment(ej: CC, task: n0.ChannelTask): void {
    const yx = c<{ assignments: CC[]; tasks: n0.ChannelTask[] }>("keepAssignmentUpdate", {
      assignment: ej,
      task,
    });
    this.store.update(this.store.get(ej.channelId), yx);
    this.publish(ej.channelId);
  }
  ownsWaitingWork(wj: string): boolean {
    return this.#waitingWork(wj).length > 0;
  }
  noteModelSwitch(jg: string, afd: string, th: string): void {
    const yy = { kind: "agent" as const, id: jg, name: this.memberName(jg) };
    for (const rw of this.#waitingWork(jg)) {
      const ny = this.message(rw.channelId, rw.id, yy, afd, undefined, th);
      this.store.update(this.store.get(rw.channelId), {
        messages: [{ ...ny, message: { ...ny.message, source: "system" } }],
      });
      this.publish(rw.channelId);
    }
  }
  #waitingWork(nz: string): n0.ChannelTask[] {
    const ti = this.store.archivedIds();
    return this.store.ids().flatMap((ck) => {
      if (ti.has(ck) || this.#csSetHas("deletedChannels", ck)) return [];
      const tj = new Set(this.store.assignmentsInStates(ck, h).map((oa) => oa.taskId));
      const acj = this.store.tasksInStates(ck, ["queued"]).filter((afe) => !tj.has(afe.id));
      const ack = this.store.get(ck).leadAgentId === nz;
      const aac = acj.find((aad) => aad.ownerAgentId === nz || (!aad.ownerAgentId && ack));
      return aac ? [aac] : [];
    });
  }
  #heldByLimit(qj: string, aff: n0.ChannelTask, ob: string): void {
    if (this.hooks.usageLimitBackup?.(ob)) this.hooks.schedule(ob);
    else this.#dropForLimit(qj, aff);
  }
  #dropForLimit(jh: string, aae: n0.ChannelTask): void {
    if (!this.hooks.skipAtLimit?.(aae)) return;
    this.store.update(this.store.get(jh), { tasks: this.#skippedTasks(aae) });
    this.publish(jh);
  }
  #skippedTasks(rx: n0.ChannelTask): n0.ChannelTask[] {
    return c<n0.ChannelTask[]>("skippedTasks", {
      taskId: rx.id,
      requestMessageId: rx.requestMessageId,
      assignedIds: active(this.store.assignments(rx.channelId)).map((oc) => oc.taskId),
      tasks: this.store.tasks(rx.channelId),
    });
  }
  restoreDeliveryLinks(): void {
    for (const ji of this.store.ids())
      for (const cx of this.store.assignments(ji)) {
        if (cx.deliveryId || !g(cx)) continue;
        const lc = this.mailbox.deliveryForKey(`channel-assignment:${cx.id}`);
        if (lc)
          this.store.update(this.store.get(ji), {
            assignments: [{ ...cx, deliveryId: lc.delivery.id }],
          });
      }
  }
  removeDeletedMembers(tk: ReadonlySet<string>): void {
    for (const jj of this.store.ids()) {
      const wk = this.store.get(jj);
      const od = bb<RD>("removeDeletedMembers", {
        channel: wk,
        agentIds: [...tk],
      }).channel;
      if (!od) continue;
      this.store.update(od);
      this.publish(jj);
    }
  }
  deliveryUncertain(oe: string): void {
    const al = this.store.assignmentForDelivery(oe);
    if (!al || !g(al)) return;
    const afg = this.store.tasks(al.channelId).find((afh) => afh.id === al.taskId);
    const aaf = dv<{ tasks: n0.ChannelTask[] }>("deliveryUncertainPlan", { assignment: al, task: afg ?? null });
    if (aaf.tasks.length) {
      this.store.update(this.store.get(al.channelId), { tasks: aaf.tasks });
      this.publish(al.channelId);
    }
  }
  readonly recover = Effect.fn("ChannelService.recover")(function* (this: ChannelService): Effect.fn.Return<void, CE> {
    if (this.#scope.state._tag === "Closed") this.#scope = Scope.makeUnsafe();
    this.#stopped = false;
    const bw = new Map<string, CC[]>();
    for (const gj of yield* a(() => this.store.executionThreads())) {
      const gk = bw.get(gj.channelId) ?? (yield* a(() => this.store.assignments(gj.channelId)));
      bw.set(gj.channelId, gk);
      yield* a(() => this.#captureAfterRestart(gj, gk));
    }
    const ld = yield* a(() => this.store.archivedIds());
    for (const ag of yield* a(() => this.store.ids())) {
      for (const dh of (yield* a(() => this.store.assignments(ag))).filter(g)) {
        const gl = dh.deliveryId
          ? this.mailbox.getDelivery(dh.deliveryId)
          : this.mailbox.deliveryForKey(`channel-assignment:${dh.id}`);
        const aag = (yield* a(() => this.store.tasks(ag))).find((afi) => afi.id === dh.taskId);
        const le = c<{
          action: "continue" | "cancel" | "settle";
          assignment: CC;
          deliveryUpdated: boolean;
        }>("recoverAssignmentPlan", {
          assignment: dh,
          context: gl ?? null,
          task: aag ?? null,
          archived: ld.has(ag),
        });
        if (le.deliveryUpdated) yield* a(() => this.store.update(this.store.get(ag), { assignments: [le.assignment] }));
        if (le.action === "continue") continue;
        if (le.action === "cancel" && gl)
          yield* this.mailbox.cancel(le.assignment.agentId, gl.delivery.id).pipe(Effect.mapError(l));
        yield* this.#settleUnrunAssignment(ag, le.assignment, gl, aag);
      }
      if (!ld.has(ag)) {
        const og = c<n0.ChannelTask[]>("stoppedPausedTasks", {
          tasks: yield* a(() => this.store.tasks(ag)),
          stoppedText: st("error.backend.channelTaskStopped"),
        });
        if (og.length) yield* a(() => this.store.update(this.store.get(ag), { tasks: og }));
      }
      this.publish(ag);
    }
    yield* this.wake();
  }).bind(this);
  readonly settleAgentDeliveries = Effect.fn("ChannelService.settleAgentDeliveries")(function* (
    this: ChannelService,
    oh: string,
  ): Effect.fn.Return<void, CE> {
    if (this.#stopped) return;
    const wl = this.#releaseHeldAgents([oh]).pipe(Effect.catch((wm) => Effect.sync(() => this.hooks.error(wm.cause))));
    yield* Effect.gen({ self: this }, function* () {
      for (const bi of yield* a(() => this.store.ids())) {
        if (this.#csSetHas("deletedChannels", bi)) continue;
        const jk = active(yield* a(() => this.store.assignments(bi)), oh).map((oi) => oi.id);
        let oj = false;
        for (const kl of jk) {
          const br = (yield* a(() => this.store.assignments(bi))).find((afj) => afj.id === kl);
          if (!br?.deliveryId || !g(br)) continue;
          const jl = this.mailbox.getDelivery(br.deliveryId);
          if (!jl || ["queued", "starting", "running"].includes(jl.delivery.status)) continue;
          const afk = (yield* a(() => this.store.tasks(bi))).find((afl) => afl.id === br.taskId);
          yield* this.#settleUnrunAssignment(bi, br, jl, afk);
          oj = true;
        }
        if (oj) this.publish(bi);
      }
    }).pipe(Effect.ensuring(wl));
  });
  readonly #settleUnrunAssignment = Effect.fn("ChannelService.settleUnrunAssignment")(function* (
    this: ChannelService,
    jm: string,
    ok: CC,
    ol: DeliveryContext | null | undefined,
    afm: n0.ChannelTask | undefined,
  ): Effect.fn.Return<void, CE> {
    const di = bb<SU>("settleUnrun", {
      assignment: ok,
      task: afm ?? null,
      deliveryStatus: ol?.delivery.status ?? null,
      deliveryTurnId: ol?.delivery.turnId ?? null,
    });
    yield* a(() => this.store.update(this.store.get(jm), { assignments: [di.assignment], tasks: di.tasks }));
    if (di.complete && di.turnId) yield* this.complete(jm, di.turnId, "completed");
  });
  resumesAfterSubtasks(om: string): boolean {
    return this.#csSetHas("resumedDeliveries", om);
  }
  #resumesAfterSubtasks(ek: CC): boolean {
    if (ek.awaitedTaskIds.length === 0) return false;
    return c<boolean>("resumesAfterSubtasks", {
      assignment: ek,
      assignments: this.store.assignments(ek.channelId),
    });
  }
  readonly prepare = Effect.fn("ChannelService.prepare")(function* (
    this: ChannelService,
    bj: DeliveryContext,
  ): Effect.fn.Return<{ threadId: string; text: string } | null, CE> {
    const ac = yield* a(() => this.store.assignmentForDelivery(bj.delivery.id));
    if (!ac) return null;
    const ai = yield* a(() => this.store.get(ac.channelId));
    if (this.#csSetHas("deletedChannels", ai.id)) return null;
    const wn = yield* a(() => this.store.tasks(ai.id));
    const on = wn.find((afn) => afn.id === ac.taskId);
    if (
      !on ||
      !c<boolean>("prepareOk", {
        task: on,
        archived: ai.archived,
        assignmentTaskRevision: ac.taskRevision,
      })
    )
      return yield* l(new Error(st("error.backend.channelAssignmentStopped")));
    yield* a(() => this.requireMember(ai, ac.agentId));
    const jn = this.hooks.agents().find((afo) => afo.id === ac.agentId);
    if (!jn) return yield* l(new Error(st("error.backend.channelAssigneeUnavailable")));
    const jo = yield* a(() => this.store.context(ai.id, jn.id));
    this.#csMapSet("preparedChanges", bj.delivery.id, this.store.completedMessageChanges(ai.id));
    const fp = this.#deliveredContext(ai.id, jo, jn);
    const ry = this.hooks.contextCharacters?.(jn.id, jo.threadId);
    yield* this.#awaitSummary(ai.id, ry);
    const oo = this.#resumesAfterSubtasks(ac);
    if (oo) this.#csSetAdd("resumedDeliveries", bj.delivery.id);
    else this.#csSetDelete("resumedDeliveries", bj.delivery.id);
    const cl = yield* this.#history.prepare(
      on,
      jn,
      this.hooks.agents().find((afp) => afp.id === ai.leadAgentId),
      fp,
      this.#peers(wn, on),
      ry,
      oo,
    );
    if (fp && cl.delta !== null) this.#csMapSet("deltas", bj.delivery.id, { sessionId: fp.sessionId, text: cl.delta });
    else this.#csMapDelete("deltas", bj.delivery.id);
    this.#csMapSet("preparedFacts", bj.delivery.id, {
      channelFacts: cl.channelFacts,
      channelMemories: cl.channelMemories,
    });
    const oq = (yield* a(() => this.store.tasks(ai.id))).find((afq) => afq.id === on.id);
    if (
      !oq ||
      !c<boolean>("prepareOk", {
        task: oq,
        archived: (yield* a(() => this.store.get(ai.id))).archived,
        assignmentTaskRevision: ac.taskRevision,
      })
    )
      return yield* l(new Error(st("error.backend.channelAssignmentChanged")));
    yield* a(() =>
      this.store.update(this.store.get(ai.id), {
        assignments: [{ ...ac, throughSequence: cl.throughSequence, summaryVersion: cl.summaryVersion }],
      }),
    );
    return { threadId: jo.threadId, text: cl.text };
  }).bind(this);
  #deliveredContext(
    qk: string,
    gm: ChannelContext,
    ql: n0.AgentSummary,
  ): (n1.DeliveredChannelContext & { sessionId: string }) | null {
    const key = JSON.stringify([qk, ql.id, gm.sessionId]);
    if (
      !c<boolean>("deliveredContextEligible", {
        context: gm,
        accepted: this.#csMapHas("acceptedContexts", key),
        reportsCompactions: this.hooks.reportsCompactions?.(ql.id) === true,
      })
    )
      return null;
    const wo = this.store.database.activeProviderSession(gm.threadId, ql.provider);
    const qm = this.#csMapGet<n1.DeliveredChannelText>("acceptedContexts", key);
    return c<(n1.DeliveredChannelContext & { sessionId: string }) | null>("deliveredContextResult", {
      context: gm,
      delivered: qm ?? null,
      sessionExternalId: wo?.externalSessionId ?? null,
    });
  }
  #acceptContext(jp: string, or: string, jq: string, hf: number, ig: number, qn: n1.DeliveredChannelText): void {
    this.store.acceptContext(jp, or, jq, hf, ig);
    this.#csMapSet("acceptedContexts", JSON.stringify([jp, or, jq]), qn);
  }
  #csMapGet<T>(bucket: string, key: string): T | undefined {
    return d<T | null>("channelServiceState.mapGet", { instance: this.#state, bucket, key }) ?? undefined;
  }
  #csMapHas(bucket: string, key: string): boolean {
    return d<boolean>("channelServiceState.mapHas", { instance: this.#state, bucket, key });
  }
  #csMapSet(bucket: string, key: string, value: ChannelServiceStatePayload["value"]): void {
    d<null>("channelServiceState.mapSet", { instance: this.#state, bucket, key, value });
  }
  #csMapDelete(bucket: string, key: string): boolean {
    return d<boolean>("channelServiceState.mapDelete", { instance: this.#state, bucket, key });
  }
  #csMapTake<T>(bucket: string, key: string): T | undefined {
    const qo = d<{ found: boolean; value: T | null }>("channelServiceState.mapTake", {
      instance: this.#state,
      bucket,
      key,
    });
    return qo.found && qo.value !== null ? qo.value : undefined;
  }
  #csSetHas(bucket: string, key: string): boolean {
    return d<boolean>("channelServiceState.setHas", { instance: this.#state, bucket, key });
  }
  #csSetAdd(bucket: string, key: string): boolean {
    return d<boolean>("channelServiceState.setAdd", { instance: this.#state, bucket, key });
  }
  #csSetAddMany(bucket: string, aah: readonly string[]): void {
    if (aah.length === 0) return;
    d<null>("channelServiceState.setAddMany", {
      instance: this.#state,
      bucket,
      keys: [...aah],
    });
  }
  #csSetDelete(bucket: string, key: string): boolean {
    return d<boolean>("channelServiceState.setDelete", { instance: this.#state, bucket, key });
  }
  #csSetDeleteMany(bucket: string, aai: readonly string[]): void {
    if (aai.length === 0) return;
    d<null>("channelServiceState.setDeleteMany", {
      instance: this.#state,
      bucket,
      keys: [...aai],
    });
  }
  #csSetValues(bucket: string): string[] {
    return d<string[]>("channelServiceState.setValues", { instance: this.#state, bucket });
  }
  #csSetTakeAll(bucket: string): string[] {
    return d<string[]>("channelServiceState.setTakeAll", { instance: this.#state, bucket });
  }
  #csClearDelivery(os: string): void {
    d<null>("channelServiceState.clearDelivery", { instance: this.#state, deliveryId: os });
  }
  delta(ot: string): { sessionId: string; text: string } | undefined {
    return this.#csMapGet<{ sessionId: string; text: string }>("deltas", ot);
  }
  sendsDelta(ou: string, qp: string): boolean {
    return d<boolean>("channelServiceState.sendsDelta", {
      instance: this.#state,
      deliveryId: ou,
      sessionId: qp,
    });
  }
  contextCompacted(qq: string): void {
    try {
      this.store.resetContextsForSession(qq);
    } catch (acl) {
      this.hooks.error(acl);
    }
  }
  accepted(bs: string, jr: string, turnId: string): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      const t = yield* a(() => this.store.assignmentForDelivery(bs));
      if (!t || !g(t)) return;
      const rz = (yield* a(() => this.store.tasks(t.channelId))).find((afr) => afr.id === t.taskId);
      if (!rz) return;
      const lf = this.#csMapTake<number>("preparedChanges", bs);
      const acm = this.#csMapTake<n1.DeliveredChannelText>("preparedFacts", bs);
      this.#csSetDelete("resumedDeliveries", bs);
      const hg = lf === undefined || lf === this.store.completedMessageChanges(t.channelId);
      const acn = this.#csMapTake<{ sessionId: string; text: string }>("deltas", bs);
      const lg = c<{
        repeated: boolean;
        accept: boolean;
        cursor: { throughSequence: number; summaryVersion: number };
        facts: n1.DeliveredChannelText;
        assignments: CC[];
        tasks: n0.ChannelTask[];
      }>("acceptedPlan", {
        assignment: t,
        task: rz,
        turnId,
        sessionId: jr,
        preparedMatches: hg,
        facts: acm ?? null,
        delta: acn ?? null,
      });
      if (lg.accept)
        yield* a(() =>
          this.#acceptContext(
            t.channelId,
            t.agentId,
            jr,
            lg.cursor.throughSequence,
            lg.cursor.summaryVersion,
            lg.facts,
          ),
        );
      yield* a(() =>
        this.store.update(this.store.get(t.channelId), {
          assignments: lg.assignments,
          tasks: lg.tasks,
        }),
      );
      this.publish(t.channelId);
      if (rz.revision !== t.taskRevision || (yield* a(() => this.store.get(t.channelId))).archived) {
        const qr = yield* Effect.forkIn(
          this.interruptTasks(t.channelId, [rz]).pipe(
            Effect.catch((wp) => Effect.sync(() => this.hooks.error(wp.cause))),
          ),
          this.#scope,
          { startImmediately: false },
        );
        this.#interrupts.add(qr);
        qr.addObserver(() => this.#interrupts.delete(qr));
      }
    });
  }
  event(p: n0.AgentEvent): boolean {
    if (p.type === "conversation") return this.capture(p.snapshot);
    if (p.type === "turn-progress" && p.running === true) {
      if (!this.store.channelForThread(p.threadId)) return false;
      const sa = this.hooks.loadedSnapshot?.(p.threadId);
      if (sa?.agentId === p.agentId) this.capture(sa, p.turnId);
      return true;
    }
    if (p.type === "conversation-delta") {
      const qs = this.store.channelForThread(p.threadId);
      if (!qs) return false;
      const sb = this.hooks.loadedSnapshot?.(p.threadId);
      const tl = sb?.agentId === p.agentId ? sb : this.store.database.readConversation(p.agentId, p.threadId);
      this.capture(tl, p.turnId);
      return true;
    }
    if (p.type === "turn-completed") {
      this.#csSetDelete("providerTurns", p.turnId);
      this.#csMapDelete("lateTurns", p.turnId);
      const fq = this.store.channelForThread(p.threadId);
      if (!fq) {
        this.#dispatchEvent(this.wake());
        return false;
      }
      this.#dispatchEvent(this.complete(fq, p.turnId, p.status));
      this.#summarizeAhead(fq);
      return true;
    }
    if (p.type === "turn-started") {
      const fr = this.store.channelForThread(p.threadId);
      if (!fr) return false;
      if (p.origin === "unknown") {
        this.#csSetAdd("providerTurns", p.turnId);
        const aaj = this.#lateAssignment(fr, p.agentId);
        if (aaj) this.#csMapSet("lateTurns", p.turnId, aaj.id);
        return true;
      }
      const [hs] = active(this.store.assignments(fr), p.agentId);
      const wq = this.hooks.agents().find((afs) => afs.id === p.agentId);
      const ov = wq ? this.store.database.activeProviderSession(p.threadId, wq.provider) : null;
      if (hs?.deliveryId && ov) this.#dispatchEvent(this.accepted(hs.deliveryId, ov.externalSessionId, p.turnId));
      return true;
    }
    if (p.type === "turn-progress") return this.store.channelForThread(p.threadId) !== null;
    if (p.type === "queue-changed") {
      const wr = this.#csSetTakeAll("waitingForAgents");
      for (const qt of wr) this.#dispatchEvent(this.wake(qt));
    }
    return false;
  }
  #summarizeAhead(ah: string): void {
    if (this.#stopped || this.#summaries.has(ah) || this.#csSetHas("deletedChannels", ah)) return;
    const el = this.store.exists(ah) ? this.store.get(ah) : null;
    const ws = el ? this.hooks.agents().find((aco) => aco.id === el.leadAgentId) : undefined;
    if (!el || el.archived || !ws) return;
    if (this.hooks.spareGeneration?.() === false) return;
    const qu = this.hooks.agents().filter((wt) => wt.id !== ws.id && el.members.some((yz) => yz.agentId === wt.id));
    const qv = Effect.runSync(
      Effect.forkIn(
        this.#history.summarizeAhead(ah, ws, qu).pipe(
          Effect.catch((js) =>
            Effect.sync(() =>
              ba.warn("A channel summary after a turn failed.", {
                channelId: ah,
                reason: js.cause instanceof Error ? js.cause.message : String(js.cause),
              }),
            ),
          ),
        ),
        this.#scope,
        { startImmediately: true },
      ),
    );
    this.#summaries.set(ah, qv);
    qv.addObserver(() => {
      if (this.#summaries.get(ah) === qv) this.#summaries.delete(ah);
    });
  }
  #awaitSummary(jt: string, za: number | undefined): Effect.Effect<void, CE> {
    const wu = this.#summaries.get(jt);
    if (!wu) return Effect.void;
    return a(() => this.#history.needsSummary(jt, za)).pipe(
      Effect.flatMap((zb) => (zb ? Fiber.await(wu).pipe(Effect.asVoid) : Effect.void)),
    );
  }
  #dispatchEvent(qw: Effect.Effect<void, CE>): void {
    Effect.runSync(this.#forkEvent(qw));
  }
  #forkEvent(qx: Effect.Effect<void, CE>): Effect.Effect<void> {
    return Effect.forkIn(qx.pipe(Effect.catch((wv) => Effect.sync(() => this.hooks.error(wv.cause)))), this.#scope, {
      startImmediately: true,
    }).pipe(
      Effect.tap((qy) =>
        Effect.sync(() => {
          this.#events.add(qy);
          qy.addObserver(() => this.#events.delete(qy));
        }),
      ),
      Effect.asVoid,
    );
  }
  #lateAssignment(fs: string, ww: string): CC | undefined {
    const tm = this.store.get(fs).archived;
    const ax = this.store
      .assignments(fs)
      .filter((aal) => aal.agentId === ww && aal.turnId !== null)
      .at(-1);
    const aam = ax === undefined ? undefined : this.store.tasks(fs).find((aft) => aft.id === ax.taskId);
    const afu = c<boolean>("lateAssignment", {
      archived: tm,
      assignmentState: ax?.state ?? null,
      taskState: aam?.state ?? null,
      taskRevision: aam?.revision ?? null,
      assignmentRevision: ax?.taskRevision ?? null,
    });
    return afu && ax !== undefined ? ax : undefined;
  }
  #captureAfterRestart(cm: { id: string; threadId: string }, mi: CC[]): void {
    const own = mi.filter((ow) => ow.agentId === cm.id);
    const fd = own.some(g);
    const bm = fd
      ? null
      : this.store.database.readLatestTurnId(own.flatMap((ht) => (ht.turnId === null ? [] : [ht.turnId])));
    const dj = c<{ action: string; turnId?: string }>("captureAfterRestart", {
      hasActiveOwn: fd,
      latestTurnId: bm,
    });
    if (dj.action === "capture-all") {
      this.capture(this.store.database.readConversation(cm.id, cm.threadId));
      return;
    }
    if (dj.action === "capture-turn" && dj.turnId) {
      this.capture(this.store.database.readTurnConversation(cm.id, cm.threadId, dj.turnId), dj.turnId);
      return;
    }
    if (dj.action === "none") return;
    if (bm) this.capture(this.store.database.readTurnConversation(cm.id, cm.threadId, bm), bm);
  }
  private capture(ay: n0.ConversationSnapshot, mj?: string): boolean {
    const z = ay.threadId ? this.store.channelForThread(ay.threadId) : null;
    if (!z) return false;
    const ca = this.store.agentAssignments(z, ay.agentId);
    const sc = this.hooks.agents().find((acp) => acp.id === ay.agentId);
    const name = sc?.name ?? "Former member";
    const tasks = this.store.tasks(z);
    const dk = c<{
      messages: n0.ConversationMessage[];
      noteEligible: boolean[];
      turnIds: string[];
      quietRequestIds: string[];
    }>("capturePrepare", {
      snapshot: ay,
      turnId: mj ?? null,
      provider: sc?.provider ?? null,
      assignments: ca,
      tasks,
    });
    const dl = dk.messages;
    const notes = dl.map((ju, acq) =>
      dk.noteEligible[acq] && ju.turnId !== undefined ? (this.hooks.channelNote?.(ju.turnId, ju.id) ?? null) : null,
    );
    const ox = dl.map((oy) => oy.turnId !== undefined && this.hooks.quietTurn?.(oy.turnId) === true);
    const ey = dl.length ? this.hooks.provisionalAnswers?.(ay.agentId) === true : false;
    const jv = dl.length
      ? Object.fromEntries(dk.quietRequestIds.map((id) => [id, this.hooks.quietRoutineRequest?.(id) === true]))
      : {};
    const ft: Record<string, string> = {};
    const em: Record<string, boolean> = {};
    for (const mk of dk.turnIds) {
      const sd = this.#csMapGet<string>("lateTurns", mk);
      if (sd !== undefined) ft[mk] = sd;
      em[mk] = this.#csSetHas("providerTurns", mk);
    }
    const cy = Object.values(ft)
      .filter((id) => !ca.some((oz) => oz.id === id))
      .flatMap((id) => {
        const hu = this.store.assignment(z, id);
        return hu ? [hu] : [];
      });
    const qz = c<string[]>("captureLookupIds", {
      snapshot: ay,
      turnId: mj ?? null,
      assignments: ca,
      extraAssignments: cy,
      tasks,
      lateTurns: ft,
    });
    const gn = this.store.messagesById(z, qz);
    const se = c<{ messages: n0.ChannelMessage[]; captureOnly: boolean }>("capturePlan", {
      snapshot: ay,
      turnId: mj ?? null,
      channelId: z,
      assignments: ca,
      extraAssignments: cy,
      tasks,
      existingMessages: gn,
      messages: dl,
      noteEligible: dk.noteEligible,
      notes,
      quietTurns: ox,
      quietRequests: jv,
      lateTurns: ft,
      providerTurns: em,
      provisionalAnswers: ey,
      archived: this.store.get(z).archived,
      name,
    });
    if (se.messages.length) {
      const pa = this.store.get(z);
      const [only] = se.messages;
      const wx =
        se.captureOnly && only !== undefined
          ? this.store.captureMessage(pa, only)
          : this.store.update(pa, { messages: se.messages });
      this.hooks.changed(z, wx.revision, true);
      if (!this.#csMapHas("activeAssignments", z)) this.#syncQueueHolds(z);
    }
    return true;
  }
  private complete(bk: string, zc: string, ik: string): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      const u = (yield* a(() => this.store.assignments(bk))).find((afv) => afv.turnId === zc);
      if (!u || !g(u)) return yield* this.wake();
      if (u.pendingRevision !== null) {
        yield* a(() => this.store.update(this.store.get(bk), { assignments: [{ ...u, pendingOutcome: ik }] }));
        return;
      }
      const wy = yield* a(() => this.store.tasks(bk));
      const task = wy.find((afw) => afw.id === u.taskId);
      if (!task) return;
      const bx =
        ik !== "completed" &&
        ik !== "interrupted" &&
        (yield* a(() => this.store.message(bk, channelResultId(u)))) !== null;
      const jw = !bx && u.deliveryId ? (this.mailbox.getDelivery(u.deliveryId)?.delivery.error ?? null) : null;
      const jx = dv<CP>("completePlan", {
        status: ik,
        assignment: u,
        task,
        tasks: wy,
        resultAfterFailure: bx,
        deliveryError: jw,
        interruptedError: st("error.backend.channelTaskStopped"),
      });
      if (jx.action !== "apply") return;
      yield* a(() =>
        this.store.update(this.store.get(bk), {
          assignments: [{ ...u, state: jx.state }],
          tasks: jx.updatedTasks,
        }),
      );
      this.resolveAssignmentTerminal(u.id);
      this.publish(bk);
      yield* this.#releaseHeldAgents([u.agentId]);
    });
  }
  readonly #manage = Effect.fn("ChannelService.manage")(function* (
    this: ChannelService,
    am: string,
    sf: string,
    en: string,
    go: string,
    ml: { id: string; name: string },
    wz: string,
    aan: DR,
  ): Effect.fn.Return<unknown, CE> {
    const ra = { id: en, name: this.memberName(en) };
    const aao = (afx: n2.ChannelChangeNote): n0.ChannelMessage =>
      c<n0.ChannelMessage>("channelChangeNote", {
        id: ap(),
        channelId: am,
        taskId: sf,
        author: { kind: "agent", ...ra },
        text: afx(ra.name, ml.name),
        createdAt: new Date().toISOString(),
      });
    const pb = `${en}:${go}`;
    if ((yield* a(() => this.store.database.commandResult(`channels:${pb}`))) !== undefined) return { accepted: true };
    const xa = () => {
      const pc = this.store.get(am);
      if (pc.archived) throw new Error("The channel was archived.");
      return pc;
    };
    if (n2.isChannelRoutineTool(wz)) {
      const lh = this.hooks.routines;
      if (!lh) return yield* l(new Error("Channel routines are unavailable on this computer."));
      let sg: unknown;
      yield* this.#serialize(
        am,
        Effect.gen({ self: this }, function* () {
          yield* a(xa);
          const pd = yield* a(() => n2.channelRoutineTool(lh, am, wz, aan, this.hooks.remotePerson?.(ml.id) ?? false));
          sg = pd.result;
          const pe = pd.note;
          if (!pe) return;
          yield* a(() => this.store.update(xa(), { messages: [aao(pe)] }, pb));
          this.publish(am);
        }),
      );
      return sg;
    }
    const xb = yield* this.#serialize(
      am,
      Effect.gen({ self: this }, function* () {
        const xc = yield* a(xa);
        const xd = yield* a(() => this.store.tasks(am));
        const aap = xd.find((afy) => afy.id === sf);
        const sh = yield* a(() =>
          n2.channelDraftChange(
            xc,
            wz,
            aan,
            en,
            this.hooks.agents(),
            { level: (id) => this.hooks.personAgentLevel?.(ml.id, id) ?? "manage" },
            aap ? n2.channelWorkOwners(aap, xd) : new Set([en]),
          ),
        );
        return yield* this.apply({ type: "save", operationId: go, channelId: am, draft: sh.draft, update: true }, ra, [
          aao(sh.note),
        ]);
      }),
    );
    return c<{
      accepted: boolean;
      members: { agentId: string; name: string }[];
      leadAgentId: string | null;
      instructions: string | null;
    }>("manageResult", { channel: xb, agents: this.hooks.agents() });
  });
  readonly #finishCommitted = Effect.fn("ChannelService.finishCommitted")(function* (this: ChannelService, rb: string) {
    const eo = yield* a(() => this.store.get(rb));
    const mm = yield* a(() => this.store.assignments(eo.id));
    const tasks = yield* a(() => this.store.tasks(eo.id));
    const pf = c<n0.ChannelTask[]>("supersededTasks", { tasks, assignments: mm });
    yield* this.interruptTasks(eo.id, pf);
    yield* this.wake(eo.id);
    return eo;
  });
  readonly #cancelTasks = Effect.fn("ChannelService.cancelTasks")(function* (
    this: ChannelService,
    gp: n0.Channel,
    jy: n0.ChannelTask[],
    mn: string,
    li: n0.ChannelMessage[] = [],
  ) {
    const xe = c<n0.ChannelTask[]>("cancelledTaskUpdates", { tasks: jy });
    const zd = yield* a(() =>
      this.store.update(
        gp,
        {
          tasks: xe,
          ...(li.length ? { messages: li } : {}),
        },
        mn,
      ),
    );
    this.publish(gp.id);
    yield* this.interruptTasks(gp.id, jy);
    yield* this.wake(gp.id);
    return zd;
  });
  readonly #cancelOwnRun = Effect.fn("ChannelService.cancelOwnRun")(function* (
    this: ChannelService,
    bl: string,
    hv: n0.ChannelTask,
    ep: string,
    mo: string,
    ze: { id: string; name: string },
    xf: DR,
  ): Effect.fn.Return<unknown, CE> {
    const si = (reason: string, rc: string) => {
      ba.warn("A channel cancel was refused.", { channelId: bl, agentId: ep, reason: rc });
      return { accepted: false, reason };
    };
    if (!isString(xf.taskId) || !xf.taskId) return si("Provide the taskId of the run to cancel.", "no task id");
    const taskId = xf.taskId;
    const pg = `${ep}:${mo}`;
    let il: unknown;
    yield* this.#serialize(
      bl,
      Effect.gen({ self: this }, function* () {
        if ((yield* a(() => this.store.database.commandResult(`channels:${pg}`))) !== undefined) {
          yield* this.#finishCommitted(bl);
          il = { accepted: true };
          return;
        }
        const ph = yield* a(() => this.store.get(bl));
        if (ph.archived) return yield* l(new Error(st("error.backend.channelArchived")));
        const tasks = yield* a(() => this.store.tasks(bl));
        const bt = c<{
          outcome: CR;
          rootFound: boolean;
          cancelled: n0.ChannelTask[];
          cancelledTaskIds: string[];
        }>("cancelRunPlan", { tasks, taskId, agentId: ep, callerRootTaskId: hv.rootTaskId });
        if (bt.outcome.refusal) {
          il = si(bt.outcome.refusal.reason, bt.outcome.refusal.logReason);
          return;
        }
        if (!bt.rootFound) return;
        const xg = { id: ep, name: this.memberName(ep) };
        const aaq = this.message(
          bl,
          hv.id,
          { kind: "agent", ...xg },
          st("status.agent.channelTaskCancelled", {
            agent: xg.name,
            person: ze.name,
            task: bt.outcome.taskLabel,
          }),
          undefined,
          n0.CHANNEL_CHANGE_ITEM_TYPE,
        );
        yield* this.#cancelTasks(ph, bt.cancelled, pg, [{ ...aaq, message: { ...aaq.message, source: "system" } }]);
        il = { accepted: true, cancelledTaskIds: bt.cancelledTaskIds, instruction: bt.outcome.instruction };
      }),
    );
    return il;
  });
  readonly #runningTask = Effect.fn("ChannelService.runningTask")(function* (
    this: ChannelService,
    fu: string,
    pi: string,
    zf: string,
  ) {
    const jz = yield* a(() => this.store.get(fu));
    yield* a(() => this.requireMember(jz, pi));
    const [an] = active(
      (yield* a(() => this.store.assignments(fu))).filter((xh) => xh.agentId === pi && xh.turnId === zf),
    );
    const xi = an ? yield* a(() => this.store.tasks(fu)) : [];
    const pj = an ? xi.find((afz) => afz.id === an.taskId) : undefined;
    const aar = c<string>("runningTaskKind", {
      assignmentActive: an !== undefined,
      archived: jz.archived,
      taskFound: pj !== undefined,
      taskRevision: pj?.revision ?? null,
      assignmentRevision: an?.taskRevision ?? null,
      taskState: pj?.state ?? null,
    });
    if (aar === "assignmentInactive") return yield* l(new Error("The channel assignment is no longer active."));
    if (aar !== "ok" || !an || !pj) return yield* l(new Error("The channel task has changed."));
    return { channel: jz, assignment: an, tasks: xi, task: pj };
  });
  readonly #resultTask = Effect.fn("ChannelService.resultTask")(function* (
    this: ChannelService,
    dt: string,
    ka: string,
    sj: string,
  ) {
    if (!this.#csSetHas("providerTurns", sj)) return yield* this.#runningTask(dt, ka, sj);
    const gq = yield* a(() => this.store.get(dt));
    yield* a(() => this.requireMember(gq, ka));
    const bu = (yield* a(() => this.store.assignments(dt)))
      .filter((aas) => aas.agentId === ka && aas.turnId !== null)
      .at(-1);
    if (bu?.state !== "completed" || gq.archived)
      return yield* l(new Error("The channel assignment is no longer active."));
    const xj = yield* a(() => this.store.tasks(dt));
    const pk = xj.find((aga) => aga.id === bu.taskId);
    const aat = c<string>("resultTaskKind", {
      assignmentCompleted: bu.state === "completed",
      archived: gq.archived,
      taskFound: pk !== undefined,
      taskRevision: pk?.revision ?? null,
      assignmentRevision: bu.taskRevision,
      taskState: pk?.state ?? null,
    });
    if (aat === "assignmentInactive") return yield* l(new Error("The channel assignment is no longer active."));
    if (aat !== "ok" || !pk) return yield* l(new Error("The channel task has changed."));
    return { channel: gq, assignment: bu, tasks: xj, task: pk };
  });
  readonly #lateTurnRefusal = Effect.fn("ChannelService.lateTurnRefusal")(function* (
    this: ChannelService,
    cn: string,
    pl: string,
    sk: string,
    tool: string,
  ) {
    const cz = yield* a(() => this.#lateAssignment(cn, pl));
    if (!cz) return null;
    const xk = yield* a(() => this.store.tasks(cn));
    const task = xk.find((agb) => agb.id === cz.taskId);
    if (!task) return null;
    const zg = yield* a(() => this.store.message(cn, channelResultId(cz)));
    const posted = zg?.message.turnId === sk || (yield* a(() => this.store.message(cn, km(cz, sk)))) !== null;
    ba.warn("A channel tool was refused in a turn after the task completed.", { channelId: cn, agentId: pl, tool });
    return c<{ accepted: false; reason: string }>("lateTurnRefusal", { posted, tasks: xk, task });
  });
  #requester(rd: string, task: n0.ChannelTask, acr: readonly n0.ChannelTask[]) {
    const aau = acr.find((agc) => agc.id === task.rootTaskId);
    const ez = aau ? this.store.message(rd, aau.requestMessageId) : null;
    return c<{ id: string; name: string } | null>("requester", { task, rootRequestMessage: ez });
  }
  readonly requestedByLocalPerson = Effect.fn("ChannelService.requestedByLocalPerson")(function* (
    this: ChannelService,
    kb: string,
    xl: string,
    zh: string,
  ) {
    const { task, tasks } = yield* this.#runningTask(kb, xl, zh);
    const mp = this.#requester(kb, task, tasks);
    return lr<boolean>("channelRequestedByAll", {
      personPresent: mp !== null,
      isRemotePerson: mp !== null && (this.hooks.remotePerson?.(mp.id) ?? false),
    });
  });
  readonly localRequestHolds = Effect.fn("ChannelService.localRequestHolds")(function* (
    this: ChannelService,
    fv: string,
    xm: string,
    zi: string,
    acs: string,
  ) {
    const { task, tasks: xn } = yield* this.#runningTask(fv, xm, zi);
    const gr = this.#requester(fv, task, xn);
    const xo = xn.find((agd) => agd.id === task.rootTaskId);
    const kc =
      gr !== null && !(this.hooks.remotePerson?.(gr.id) ?? false) && xo
        ? yield* a(() => this.store.message(fv, xo.requestMessageId))
        : null;
    return c<boolean>("localRequestHoldsDecision", {
      personPresent: gr !== null,
      isRemotePerson: gr !== null && (this.hooks.remotePerson?.(gr.id) ?? false),
      rootFound: xo !== undefined,
      requestFound: kc !== null,
      holdsToken: kc ? kd(kc.message.text, acs) : false,
    });
  });
  readonly routineRunPart = Effect.fn("ChannelService.routineRunPart")(function* (
    this: ChannelService,
    ke: string,
    xp: string,
    zj: string,
  ) {
    const { task, tasks } = yield* this.#runningTask(ke, xp, zj);
    const sl = tasks.find((age) => age.id === task.rootTaskId);
    const pm = sl ? yield* a(() => this.store.message(ke, sl.requestMessageId)) : null;
    if (!sl || pm?.author.kind !== "member" || !pm.author.id.startsWith("routine:")) return null;
    return {
      part: task.parentTaskId === null ? ("owner" as const) : ("member" as const),
      quiet: this.hooks.quietRoutineRequest?.(sl.requestMessageId) === true,
    };
  });
  readonly tool = Effect.fn("ChannelService.tool")(function* (
    this: ChannelService,
    e: string,
    aa: string,
    be: string,
    mq: string,
    tool: string,
    ad: unknown,
  ): Effect.fn.Return<unknown, CE> {
    const im = c<{ lateCheck: boolean; useResultTask: boolean; branch: string }>("toolRoute", {
      tool,
      providerTurnHas: this.#csSetHas("providerTurns", be),
      argsRecord: isDynamicRecord(ad),
      isManage: n2.CHANNEL_MANAGEMENT_TOOLS.has(tool),
    });
    if (im.lateCheck) {
      const pn = yield* this.#lateTurnRefusal(e, aa, be, tool);
      if (pn) return pn;
    }
    const {
      channel: dm,
      assignment,
      tasks,
      task,
    } = im.useResultTask ? yield* this.#resultTask(e, aa, be) : yield* this.#runningTask(e, aa, be);
    if (!isDynamicRecord(ad)) return yield* l(new Error("Provide channel tool arguments."));
    const kf = () => this.#requester(e, task, tasks);
    if (im.branch === "cancel") {
      const sm = kf();
      if (!sm) return yield* l(new Error(n2.PERSON_CANCEL_REQUIRED));
      return yield* this.#cancelOwnRun(e, task, aa, `tool:${be}:${mq}`, sm, ad);
    }
    if (im.branch === "manage") {
      const sn = kf();
      if (!sn) return yield* l(new Error(n2.PERSON_REQUEST_REQUIRED));
      return yield* this.#manage(e, task.id, aa, `tool:${be}:${mq}`, sn, tool, ad);
    }
    if (tool === "channel_history") {
      const re = yield* a(() => this.store.contextResetSequence(e));
      if (isString(ad.attachmentId)) {
        const dd = ad.attachmentId;
        const rf = yield* a(() => this.store.messagesMentioning(e, re, [dd]));
        if (!c<boolean>("historyAttachmentFound", { messages: rf, attachmentId: dd }))
          return yield* l(new Error("Attachment not found in this channel."));
        const hw = yield* this.mailbox.resolveAttachment(dd).pipe(Effect.mapError(l));
        if (!hw) return yield* l(new Error("The attachment is unavailable."));
        return hw;
      }
      if (isString(ad.messageId)) {
        const rg = ad.messageId;
        const gs = yield* a(() => this.store.message(e, rg));
        if (!gs || gs.sequence <= re || n1.isMemberThinking(gs))
          return yield* l(new Error("Message not found in this channel."));
        const zk = c<number>("historyOffset", {
          value: typeof ad.offset === "number" ? ad.offset : null,
        });
        return n1.historyMessagePart(gs, zk);
      }
      const zl = c<number | null>("beforeSequence", { value: ad.beforeSequence ?? null }) ?? undefined;
      const page = yield* a(() => this.store.page(e, zl));
      const xq = dv<HGP>("historyPagePlan", { page, reset: re });
      return n1.boundedHistoryPage({ ...page, messages: xq.messages, olderCursor: xq.olderCursor });
    }
    const ao = `tool:${be}:${mq}`;
    if ((yield* a(() => this.store.database.commandResult(`channels:${ao}`))) !== undefined) return { accepted: true };
    const fe = c<string | null>("replyTurnRefusal", {
      isReply: isReplyTask(task),
      tool,
    });
    if (fe) {
      ba.warn("A channel tool was refused in a reply turn.", { channelId: e, agentId: aa, tool });
      return { accepted: false, reason: fe };
    }
    if (tool === "channel_result") {
      const xr = yield* a(() => this.store.message(e, channelResultId(assignment)));
      const lj = dv<{ resultId: string }>("resultIdDecision", { assignment, earlier: xr, turnId: be }).resultId;
      if (yield* a(() => this.store.message(e, lj))) return { accepted: true };
      if (!isString(ad.text) || !ad.text.trim() || ad.text.length > 100_000)
        return yield* l(new Error("Provide a task result."));
      const hx = c<{ found: boolean; reason: string | null }>("resultUnansweredReason", {
        tasks,
        task,
        assignment,
        agents: this.hooks.agents().map((aav) => ({ id: aav.id, name: aav.name })),
      });
      if (hx.found) return { accepted: false, reason: hx.reason ?? "" };
      const agf = this.hooks.agents().find((agg) => agg.id === aa)?.name ?? aa;
      const fw = c<{ plan: RCM; instruction: string }>("resultCommit", {
        channelId: e,
        task,
        tasks,
        assignment,
        assignments: yield* a(() => this.store.assignments(e)),
        resultId: lj,
        turnId: be,
        agentId: aa,
        agentName: agf,
        text: ad.text,
        createdAt: new Date().toISOString(),
      });
      yield* a(() => this.store.update(dm, fw.plan.update, ao));
      this.publish(e);
      if (fw.plan.wake) yield* this.wake(e);
      return { accepted: true, instruction: fw.instruction };
    }
    if (tool === "channel_reply") {
      const root = tasks.find((agh) => agh.id === task.rootTaskId);
      if (!root) return yield* l(new Error("The root task is unavailable."));
      const lk = ad.messageId;
      const target = isString(lk) ? yield* a(() => this.store.message(e, lk)) : null;
      const kn = (yield* a(() => this.store.message(e, channelResultId(assignment)))) !== null;
      const dn = c<{ accepted: false; reason: string } | { accepted: true; plan: RPC; instruction: string }>(
        "replyPlan",
        {
          args: ad,
          agentId: aa,
          channelId: e,
          task,
          tasks,
          root,
          target,
          resultPosted: kn,
          eligible: this.eligibleMembers(dm),
          senderName: this.memberName(aa),
          replyId: `${CHANNEL_REPLY_ID_PREFIX}${ap()}`,
          answerId: ap(),
          turnId: be,
          createdAt: new Date().toISOString(),
        },
      );
      if (!dn.accepted) {
        ba.warn("A channel reply was refused.", { channelId: e, agentId: aa });
        return dn;
      }
      yield* a(() => this.store.update(dm, { tasks: dn.plan.tasks, messages: dn.plan.messages }, ao));
      this.publish(e);
      yield* this.wake(e);
      return { accepted: true, messageId: dn.plan.messageId, instruction: dn.instruction };
    }
    if (tool === "channel_forget_memory") {
      const { memoryId: eu, text: xs } = c<{ memoryId: string; text: string }>("forgetMemoryArgs", {
        memoryId: isString(ad.memoryId) ? ad.memoryId : null,
        text: isString(ad.text) ? ad.text : null,
      });
      if (!eu && !xs.trim()) return yield* l(new Error("Provide the memoryId of the memory."));
      const xt = yield* a(
        () =>
          (eu !== "" && this.memories.delete(e, eu)) || (xs.trim() !== "" && deleteMemoryByText(this.memories, e, xs)),
      );
      if (!xt) return { accepted: false, reason: dw({ kind: "forgetNoMatch", hasMemoryId: Boolean(eu) }) };
      this.hooks.memoriesChanged?.(e);
      return { accepted: true };
    }
    if (tool === "channel_remember") {
      const ll = c<{ action: string; textLength: number | null }>("rememberValidation", {
        text: isString(ad.text) ? ad.text : null,
        limit: INPUT_LIMITS.agentMemoryText,
      });
      if (ll.action === "failMissing") return yield* l(new Error("Provide the memory text."));
      const aaw = isString(ad.text) ? ad.text : "";
      if (ll.action === "failTooLong")
        return {
          accepted: false,
          reason: dw({ kind: "rememberTooLong", limit: INPUT_LIMITS.agentMemoryText, length: aaw.length }),
        };
      yield* a(() =>
        this.memories.saveAutomatic(e, { text: aaw, sourceTurnId: be, commandId: `channel-memory:${ao}` }),
      );
      this.hooks.memoriesChanged?.(e);
      return { accepted: true };
    }
    if (tool !== "channel_assign" && tool !== "channel_transfer") return yield* l(new Error("Unknown channel tool."));
    const mr = (so: string, rh = so) => {
      ba.warn("A channel handoff was refused.", { channelId: e, agentId: aa, tool, reason: rh });
      return { accepted: false, reason: so };
    };
    const ri = c<HP>("handoffPre", {
      tool,
      args: ad,
      agentId: aa,
      task,
      tasks,
      channel: dm,
      agents: this.hooks.agents(),
    });
    if (ri.refusal) return mr(ri.refusal.reason, ri.refusal.logReason);
    const bf = ri.sourceMessageIds;
    if (bf.some((id) => !this.store.message(e, id)))
      return mr("A source message is unavailable. Use the ids of shared channel messages.");
    const root = tasks.find((agi) => agi.id === task.rootTaskId);
    if (!root) return yield* l(new Error("The root task is unavailable."));
    const du = ri.resources;
    for (let i = 0; i < du.length; i++) {
      const hh = du[i] ?? "none";
      if (hh.startsWith("workspace:") && isAbsolute(hh.slice(10))) du[i] = `workspace:${by(hh.slice(10))}`;
    }
    const ih = yield* a(() => this.store.messagesMentioning(e, 0, bf.slice(0, 1)));
    const eq = c<HL>("handoffPlan", {
      channelId: e,
      tool,
      agentId: aa,
      task,
      tasks,
      root,
      recipientAgentId: ri.recipientAgentId,
      taskText: ad.task,
      expectedResult: ad.expectedResult,
      sourceMessageIds: bf,
      resources: du,
      dependencies: ri.dependencies,
      sourceMessages: ih,
      agents: this.hooks.agents(),
      newTaskId: ap(),
      messageId: ap(),
      createdAt: new Date().toISOString(),
      languageRule: CHANNEL_LANGUAGE_RULE,
    });
    if (eq.kind === "refusal") return mr(eq.refusal.reason, eq.refusal.logReason);
    if (eq.kind === "limit") {
      yield* a(() => this.store.update(dm, { tasks: eq.tasks }, ao));
      this.publish(e);
      yield* this.interruptTasks(e, eq.interrupted);
      return { accepted: false, reason: eq.reason };
    }
    yield* a(() => this.store.update(dm, { tasks: eq.tasks, messages: [eq.message] }, ao));
    this.publish(e);
    yield* this.wake(e);
    return { accepted: true, taskId: eq.taskId, instruction: eq.instruction };
  }).bind(this);
  readonly #steerEffect = Effect.fn("ChannelService.steer")(function* (
    this: ChannelService,
    m: string,
    er: n0.ChannelTask,
    xu: n0.ChannelMessage,
  ): Effect.fn.Return<boolean, CE> {
    const xv = this.hooks.steer;
    if (!xv || xu.message.attachments?.length) return false;
    const az = c<CC | null>("steerAssignment", {
      assignments: yield* a(() => this.store.assignments(m)),
      task: er,
    });
    if (!az?.turnId) return false;
    const zm = az.turnId;
    const es = this.hooks.agents().find((agj) => agj.id === az.agentId);
    if (!es) return false;
    const po = yield* a(() => this.store.context(m, es.id));
    const hi = po.threadId;
    const tn = this.store.completedMessageChanges(m);
    const act = yield* a(() => this.store.tasks(m));
    let co: Effect.Success<ReturnType<n1.ChannelHistory["prepare"]>>;
    const sp = this.hooks.contextCharacters?.(es.id, hi);
    yield* this.#awaitSummary(m, sp);
    try {
      co = lq(
        yield* Effect.result(
          this.#history.prepare(
            er,
            es,
            this.hooks.agents().find((agk) => agk.id === this.store.get(m).leadAgentId),
            this.#deliveredContext(m, po, es),
            this.#peers(act, er),
            sp,
          ),
        ),
      );
    } catch {
      return false;
    }
    if ((yield* a(() => this.store.tasks(m))).find((agl) => agl.id === er.id)?.revision !== er.revision) return true;
    const pp = (yield* a(() => this.store.assignments(m))).find((agm) => agm.id === az.id);
    if (pp?.state !== "running") return false;
    yield* a(() => this.store.update(this.store.get(m), { assignments: [{ ...pp, pendingRevision: er.revision }] }));
    const pq = yield* xv(
      es.id,
      hi,
      zm,
      er.requestMessageId,
      `The user corrected this task. Apply this current request and do not present earlier work as its completion.\n\n${co.delta ?? co.text}`,
    ).pipe(Effect.mapError(l));
    if ((yield* a(() => this.store.tasks(m))).find((agn) => agn.id === er.id)?.revision !== er.revision) return true;
    const sq = (yield* a(() => this.store.assignments(m))).find((ago) => ago.id === az.id);
    if (!sq) return false;
    if (pq === "uncertain") {
      const zn = c<{ tasks: n0.ChannelTask[] }>("steerUncertainUpdate", { task: er });
      yield* a(() => this.store.update(this.store.get(m), zn));
      this.publish(m);
      return true;
    }
    const da = dv<SC>("steerCommit", {
      latest: sq,
      task: er,
      outcome: pq,
      preparedMatches: tn === this.store.completedMessageChanges(m),
      throughSequence: co.throughSequence,
      summaryVersion: co.summaryVersion,
    });
    yield* a(() => this.store.update(this.store.get(m), { assignments: [da.assignment], tasks: da.tasks }));
    if (da.accepted) {
      const pr = yield* a(() => this.store.database.activeProviderSession(hi, es.provider));
      if (pr)
        yield* a(() =>
          this.#acceptContext(
            m,
            es.id,
            pr.externalSessionId,
            da.assignment.throughSequence,
            da.assignment.summaryVersion,
            { channelFacts: co.channelFacts, channelMemories: co.channelMemories },
          ),
        );
    }
    if (da.pendingOutcome) yield* this.complete(m, az.turnId, da.pendingOutcome);
    this.publish(m);
    return da.accepted;
  });
  private readonly interruptTasks = Effect.fn("ChannelService.interruptTasks")(function* (
    this: ChannelService,
    aw: string,
    acu: n0.ChannelTask[],
    xw: { staleOnly?: boolean } = {},
  ): Effect.fn.Return<void, CE> {
    for (const lm of yield* a(() => this.store.assignments(aw))) {
      const agp = acu.find((agq) => agq.id === lm.taskId);
      const ln = c<{
        action: "skip" | "interrupt" | "delivery" | "none";
        reset: boolean;
        complete: boolean;
        pendingOutcome: string | null;
        assignment: CC;
      }>("interruptPlan", { assignment: lm, task: agp ?? null, staleOnly: xw.staleOnly === true });
      if (ln.action === "skip") continue;
      const o = ln.assignment;
      if (ln.reset) yield* a(() => this.store.update(this.store.get(aw), { assignments: [o] }));
      if (ln.complete && ln.pendingOutcome && o.turnId) {
        yield* this.complete(aw, o.turnId, ln.pendingOutcome);
        continue;
      }
      if (o.turnId) {
        const lo = this.#csSetHas("deletedChannels", aw) ? this.waitForAssignmentTerminal(aw, o.id) : null;
        const ff = this.hooks.interrupt(
          o.agentId,
          o.turnId,
          (yield* a(() => this.store.context(aw, o.agentId))).threadId,
        );
        if (lo)
          yield* Effect.gen({ self: this }, function* () {
            yield* Effect.raceFirst(ff, lo);
          }).pipe(
            Effect.ensuring(
              Effect.sync(() => {
                this.resolveAssignmentTerminal(o.id);
              }),
            ),
          );
        else yield* ff;
      } else if (o.deliveryId) {
        const to = this.mailbox.getDelivery(o.deliveryId);
        if (to?.delivery.status === "queued") {
          const ps = o.deliveryId;
          yield* this.mailbox.cancel(o.agentId, ps).pipe(Effect.mapError(l));
          yield* a(() => this.store.update(this.store.get(aw), { assignments: [{ ...o, state: "interrupted" }] }));
          yield* this.#releaseHeldAgents([o.agentId]);
        }
      }
    }
  }).bind(this);
  private requireMember(xx: n0.Channel, pt: string): void {
    if (!xx.members.some((zo) => zo.agentId === pt) || !this.hooks.agents().some((acv) => acv.id === pt))
      throw new Error(st("error.backend.channelMemberRequired"));
  }
  private waitForAssignmentTerminal(rj: string, bn: string): Effect.Effect<void, CE> {
    return Effect.gen({ self: this }, function* () {
      const hy = (yield* a(() => this.store.assignments(rj))).find((agr) => agr.id === bn);
      if (!hy || !g(hy)) return;
      yield* Effect.callback<void>((zp) => {
        const pu = () => zp(Effect.void);
        const gt = this.#assignmentTerminalWaiters.get(bn) ?? new Set<() => void>();
        gt.add(pu);
        this.#assignmentTerminalWaiters.set(bn, gt);
        return Effect.sync(() => {
          gt.delete(pu);
          if (gt.size === 0) this.#assignmentTerminalWaiters.delete(bn);
        });
      });
    });
  }
  private resolveAssignmentTerminal(fg: string): void {
    const pv = this.#assignmentTerminalWaiters.get(fg);
    if (!pv) return;
    this.#assignmentTerminalWaiters.delete(fg);
    for (const xy of pv) xy();
  }
  private message(
    rk: string,
    taskId: string | null,
    author: n0.ChannelMessage["author"],
    text: string,
    id: string = ap(),
    tp?: string,
  ): n0.ChannelMessage {
    return c<n0.ChannelMessage>("channelMessage", {
      id,
      channelId: rk,
      taskId,
      author,
      text,
      createdAt: new Date().toISOString(),
      itemType: tp ?? null,
    });
  }
  listMemories(kg: string): n0.ChannelMemory[] {
    this.store.get(kg);
    return this.memories.list(kg);
  }
  createMemory(ms: n0.CreateChannelMemoryInput): n0.ChannelMemory {
    this.store.get(ms.channelId);
    const zq = this.memories.createManual(ms.channelId, ms.text);
    this.hooks.memoriesChanged?.(ms.channelId);
    return zq;
  }
  updateMemory(kh: n0.UpdateChannelMemoryInput): n0.ChannelMemory {
    this.store.get(kh.channelId);
    const zr = this.memories.updateManual(kh.channelId, kh.memoryId, kh.text);
    this.hooks.memoriesChanged?.(kh.channelId);
    return zr;
  }
  deleteMemory(mt: n0.DeleteChannelMemoryInput): void {
    this.store.get(mt.channelId);
    if (!this.memories.delete(mt.channelId, mt.memoryId)) throw new Error(st("error.backend.memoryGone"));
    this.hooks.memoriesChanged?.(mt.channelId);
  }
  clearMemories(fx: string): void {
    this.store.get(fx);
    if (this.memories.clear(fx) > 0) this.hooks.memoriesChanged?.(fx);
  }
  withdrawRequests(ki: string, tq: ReadonlySet<string>): void {
    const gu = this.store.assignments(ki);
    const db: Record<string, string | null> = {};
    for (const xz of gu)
      if (xz.deliveryId) db[xz.id] = this.mailbox.getDelivery(xz.deliveryId)?.delivery.status ?? null;
    c<{ pendingTaskIds: string[] }>("withdrawPending", {
      requestedIds: [...tq],
      assignments: gu,
      deliveryStatuses: db,
      tasks: this.store.tasks(ki),
    });
  }
  private publish(fy: string): void {
    this.hooks.changed(fy, this.store.get(fy).revision);
    this.#syncQueueHolds(fy);
  }
  #syncQueueHolds(cp: string): void {
    const mu = c<string>("activeAssignmentsKey", {
      assignments: this.store.assignmentsInStates(cp, h),
    });
    const lp = this.#csMapGet<string>("activeAssignments", cp) ?? "";
    if (lp === mu) return;
    const ya = c<{ notifyChannelIds: string[] }>("syncQueueHolds", {
      previous: lp,
      active: mu,
      sep,
      assignments: this.store.assignments(cp),
      channels: this.store
        .ids()
        .filter((id) => id !== cp)
        .map((id) => ({ channelId: id, tasks: this.store.tasksInStates(id, ["queued"]) })),
    });
    this.#csMapSet("activeAssignments", cp, mu);
    this.hooks.queueHoldChanged?.();
    for (const id of ya.notifyChannelIds) this.hooks.changed(id, this.store.get(id).revision);
  }
  readonly stop = Effect.fn("ChannelService.stop")(function* (this: ChannelService): Effect.fn.Return<void, CE> {
    this.#stopped = true;
    yield* Fiber.awaitAll([
      ...this.#events,
      ...this.#pumps.values(),
      ...this.#interrupts.values(),
      ...this.#commandFibers.values(),
    ]);
    yield* Scope.close(this.#scope, Exit.void);
  }, Effect.uninterruptible).bind(this);
}
function cq(rl: unknown): { timedOut: boolean; usedTool: boolean } {
  return c<{ timedOut: boolean; usedTool: boolean }>("routingErrorMatch", {
    isError: rl instanceof Error,
    message: rl instanceof Error ? rl.message : "",
    timeoutText: st("error.agent.profileTimedOut"),
    toolUseText: st("error.agent.profileToolUse"),
  });
}
function hb(acw: unknown): boolean {
  return cq(acw).timedOut;
}
function hc(acx: unknown): boolean {
  return cq(acx).usedTool;
}
export function channelLeadFailureText(rm: CauseCode): string | null {
  const key = c<
    | "error.backend.channelLeadBusy"
    | "error.backend.channelLeadOffline"
    | "error.backend.channelLeadSignIn"
    | "error.backend.channelLeadModelGone"
    | "error.backend.channelLeadRefused"
    | "error.backend.channelLeadNotPermitted"
    | "error.backend.channelLeadBilling"
    | "error.backend.channelLeadUsageLimit"
    | "error.backend.channelLeadBlocked"
    | "error.backend.channelRoutingTooLong"
    | "error.backend.channelLeadTimedOut"
    | "error.backend.channelLeadNoAnswer"
    | "error.backend.channelLeadProviderError"
    | "error.backend.channelLeadStopped"
    | null
  >("leadFailureKey", { causeCode: rm });
  return key === null ? null : st(key);
}
function ex(mv: unknown): string | null {
  const gv = mv instanceof Error;
  const aax = gv ? matchingSourceKeys(mv.message) : [];
  return c<string | null>("routingFailureText", {
    isError: gv,
    isFixed: gv && isFixedSourceText(mv.message),
    hasProfileKey: aax.some((key) => key.startsWith("error.agent.profile")),
    hasBackendKey: aax.some((key) => key.startsWith("error.backend.")),
    message: gv ? mv.message : "",
    leadFailedText: st("error.backend.channelLeadFailed"),
  });
}
const kd = (text: string, value: string): boolean => c<boolean>("holdsKeyToken", { text, value, minLength: 8 });
export const channelResultId = (hz: Pick<CC, "id" | "taskRevision">): string =>
  c<string>("channelResultId", { id: hz.id, revision: hz.taskRevision });
const km = (pw: CC, turnId: string): string => c<string>("lateResultId", { resultId: channelResultId(pw), turnId });
const gx = (ags: n0.ChannelTask): boolean => c<boolean>("terminal", { state: ags.state });
const h: readonly CC["state"][] = ["starting", "running", "queued"];
const g = (px: CC): boolean => c<boolean>("activeAssignment", { state: px.state });
function active(assignments: CC[], agentId: string | null = null): CC[] {
  return rules<number[]>("activeAssignments", {
    agentId,
    assignments: assignments.map((item) => ({ agentId: item.agentId, state: item.state })),
  }).flatMap((position) => assignments[position] ?? []);
}
type TaskCommand =
  | { refusal: keyof typeof TASK_REFUSALS }
  | { refusal: null; action: "cancel"; family: number[] }
  | { refusal: null; action: "reassign" | "transition" };
const TASK_REFUSALS = {
  notFound: "error.backend.channelTaskNotFound",
  complete: "error.backend.channelTaskComplete",
  notStopped: "error.backend.channelTaskNotStopped",
  selectAgent: "error.backend.channelSelectAgent",
} as const;
function by(py: string): string {
  try {
    return realpathSync.native(py);
  } catch (mw) {
    if (!(mw instanceof Error) || !("code" in mw) || mw.code !== "ENOENT") throw mw;
    const sr = dirname(py);
    if (sr === py) return normalize(py);
    return join(by(sr), basename(py));
  }
}
