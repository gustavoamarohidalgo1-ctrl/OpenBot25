import type {
  BrowserUploadsOptions as BO,
  BrowserUploadSources as BS,
  BrowserUploadTarget as BT,
} from "./browser-uploads-types";

export type { BrowserUploadTarget } from "./browser-uploads-types";

import { createWriteStream as cw } from "node:fs";
import { chmod as ch, mkdtemp as md, mkdir as mk, rm, stat as st, writeFile as wf } from "node:fs/promises";
import { tmpdir as td } from "node:os";
import { basename as bn, join as jn } from "node:path";
import { pipeline as pl } from "node:stream/promises";
import { ATTACHMENT_LIMITS as AL } from "@openbot/contracts/input-limits";
import { isDynamicRecord as ir, type DynamicRecord as R } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger as lg, redactText as rt } from "@openbot/logging";
import { Effect as E, Fiber as F, Scope as Sc, Exit as X } from "effect";
import * as n0 from "../attachment-effects";
import type { BrowserOperationError as BE } from "../browser-effects";
import { parseBrowserToolArguments as pb } from "../browser-tools";
import { nativeDocument as nd, requireNative as rn } from "../native-request";
import type { DynamicToolCallParams as DP, DynamicToolResult as DR } from "../protocol";
import { bridgeValue as bv } from "../rust-backend";
import type { AttachmentSourceScope as AS } from "./attachment-gateway";
import { BROWSER_TAKEOVER_BLOCKS_TOOLS as BT0 } from "./prompts";

const { attachmentCall: ac, attachmentSync: ay, attachmentFailure: af } = n0;
type H = { rootId: $n; files: $s[]; sizes: $n[] };
type RO = { ok: true; id: $n } | { ok: false; error: $s };
type AO = { ok: true; rootId: $n } | { ok: false };
const SS: AS = { allowAnyReadablePath: true };
const log = lg("browser-uploads");
const SM = 5_000;
const q = <T>(op: $s, payload: R): T =>
  rn(nd<T>("json", JSON.stringify(bv({ op: `agentPromptLogic.${op}`, ...payload }))));
const U = (code: $s) => new Error(q<$s>("x98", { code }));
const rr = E.fn("BrowserUploads.removeRoot")((p: $s) =>
  ac(() => rm(p, { recursive: true, force: true })).pipe(
    E.uninterruptible,
    E.catch(() => E.void),
  ),
);
const rel = new FinalizationRegistry<$n>((instance) => {
  try {
    bv({ op: "browserUploadsState.drop", instance });
  } catch {
    return;
  }
});
function cu<T>(op: $s, payload: R = {}): T {
  const r = bv({ op: `browserUploadsState.${op}`, ...payload });
  return rn(nd<T>("json", JSON.stringify(ir(r) && "value" in r ? r.value : r)));
}
function cs(owner: BrowserUploads) {
  const c = bv({ op: "browserUploadsState.create" });
  if (!ir(c) || typeof c.instance !== "number") throw new Error("Native operation is unavailable.");
  rel.register(owner, c.instance);
  return c.instance;
}

export class BrowserUploads {
  readonly #s = cs(this);
  readonly #b: BT;
  readonly #a: BS;
  readonly #i: () => $b;
  readonly #h: (agentId: $s, threadId: $s, tabId: $s) => $b;
  #o = Sc.makeUnsafe();

  constructor(options: BO) {
    this.#b = options.browser;
    this.#a = options.attachments;
    this.#i = options.isStopping;
    this.#h = options.hasTakeover;
  }

  #c<T>(op: $s, payload: R = {}): T {
    return cu<T>(op, { instance: this.#s, ...payload });
  }

  readonly uploadFiles = E.fn("BrowserUploads.uploadFiles")(function* (
    this: BrowserUploads,
    a: $s,
    p: DP,
  ): E.fn.Return<DR> {
    return yield* this.#g(a, p).pipe(
      E.catch((f) =>
        E.sync((): DR => {
          const text = rt(f.cause instanceof Error ? f.cause.message : String(f.cause));
          log.warn("A browser upload failed.", { error: text });
          return { success: false, contentItems: [{ type: "inputText", text }] };
        }),
      ),
    );
  });

  readonly #g = E.fn("BrowserUploads.stageAndAssign")(function* (
    this: BrowserUploads,
    a: $s,
    p: DP,
  ): E.fn.Return<DR, n0.AttachmentOperationError> {
    const args = yield* ay(() => pb("upload_files", p.arguments));
    const t = args.tabId;
    const tgt = yield* this.#b.resolveUploadTarget(p).pipe(E.mapError((f) => af(f.cause)));
    return yield* E.acquireUseRelease(
      this.#a.openSources(a, args.paths, SS),
      (sources) =>
        E.gen({ self: this }, function* () {
          let root: $s | $z = null;
          let rid: $n | $z = null;
          let held: H | $z = null;
          const done: { fiber?: F.Fiber<void, BE> } = {};
          const release = () => {
            if (rid === null) return;
            this.#c("releaseReservation", { tabId: t, id: rid });
            rid = null;
          };
          return yield* E.gen({ self: this }, function* () {
            const stt = yield* ac(() => Promise.all(sources.map((s) => s.handle.stat({ bigint: true }))));
            const sz = stt.map((e) => Number(e.size));
            const now = Date.now();
            const key = q<$s | $z>("x96", {
              settledMs: SM,
              entries: stt.map((e, i) => [
                bn(sources[i]?.path ?? ""),
                e.ino === 0n,
                now - Number(e.mtimeMs),
                String(e.dev),
                String(e.ino),
                String(e.size),
                String(e.mtimeNs),
                String(e.ctimeNs),
              ]),
            });
            if (sz.some((s) => s > AL.fileBytes)) return yield* af(U("file"));
            const total = sz.reduce((s, n) => s + n, 0);
            if (total > AL.totalBytes) return yield* af(U("total"));
            yield* E.gen({ self: this }, function* () {
              held = yield* this.#k(key);
            }).pipe(E.uninterruptible);
            const rsv = yield* ay(() =>
              q<RO>("x97", {
                instance: this.#s,
                tabId: t,
                bytes: total,
                inputId: tgt.inputId,
                documentId: tgt.documentId,
                reusedRootId: held?.rootId ?? null,
              }),
            );
            if (!rsv.ok) throw new Error(rsv.error);
            rid = rsv.id;
            const active = rid;
            const files = held ? [...held.files] : [];
            if (!held) {
              let inv = false;
              yield* E.gen({ self: this }, function* () {
                root = yield* ac(() => md(jn(td(), "openbot-browser-upload-")));
                inv = this.#c<$b>("setReservationRoot", { tabId: t, id: active, root });
              }).pipe(E.uninterruptible);
              if (inv || !root) return yield* af(U("doc"));
              const rp = root;
              yield* ac(() => ch(rp, 0o700)).pipe(E.uninterruptible);
              for (const [i, source] of sources.entries()) {
                const dir = jn(rp, String(i));
                yield* ac(() => mk(dir, { mode: 0o700 })).pipe(E.uninterruptible);
                const dest = jn(dir, bn(source.path));
                const size = sz[i];
                if (size === undefined) return yield* af(U("missing"));
                if (size === 0) yield* ac(() => wf(dest, "", { flag: "wx", mode: 0o600 })).pipe(E.uninterruptible);
                else
                  yield* ac(() =>
                    pl(
                      source.handle.createReadStream({ autoClose: false, start: 0, end: size - 1 }),
                      cw(dest, { flags: "wx", mode: 0o600 }),
                    ),
                  ).pipe(E.uninterruptible);
                if ((yield* ac(() => st(dest))).size !== size) return yield* af(U("changed"));
                if ((yield* ac(() => source.handle.stat())).size !== size) return yield* af(U("changed"));
                files.push(dest);
              }
            }
            if (!this.#c<$b>("isReservationValid", { tabId: t, id: active })) return yield* af(U("doc"));
            return yield* this.#b
              .handleDynamicTool(
                { ...p, arguments: { ...args, paths: files } },
                {
                  onUploadTargetResolved: (inputId, documentId) => {
                    if (rid === null || !this.#c<$b>("isReservationValid", { tabId: t, id: rid })) throw U("staged");
                    if (this.#h(a, p.threadId, t)) {
                      this.#c("invalidateReservation", { tabId: t, id: rid });
                      throw new Error(BT0);
                    }
                    if (inputId !== tgt.inputId || documentId !== tgt.documentId) {
                      this.#c("invalidateReservation", { tabId: t, id: rid });
                      throw U("target");
                    }
                  },
                  onUploadAssigned: (inputId) => {
                    if (rid === null) throw U("staged");
                    const outcome = this.#c<AO>("assignUpload", {
                      tabId: t,
                      reservationId: rid,
                      inputId,
                      reusedRootId: held?.rootId ?? null,
                      path: root,
                      bytes: total,
                      files,
                      sizes: sz,
                      key,
                      isStopping: this.#i(),
                    });
                    if (!outcome.ok) throw U("staged");
                    root = null;
                    rid = null;
                  },
                  onUploadOperationStarted: (fiber) => {
                    done.fiber = fiber;
                  },
                },
              )
              .pipe(E.mapError((f) => af(f.cause)));
          }).pipe(
            E.ensuring(
              E.gen({ self: this }, function* () {
                const h = held;
                if (root || h) {
                  const captured = root;
                  const cleanup = E.gen({ self: this }, function* () {
                    if (h) {
                      release();
                      const path = this.#c<$s | $z>("releaseRoot", { rootId: h.rootId });
                      if (path) yield* rr(path);
                      return;
                    }
                    if (!captured || root !== captured) return;
                    root = null;
                    release();
                    yield* rr(captured);
                  });
                  if (done.fiber)
                    yield* E.forkIn(F.await(done.fiber).pipe(E.andThen(cleanup)), this.#o, {
                      startImmediately: true,
                      uninterruptible: true,
                    });
                  else yield* cleanup;
                } else release();
              }).pipe(E.orDie),
            ),
          );
        }),
      (sources) => ac(() => Promise.allSettled(sources.map((s) => s.handle.close()))).pipe(E.orDie),
    );
  });

  readonly retainTabs = E.fn("BrowserUploads.retainTabs")(function* (
    this: BrowserUploads,
    tabs: readonly { id: $s }[],
  ) {
    const paths = this.#c<$s[]>("retainTabs", { activeTabIds: tabs.map((tab) => tab.id) });
    for (const path of paths) yield* rr(path);
  });

  readonly retainDocuments = E.fn("BrowserUploads.retainDocuments")(function* (
    this: BrowserUploads,
    tabId: $s,
    activeDocumentIds: ReadonlySet<$s>,
  ) {
    const paths = this.#c<$s[]>("retainDocuments", { tabId, activeDocumentIds: [...activeDocumentIds] });
    for (const path of paths) yield* rr(path);
  });

  readonly dispose = E.fn("BrowserUploads.dispose")(function* (
    this: BrowserUploads,
  ): E.fn.Return<void, n0.AttachmentOperationError> {
    yield* Sc.close(this.#o, X.void);
    const paths = this.#c<$s[]>("dispose");
    yield* E.forEach(paths, rr, { concurrency: "unbounded" });
    this.#o = Sc.makeUnsafe();
  }, E.uninterruptible);

  readonly #k = E.fn("BrowserUploads.holdReusable")(function* (this: BrowserUploads, key: $s | $z) {
    if (key === null) return null;
    const h = this.#c<H | $z>("holdReusable", { key });
    if (!h) return null;
    const valid = yield* ac(() => Promise.all(h.files.map((f) => st(f)))).pipe(
      E.map((es) => es.every((e, i) => e.size === h.sizes[i])),
      E.catch(() => E.succeed(false)),
    );
    if (valid) return h;
    const path = this.#c<$s | $z>("evictAndReleaseRoot", { key, rootId: h.rootId });
    if (path) yield* rr(path);
    return null;
  });
}
type $s = string;
type $b = boolean;
type $n = number;
type $z = null;
