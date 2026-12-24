import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect, Option } from "effect";
import type { PointerPoint, TextChecks, TextKeyParams } from "./browser-cdp-input-types";
export type { PointerPathRandoms, PointerPoint } from "./browser-cdp-input-types";
import type { SendCommand } from "./browser-cdp-values";
import { type BrowserOperationError, browserFailure } from "./browser-effects";
import { snapshotReply } from "./browser-snapshot-native";
import { nativeInlineAdapter, requireNative } from "./native-request";
import { rustRules } from "./rust-logic";

type ShortcutStep =
  | { change: "press"; event: DynamicRecord; release: DynamicRecord }
  | { change: "release" | "none"; event: DynamicRecord; release: null };

const rules = rustRules("connectionRules");
const native = nativeInlineAdapter("browser-cdp-input", "openbot_native_browser_cdp_input_v1");
const POINTER_PATH_MOVE_WAIT = "100 millis";

export const dispatchPointerMove = Effect.fn("Browser.dispatchPointerMove")(function* (
  send: SendCommand,
  from: PointerPoint | undefined,
  to: PointerPoint,
  modifiers: number,
  sessionId?: string,
) {
  const move = (point: PointerPoint) =>
    send("Input.dispatchMouseEvent", { type: "mouseMoved", ...point, modifiers }, sessionId);
  const path = snapshotReply("snapshotPointerPath", "pointerPath", {
    args: {
      from: from ?? null,
      to,
      angle: Math.random() * 2 * Math.PI,
      length: 24 + Math.random() * 24,
      bend: (Math.random() - 0.5) * 0.2,
    },
  });
  const target = path.pop() ?? to;
  for (const point of path) {
    const acknowledged = yield* move(point).pipe(Effect.timeoutOption(POINTER_PATH_MOVE_WAIT));
    if (Option.isNone(acknowledged)) break;
  }
  yield* move(target);
});

const pressHold = () => Effect.sleep(30 + Math.floor(Math.random() * 30));

const pressAndRelease = (
  press: Effect.Effect<unknown, BrowserOperationError>,
  release: () => ReturnType<SendCommand>,
) =>
  Effect.suspend(() => {
    let released = false;
    return Effect.gen(function* () {
      yield* press;
      yield* release();
      released = true;
    }).pipe(Effect.ensuring(Effect.suspend(() => (released ? Effect.void : release().pipe(Effect.ignore)))));
  });

export const dispatchMouseClick = Effect.fn("Browser.dispatchMouseClick")(function* (
  send: SendCommand,
  coordinates: PointerPoint,
  button: "left" | "middle" | "right",
  totalClicks: number,
  modifiers: number,
  sessionId?: string,
  from?: PointerPoint,
) {
  yield* dispatchPointerMove(send, from, coordinates, modifiers, sessionId);
  for (let clickCount = 1; clickCount <= totalClicks; clickCount += 1) {
    const event = (type: string) =>
      send("Input.dispatchMouseEvent", { type, ...coordinates, button, clickCount, modifiers }, sessionId);
    yield* pressAndRelease(event("mousePressed").pipe(Effect.flatMap(pressHold)), () => event("mouseReleased"));
  }
});

export const dispatchShortcut = Effect.fn("Browser.dispatchShortcut")(function* (
  send: SendCommand,
  shortcut: string,
  sessionId?: string,
) {
  const reply = snapshotReply("snapshotShortcut", "shortcutPlan", { shortcut, platform: process.platform });
  if ("error" in reply) return yield* Effect.fail(browserFailure(new Error(reply.error)));
  const steps = rules<ShortcutStep[]>("shortcutEvents", reply.plan);
  const held: DynamicRecord[] = [];
  yield* Effect.gen(function* () {
    for (const step of steps) {
      yield* send("Input.dispatchKeyEvent", step.event, sessionId);
      if (step.change === "press") held.push(step.release);
      else if (step.change === "release") held.pop();
    }
  }).pipe(
    Effect.ensuring(
      Effect.suspend(() =>
        Effect.forEach([...held].reverse(), (release: DynamicRecord) =>
          send("Input.dispatchKeyEvent", release, sessionId).pipe(Effect.ignore),
        ),
      ),
    ),
  );
});

const MAX_KEYED_TEXT = 128;
const EDITOR_COMPLETED_TEXT = /[\n\r([{'"`<]/;

export const dispatchText = Effect.fn("Browser.dispatchText")(function* (
  send: SendCommand,
  text: string,
  sessionId?: string,
  checks: TextChecks = {},
) {
  if (text.length === 0 || text.length > MAX_KEYED_TEXT || EDITOR_COMPLETED_TEXT.test(text)) {
    yield* send("Input.insertText", { text }, sessionId);
    return;
  }
  yield* dispatchKeyedText(send, text, sessionId, checks);
});

export const dispatchKeyedText = Effect.fn("Browser.dispatchKeyedText")(function* (
  send: SendCommand,
  text: string,
  sessionId?: string,
  checks: TextChecks = {},
) {
  const characters = [...text];
  let typed = 0;
  const beforePiece = Effect.suspend(() =>
    typed > 0 && checks.beforeNext ? checks.beforeNext(typed, characters.length) : Effect.void,
  );
  const insert = Effect.fnUntraced(function* (piece: string) {
    yield* beforePiece;
    yield* send("Input.insertText", { text: piece }, sessionId);
    typed += [...piece].length;
  });
  let keyed = false;
  for (const run of snapshotReply("snapshotKeyedText", "keyedTextRuns", { text })) {
    if (run.type === "insert") {
      yield* insert(run.text);
      continue;
    }
    yield* beforePiece;
    if (!keyed && run.index > 0 && checks.saveText) yield* checks.saveText;
    yield* dispatchTextKey(send, run.char, sessionId, run);
    typed += 1;
    if (!keyed && checks.keyArrived && !(yield* checks.keyArrived)) {
      yield* insert(characters.slice(run.index).join(""));
      return;
    }
    keyed = true;
  }
});

export const textKeyParams = (characters: readonly string[]) =>
  snapshotReply("snapshotKeyParams", "textKeyParams", { items: characters });

export const dispatchTextKey = Effect.fn("Browser.dispatchTextKey")(function* (
  send: SendCommand,
  character: string,
  sessionId?: string,
  precomputed?: TextKeyParams,
) {
  const { code, windowsVirtualKeyCode, modifiers = 0 } = precomputed ?? requireNative(textKeyParams([character])[0]);
  const key = { key: character, code, ...(windowsVirtualKeyCode === undefined ? {} : { windowsVirtualKeyCode, modifiers }) };
  const event = (type: string, typedText: object) =>
    send("Input.dispatchKeyEvent", { type, ...key, ...typedText }, sessionId);
  const typedText = { text: character, unmodifiedText: character };
  yield* pressAndRelease(
    event("rawKeyDown", typedText).pipe(Effect.flatMap(() => event("char", typedText))),
    () => event("keyUp", {}),
  );
});

export const modifierMask = (values: string[]) => Number(native.required.modifierMask(values));

export const viewportEvent = (kind: "key" | "mouse", fields: object): DynamicRecord =>
  requireNative(native({ op: "viewportEvent", kind, ...fields }));
