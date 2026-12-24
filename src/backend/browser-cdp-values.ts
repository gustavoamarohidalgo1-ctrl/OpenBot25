import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { CdpResult, SendCommand } from "./browser-cdp-values-types";
export type { CdpResult, SendCommand } from "./browser-cdp-values-types";
import { frameRootId } from "./browser-cdp-values-native";
export { clamp, exceptionDescription, frameIds } from "./browser-cdp-values-native";
import { type BrowserOperationError, browserFailure } from "./browser-effects";
import { nativeAdapter } from "./native-request";

const { deadlinePassedNative } = nativeAdapter("before-deadline").required;
const AUTOMATION_WORLD_NAME = "openbot-browser-automation";

export function assertBeforeDeadline(deadline: number | undefined): void {
  if (deadlinePassedNative(Date.now(), deadline ?? null)) throw new Error("Browser wait condition timed out.");
}

const failureIncludes = ({ cause }: BrowserOperationError, text: string) =>
  cause instanceof Error && cause.message.includes(text);

export const isSessionGone = (failure: BrowserOperationError) =>
  failureIncludes(failure, "Session with given id not found");

export const isFrameGone = (failure: BrowserOperationError) =>
  isSessionGone(failure) || failureIncludes(failure, "Frame with the given frameId is not found");

export const skipGoneFrame =
  <B>(sessionId: string | undefined, fallback: B) =>
  <A, R>(read: Effect.Effect<A, BrowserOperationError, R>): Effect.Effect<A | B, BrowserOperationError, R> =>
    sessionId === undefined ? read : read.pipe(Effect.catchIf(isFrameGone, () => Effect.succeed(fallback)));

export const automationContextId = Effect.fn("Browser.automationContextId")(function* (
  send: SendCommand,
  sessionId?: string,
) {
  const frameId = frameRootId(yield* send("Page.getFrameTree", {}, sessionId));
  if (!frameId) return yield* Effect.fail(browserFailure(new Error("The browser automation world has no frame.")));
  return yield* frameAutomationContextId(send, frameId, sessionId);
});

export const frameAutomationContextId = Effect.fn("Browser.frameAutomationContextId")(function* (
  send: SendCommand,
  frameId: string,
  sessionId?: string,
) {
  const world = yield* send(
    "Page.createIsolatedWorld",
    { frameId, worldName: AUTOMATION_WORLD_NAME, grantUniveralAccess: false },
    sessionId,
  );
  const contextId = numberValue(world.executionContextId);
  if (!contextId) return yield* Effect.fail(browserFailure(new Error("The browser automation world is unavailable.")));
  return contextId;
});

export const isRecord = (value: unknown): value is CdpResult => isDynamicRecord(value);
export const recordValue = (value: unknown) => (isRecord(value) ? value : undefined);
export const stringValue = (value: unknown) => (isString(value) ? value : "");
export const isFiniteNumber = (value: unknown): value is number => Number.isFinite(value);
export const numberValue = (value: unknown) => (isFiniteNumber(value) ? value : 0);
