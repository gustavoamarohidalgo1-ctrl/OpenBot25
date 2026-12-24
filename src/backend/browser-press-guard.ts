import { Effect } from "effect";
import { type CdpResult, recordValue, type SendCommand, stringValue } from "./browser-cdp-values";
import type { BrowserOperationError } from "./browser-effects";
import { browserScript } from "./native-browser-script";
import { nativeAdapter } from "./native-request";

const native = nativeAdapter("browser-press-guard").required;
const GUARD_SCRIPT = browserScript("pressGuard");

export const guardedPress = Effect.fn("Browser.guardedPress")(function* (
  send: SendCommand,
  backendNodeId: number,
  executionContextId: number | undefined,
  sessionId: string | undefined,
  press: Effect.Effect<void, BrowserOperationError>,
): Effect.fn.Return<string | undefined, BrowserOperationError> {
  const release = (objectId: string) =>
    send("Runtime.releaseObject", native.releaseParamsNative(objectId), sessionId).pipe(Effect.ignore);
  const install = Effect.gen(function* () {
    if (executionContextId === undefined) return "";
    const node = yield* send(
      "DOM.resolveNode",
      native.resolveParamsNative(backendNodeId, executionContextId),
      sessionId,
    );
    const objectId = stringValue(recordValue(node.object)?.objectId);
    if (!objectId) return "";
    const reply = yield* send(
      "Runtime.callFunctionOn",
      native.installParamsNative(objectId, GUARD_SCRIPT),
      sessionId,
    ).pipe(Effect.ensuring(release(objectId)));
    return reply.exceptionDetails ? "" : stringValue(recordValue(reply.result)?.objectId);
  });
  const guard = yield* install.pipe(Effect.catch(() => Effect.succeed("")));
  if (!guard) {
    yield* press;
    return undefined;
  }
  let stopped = false;
  const stop = Effect.suspend(() => {
    stopped = true;
    return send("Runtime.callFunctionOn", native.stopParamsNative(guard), sessionId);
  }).pipe(
    Effect.map((reply: CdpResult) => stringValue(recordValue(reply.result)?.value) || undefined),
    Effect.catch(() => Effect.succeed(undefined)),
  );
  return yield* press.pipe(
    Effect.andThen(stop),
    Effect.ensuring(Effect.suspend(() => (stopped ? Effect.void : Effect.asVoid(stop))).pipe(Effect.andThen(release(guard)))),
  );
});
