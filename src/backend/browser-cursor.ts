import { isOneOf } from "@openbot/contracts/runtime-values";
import { BROWSER_VIEW_CURSORS, type BrowserViewCursor } from "@openbot/contracts/team-protocol/browser-view-v1";
import { nativeLibrary, requireNative } from "./native-request";

const native = nativeLibrary("browser-cursor");

export function browserViewCursor(electronType: string): BrowserViewCursor {
  const cursor = requireNative(native.select("text", { op: "viewCursor", electronType }));
  return isOneOf(BROWSER_VIEW_CURSORS, cursor) ? cursor : "default";
}
