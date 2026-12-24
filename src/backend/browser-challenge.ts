import type { BrowserChallenge } from "@openbot/contracts/ipc";
import { Effect, Option } from "effect";
import type { WebContents } from "electron";
import {
  automationContextId,
  frameIds,
  isFiniteNumber,
  numberValue,
  recordValue,
  type SendCommand,
  stringValue,
} from "./browser-cdp-values";
import type { DetectedChallenge } from "./browser-challenge-types";
export type { DetectedChallenge } from "./browser-challenge-types";
import { browserScript } from "./native-browser-script";
import { nativeAdapter, requireNative } from "./native-request";

export const CHALLENGE_WAIT_MS = 15_000;
export const CHALLENGE_POLL_MS = 1_000;
export const CHALLENGE_CLICK_WAIT_MS = 6_000;
export const TURNSTILE_SELF_PASS_MS = 3_000;
const DETECT_TIMEOUT_MS = 1_000;
const DETECT_SCRIPT = browserScript("detectChallenge");
const MAX_FRAMES = 12;
const native = nativeAdapter("browser-challenge");

const frameBox = Effect.fnUntraced(function* (send: SendCommand, frameId: string) {
  const backendNodeId = numberValue((yield* send("DOM.getFrameOwner", { frameId })).backendNodeId);
  if (!backendNodeId) return null;
  const node = recordValue((yield* send("DOM.describeNode", { backendNodeId })).node);
  const attributes = Array.isArray(node?.attributes) ? node.attributes.map(stringValue) : [];
  const source = attributes.find((_, index) => index % 2 === 1 && attributes[index - 1] === "src") ?? "";
  if (!/challenges\.cloudflare\.com/.test(source)) return null;
  const border = recordValue((yield* send("DOM.getBoxModel", { backendNodeId })).model)?.border;
  const corners = Array.isArray(border) ? border.filter(isFiniteNumber).slice(0, 8) : [];
  if (corners.length < 8) return null;
  const xs = corners.filter((_, index) => index % 2 === 0);
  const ys = corners.filter((_, index) => index % 2 === 1);
  const left = Math.min(...xs);
  const top = Math.min(...ys);
  return { left, top, width: Math.max(...xs) - left, height: Math.max(...ys) - top };
});

const turnstileFrameBox = Effect.fn("Browser.turnstileFrameBox")(function* (
  send: SendCommand,
  frames: readonly string[],
) {
  const children = frameIds(yield* send("Page.getFrameTree", {})).slice(1);
  for (const frameId of [...new Set([...children, ...frames])].slice(0, MAX_FRAMES)) {
    const box = yield* frameBox(send, frameId).pipe(Effect.catch(() => Effect.succeed(null)));
    if (box && box.width > 20 && box.height > 20) return box;
  }
  return null;
});

export const detectChallenge = Effect.fn("Browser.detectChallenge")(function* (
  contents: WebContents,
  send: SendCommand,
  frames: readonly string[] = [],
) {
  if (contents.isDestroyed() || !/^https?:\/\//.test(contents.getURL())) return null;
  return yield* Effect.gen(function* () {
    const contextId = yield* automationContextId(send);
    const reply = yield* send("Runtime.evaluate", { expression: DETECT_SCRIPT, contextId, returnByValue: true });
    const value = recordValue(recordValue(reply.result)?.value);
    const detected: DetectedChallenge | null = requireNative(
      native.decode("readChallengeNative", { op: "readChallenge", value: value ?? null }),
    );
    if (value?.turnstileField !== true || !detected || detected.puzzle) return detected;
    const box = yield* turnstileFrameBox(send, frames);
    if (!box) return detected.signal === "turnstile-field" ? null : detected;
    const viewport = recordValue(value.viewport);
    const checkbox = requireNative(
      native.nullableShape(
        {
          op: "widgetCheckbox",
          ...box,
          viewportWidth: numberValue(viewport?.width),
          viewportHeight: numberValue(viewport?.height),
        },
        { x: "number", y: "number" },
      ),
    );
    return { ...detected, checkbox };
  }).pipe(
    Effect.timeoutOption(DETECT_TIMEOUT_MS),
    Effect.map(Option.getOrNull),
    Effect.catch(() => Effect.succeed(null)),
  );
});

export const httpSignInChallenge = (): BrowserChallenge => ({
  vendor: "http-sign-in",
  status: "needs-user",
  waitedMs: 0,
  next: "The site asks for a username and password in its own sign-in prompt, not in the page, so the page has no fields to fill. Call request_takeover: the user types them in the sign-in box of the browser. Never ask for them in chat. In a routine run, report the sign-in requirement.",
});
