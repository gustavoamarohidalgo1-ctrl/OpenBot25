import type { RecorderSession, RecordingFrameSize } from "./browser-recorder-types";

import { randomUUID } from "node:crypto";
import { mkdir, open, rm } from "node:fs/promises";
import { join } from "node:path";
import type { BrowserEnvironment, BrowserRecordingArtifact } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Deferred, Effect, Result, Schema, Semaphore } from "effect";
import { BrowserWindow, type WebContents } from "electron";
import { type BrowserOperationError, browserCall, browserFailure, browserSync } from "./browser-effects";
import{nativeInlineAdapter}from"./native-request";const native=nativeInlineAdapter("browser-recorder","openbot_native_browser_recorder_v1").required;
import { isRecorderTabCapture, RECORDER_ORIGIN } from "./browser-recorder-permission";
import { runCauseEffect } from "./effect-boundary";
import { bridgeValue } from "./rust-backend";

const z = 5 * 60 * 1_000;
const A = 100 * 1024 * 1024;
const B = A - 10 * 1024 * 1024;
const C = 2;
const D = 200 * 1024 * 1024;
const E = Schema.Literals(["requested", "duration-limit", "size-limit", "tab-closed", "error"]);
const F = Schema.Struct({ durationMs: Schema.Number, reason: E, error: Schema.optional(Schema.NullOr(Schema.String)) });
const G = Schema.Struct({ __openbotRecorderError: Schema.Literal(true), name: Schema.String, message: Schema.String });
export function recordingFrameSize(a: BrowserEnvironment): RecordingFrameSize {
  const { mode: b, width: c, height: d, deviceScaleFactor: e } = a.viewport;
  return native.recordingFrameSizeNative({ mode: b, width: c, height: d, deviceScaleFactor: e });
}
const releaseRecorderState = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "browserRecorderState.drop", instance });
  } catch {
    return;
  }
});

type RecorderStatePayload = {
  instance?: number;
  id?: number;
  tabId?: string;
  artifact?: BrowserRecordingArtifact;
  name?: string;
  message?: string;
  activeIds?: string[];
  maxConcurrent?: number;
  maxRecordingBytes?: number;
  maxAggregateBytes?: number;
};

function recorderState(op: string, payload: RecorderStatePayload = {}) {
  const encoded = JSON.parse(JSON.stringify({ op: `browserRecorderState.${op}`, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return bridgeValue(encoded);
}

function createRecorderState(owner: BrowserRecorder): number {
  const created = recorderState("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseRecorderState.register(owner, created.instance);
  return created.instance;
}

export class BrowserRecorder {
  readonly #bridge = createRecorderState(this);
  readonly #f: string;
  readonly #a = new Map<string, RecorderSession>();
  readonly #d: (tabId: string, recording: boolean) => void;
  readonly #j: number;
  readonly #b: number;
  readonly #e: number;
  constructor(
    a: string,
    c: (tabId: string, recording: boolean) => void,
    g: {
      maxRecordingMs?: number | undefined;
      maxConcurrentRecordings?: number | undefined;
      maxAggregateBytes?: number | undefined;
    } = {},
  ) {
    this.#f = a;
    this.#d = c;
    this.#j = g.maxRecordingMs ?? z;
    this.#b = g.maxConcurrentRecordings ?? C;
    this.#e = g.maxAggregateBytes ?? D;
  }
  #rCall(op: string, payload: RecorderStatePayload = {}) {
    return recorderState(op, { instance: this.#bridge, ...payload });
  }
  isRecording(b: string): boolean {
    return this.#a.get(b)?.stoppedReason === null;
  }
  allowsTabCapture(a: WebContents, b: string, c: Parameters<typeof isRecorderTabCapture>[1]): boolean {
    if (!isRecorderTabCapture(b, c, this.#rCall("captureHas", { id: a.id }) === true)) return false;
    this.#rCall("captureRevoke", { id: a.id });
    return true;
  }
  readonly start = Effect.fn("BrowserRecorder.start")(function* (
    this: BrowserRecorder,
    u: string,
    v: WebContents,
    w: RecordingFrameSize,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const x = this.#a.get(u);
    if (x) {
      const a = x.finalizing;
      if (!a) return yield* browserFailure(new Error("This browser tab already has a recording."));
      yield* Deferred.await(a).pipe(Effect.ignore);
    }
    if (this.#rCall("completedHas", { tabId: u }) === true)
      return yield* browserFailure(
        new Error("Retrieve the completed recording with recording_stop before starting another recording."),
      );
    let y = false;
    return yield* Effect.gen({ self: this }, function* () {
      yield* browserSync(() => this.#m(u));
      y = true;
      if (v.isDestroyed()) return yield* browserFailure(new Error("Browser tab was closed."));
      this.#rCall("errorDelete", { tabId: u });
      yield* browserCall(() => mkdir(this.#f, { recursive: true }));
      const q = Date.now();
      const r = join(
        this.#f,
        `openbot-browser-${new Date(q).toISOString().replace(/[:.]/g, "-")}-${randomUUID().slice(0, 8)}.webm`,
      );
      let s = false;
      let t: BrowserWindow | undefined;
      yield* Effect.acquireUseRelease(
        browserCall(() => open(r, "wx", 0o600)),
        (p) =>
          Effect.gen({ self: this }, function* () {
            const l = `openbot-recorder-${randomUUID()}`;
            const m = yield* Effect.gen({ self: this }, function* () {
              return yield* browserSync(
                () =>
                  new BrowserWindow({
                    show: false,
                    width: 1,
                    height: 1,
                    webPreferences: {
                      sandbox: true,
                      contextIsolation: true,
                      nodeIntegration: false,
                      backgroundThrottling: false,
                      webSecurity: true,
                      partition: l,
                    },
                  }),
              );
            }).pipe(
              Effect.catch((b) =>
                Effect.gen({ self: this }, function* () {
                  const a = b.cause;
                  return yield* browserFailure(a);
                }),
              ),
            );
            t = m;
            m.webContents.session.setPermissionCheckHandler((_webContents, a) => a === "media");
            m.webContents.session.setPermissionRequestHandler((_webContents, a, b) =>
              b(a === "media" || a === "display-capture"),
            );
            m.webContents.session.setDisplayMediaRequestHandler((_request, a) => a({ video: v.mainFrame }), {
              useSystemPicker: false,
            });
            const o: RecorderSession = {
              tabId: u,
              window: m,
              startedAt: q,
              path: r,
              file: p,
              bytes: 0,
              writeLock: Semaphore.makeUnsafe(1),
              writeError: null,
              stoppedReason: null,
              finalizing: null,
              discarding: false,
            };
            this.#a.set(u, o);
            m.on("closed", () => {
              if (this.#a.get(u) !== o) return;
              void runCauseEffect(this.#k(o, false)).catch(() => undefined);
            });
            m.webContents.on("page-title-updated", (_event, a) => {
              if (!a.startsWith("openbot-recorder:stopped:")) return;
              const b = a.slice("openbot-recorder:stopped:".length);
              o.stoppedReason = J(b);
              this.#d(u, false);
              if (o.discarding || o.finalizing) return;
              void runCauseEffect(this.#i(o, o.stoppedReason)).catch(() => undefined);
            });
            yield* Effect.gen({ self: this }, function* () {
              m.webContents.session.protocol.handle("https", async (d) => {
                const e = new URL(d.url);
                if (d.method === "POST" && e.pathname === "/chunk") {
                  const b = Buffer.from(await d.arrayBuffer());
                  const c = o.writeLock.withPermit(this.#n(o, b)).pipe(Effect.uninterruptible);
                  try {
                    await runCauseEffect(c);
                    return new Response(null, { status: 204 });
                  } catch (a) {
                    o.writeError = a instanceof Error ? a : new Error(String(a));
                    return new Response("Unable to save recording chunk.", { status: 500 });
                  }
                }
                return new Response("<!doctype html><title>openbot-recorder:ready</title>", {
                  headers: {
                    "content-type": "text/html; charset=utf-8",
                    "content-security-policy": "default-src 'none'; connect-src 'self'",
                  },
                });
              });
              yield* browserCall(() => m.loadURL(`${RECORDER_ORIGIN}/`));
              const f = v.getMediaSourceId(m.webContents);
              const g = v.id;
              if (w) this.#rCall("captureAllow", { id: g });
              const i = yield* browserCall(() => m.webContents.executeJavaScript(H(f, this.#j, w), true)).pipe(
                Effect.ensuring(Effect.sync(() => this.#rCall("captureRevoke", { id: g }))),
              );
              const k = Schema.decodeUnknownResult(G)(i);
              if (Result.isSuccess(k))
                return yield* browserFailure(new Error(`${k.success.name}: ${k.success.message}`));
              this.#d(u, true);
            }).pipe(
              Effect.catch((b) =>
                Effect.gen({ self: this }, function* () {
                  const a = b.cause;
                  return yield* browserFailure(new Error(`Unable to start browser recording: ${String(a)}`));
                }),
              ),
            );
            s = true;
          }),
        (c) =>
          Effect.gen({ self: this }, function* () {
            if (s) return;
            this.#a.delete(u);
            const b = t;
            if (b && !b.isDestroyed()) b.destroy();
            yield* browserCall(() => c.close()).pipe(Effect.catch(() => Effect.void));
            yield* browserCall(() => rm(r, { force: true })).pipe(Effect.catch(() => Effect.void));
          }),
      );
    }).pipe(
      Effect.ensuring(
        Effect.sync(() => {
          if (y) this.#rCall("releaseStarting", { tabId: u });
        }),
      ),
    );
  });
  readonly stop = Effect.fn("BrowserRecorder.stop")(function* (
    this: BrowserRecorder,
    b: string,
    d: BrowserRecordingArtifact["stoppedReason"] = "requested",
  ): Effect.fn.Return<BrowserRecordingArtifact, BrowserOperationError> {
    const rawCompleted = this.#rCall("completedTake", { tabId: b });
    if (rawCompleted !== null) {
      const artifact: BrowserRecordingArtifact = JSON.parse(JSON.stringify(rawCompleted));
      return artifact;
    }
    const rawError = this.#rCall("errorTake", { tabId: b });
    if (isDynamicRecord(rawError) && typeof rawError.message === "string") {
      const err = new Error(rawError.message);
      if (typeof rawError.name === "string") err.name = rawError.name;
      return yield* browserFailure(err);
    }
    const h = this.#a.get(b);
    if (!h) return yield* browserFailure(new Error("This browser tab is not being recorded."));
    const j = yield* this.#i(h, d);
    this.#rCall("completedDelete", { tabId: b });
    return j;
  });
  readonly discard = Effect.fn("BrowserRecorder.discard")(function* (
    this: BrowserRecorder,
    b: string,
    d: BrowserRecordingArtifact["stoppedReason"] = "tab-closed",
  ): Effect.fn.Return<void, BrowserOperationError> {
    const e = this.#a.get(b);
    if (e) {
      const a = e.finalizing;
      if (a) yield* Deferred.await(a).pipe(Effect.ignore);
      else {
        e.discarding = true;
        yield* Effect.gen({ self: this }, function* () {
          yield* browserCall(() => e.window.webContents.executeJavaScript(I(d), true));
        }).pipe(Effect.catch(() => Effect.void));
        yield* this.#k(e, true);
      }
    }
    this.#rCall("completedDelete", { tabId: b });
    this.#rCall("errorDelete", { tabId: b });
  });
  readonly destroy = Effect.fn("BrowserRecorder.destroy")(function* (
    this: BrowserRecorder,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const rawIds = this.#rCall("allTabIds", { activeIds: [...this.#a.keys()] });
    const b: string[] = Array.isArray(rawIds) ? rawIds.filter((item): item is string => typeof item === "string") : [];
    yield* Effect.forEach(b, (a) => this.discard(a, "tab-closed").pipe(Effect.exit), {
      concurrency: "unbounded",
      discard: true,
    });
    this.#rCall("clearDone");
  });
  #m(d: string): void {
    const raw = this.#rCall("reserve", {
      tabId: d,
      activeIds: [...this.#a.keys()],
      maxConcurrent: this.#b,
      maxRecordingBytes: A,
      maxAggregateBytes: this.#e,
    });
    if (!isDynamicRecord(raw) || raw.ok === true) return;
    if (raw.code === "duplicate") throw new Error("This browser tab already has a recording.");
    if (raw.code === "concurrent") throw new Error(`At most ${this.#b} browser recordings can run at the same time.`);
    throw new Error(`Browser recordings can use up to ${this.#e} bytes in total.`);
  }
  readonly #n = Effect.fn("BrowserRecorder.writeChunk")(function* (
    this: BrowserRecorder,
    b: RecorderSession,
    c: Buffer,
  ): Effect.fn.Return<void, BrowserOperationError> {
    if (b.writeError) return yield* browserFailure(b.writeError);
    if (c.length === 0) return;
    if (b.bytes + c.length > A) return yield* browserFailure(new Error("Recorder output exceeds 100 MB."));
    let d = 0;
    while (d < c.length) {
      const { bytesWritten: a } = yield* browserCall(() => b.file.write(c, d, c.length - d, null));
      if (a <= 0) return yield* browserFailure(new Error("Recorder could not write the complete video chunk."));
      d += a;
    }
    b.bytes += c.length;
  });
  readonly #i = Effect.fn("BrowserRecorder.finalizeSession")(function* (
    this: BrowserRecorder,
    e: RecorderSession,
    f: BrowserRecordingArtifact["stoppedReason"],
  ): Effect.fn.Return<BrowserRecordingArtifact, BrowserOperationError> {
    if (e.finalizing) return yield* Deferred.await(e.finalizing);
    const h = Deferred.makeUnsafe<BrowserRecordingArtifact, BrowserOperationError>();
    e.finalizing = h;
    const i = yield* Effect.exit(
      Effect.gen({ self: this }, function* () {
        const a = yield* browserCall(() => e.window.webContents.executeJavaScript(I(f), true));
        const b = Schema.decodeUnknownResult(F)(a);
        if (Result.isFailure(b)) return yield* browserFailure(new Error("Recorder returned invalid video metadata."));
        yield* e.writeLock.withPermit(Effect.void);
        if (e.writeError) return yield* browserFailure(e.writeError);
        if (b.success.error) return yield* browserFailure(new Error(`Recorder failed: ${b.success.error}`));
        if (e.bytes === 0) return yield* browserFailure(new Error("Recorder produced an empty video."));
        yield* browserCall(() => e.file.sync());
        yield* browserCall(() => e.file.close());
        const d: BrowserRecordingArtifact = {
          path: e.path,
          mimeType: "video/webm",
          bytes: e.bytes,
          durationMs: Math.max(0, b.success.durationMs),
          stoppedReason: e.stoppedReason ?? b.success.reason,
        };
        this.#rCall("completedSet", { tabId: e.tabId, artifact: d });
        return d;
      })
        .pipe(
          Effect.catch((c) =>
            Effect.gen({ self: this }, function* () {
              const a = c.cause;
              const b = a instanceof Error ? a : new Error(String(a));
              this.#rCall("errorSet", { tabId: e.tabId, name: b.name, message: b.message });
              yield* browserCall(() => e.file.close().catch(() => undefined));
              yield* browserCall(() => rm(e.path, { force: true }).catch(() => undefined));
              return yield* browserFailure(b);
            }),
          ),
        )
        .pipe(
          Effect.ensuring(
            Effect.sync(() => {
              if (this.#a.get(e.tabId) === e) this.#a.delete(e.tabId);
              if (!e.window.isDestroyed()) e.window.destroy();
              this.#d(e.tabId, false);
            }),
          ),
        )
        .pipe(Effect.uninterruptible),
    );
    yield* Deferred.done(h, i);
    return yield* i;
  }, Effect.uninterruptible);
  readonly #k = Effect.fn("BrowserRecorder.discardSession")(function* (
    this: BrowserRecorder,
    b: RecorderSession,
    c: boolean,
  ): Effect.fn.Return<void, BrowserOperationError> {
    if (this.#a.get(b.tabId) === b) this.#a.delete(b.tabId);
    yield* b.writeLock.withPermit(Effect.void);
    yield* browserCall(() => b.file.close().catch(() => undefined));
    yield* browserCall(() => rm(b.path, { force: true }).catch(() => undefined));
    if (c && !b.window.isDestroyed()) b.window.destroy();
    this.#d(b.tabId, false);
  });
}
const H = (a: string, b: number, c: RecordingFrameSize): string =>
  native.startScriptBuildNative({
      stopBytes: B,
      maxRecordingMs: b,
      sourceId: a,
      hasFrameSize: Boolean(c),
      width: c?.width ?? 0,
      height: c?.height ?? 0,
    });
const I = (a: BrowserRecordingArtifact["stoppedReason"]): string =>
  native.stopScriptNative(JSON.stringify(a));
function J(a: string): BrowserRecordingArtifact["stoppedReason"] {
  const b = native.parseStoppedReasonNative(a);
  return b === "duration-limit" || b === "size-limit" || b === "tab-closed" || b === "error" ? b : "requested";
}
