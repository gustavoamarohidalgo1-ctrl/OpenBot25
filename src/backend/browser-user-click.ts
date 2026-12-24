import { Effect } from "effect";
import {
  automationContextId,
  frameAutomationContextId,
  recordValue,
  type SendCommand,
  stringValue,
} from "./browser-cdp-values";
import { browserScript } from "./native-browser-script";
import { nativeAdapter } from "./native-request";
import { stepText, USER_BROWSING_TEXT_CHARACTERS } from "./user-browsing-log";

export const CLICK_READ_TIMEOUT_MS = 1_000;
const native = nativeAdapter("browser-user-click").required;
const FRAME_GLOBAL = native.clickFrameGlobalNative();
const TAKE_FRAME = `(() => { const frame = globalThis.${FRAME_GLOBAL}; globalThis.${FRAME_GLOBAL} = null; return frame; })()`;

export const readClickTarget = Effect.fn("Browser.readClickTarget")(function* (
  send: SendCommand,
  sessionOf: (frameId: string) => string | undefined,
  x: number,
  y: number,
  inPage: boolean,
) {
  let sessionId: string | undefined;
  let contextId = yield* automationContextId(send);
  let point = inPage ? { x, y } : null;
  for (let depth = 0; !native.depthExceededNative(depth); depth += 1) {
    const rounded = point && native.roundPointNative(point.x, point.y);
    const expression = browserScript(
      "userClick",
      JSON.stringify(rounded),
      !inPage,
      FRAME_GLOBAL,
      USER_BROWSING_TEXT_CHARACTERS * 2,
    );
    const read = yield* send("Runtime.evaluate", { expression, contextId, returnByValue: true }, sessionId);
    const decision = native.clickTargetDecision(recordValue(read.result)?.value);
    if (decision.kind === "none") return null;
    if (decision.kind === "target") {
      const role = stepText(decision.role);
      const name = stepText(decision.name);
      return role ? { role, ...(name ? { name } : {}) } : null;
    }
    const taken = yield* send(
      "Runtime.evaluate",
      { expression: TAKE_FRAME, contextId, returnByValue: false },
      sessionId,
    );
    const objectId = stringValue(recordValue(taken.result)?.objectId);
    if (!objectId) return null;
    const { node } = yield* send("DOM.describeNode", { objectId }, sessionId);
    yield* send("Runtime.releaseObject", { objectId }, sessionId).pipe(Effect.ignore);
    const frameId = stringValue(recordValue(node)?.frameId);
    if (!frameId) return null;
    const inFrame = point && native.framePointNative(point.x, point.y, decision.frameLeft, decision.frameTop);
    const frameSession = sessionOf(frameId);
    if (frameSession === undefined) {
      contextId = yield* frameAutomationContextId(send, frameId, sessionId);
      point = inFrame;
    } else {
      sessionId = frameSession;
      contextId = yield* automationContextId(send, sessionId);
      point = inPage ? inFrame : { x, y };
    }
  }
  return null;
});
