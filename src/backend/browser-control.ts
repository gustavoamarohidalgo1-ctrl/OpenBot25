import { BROWSER_CONTROL_ACTIONS, BROWSER_CONTROL_DETAIL_ACTIONS } from "@openbot/contracts/ipc";
import type { BrowserToolCall } from "./browser-tools";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-control", "openbot_native_browser_control_v1").required;

export const controlSessionId = native.browserControlSessionIdNative;

export function browserControlAction({ tool, args }: BrowserToolCall) {
  const action = native.controlAction(
    tool,
    tool === "navigate" ? (args.direction ?? null) : null,
    tool === "act" ? args.action.type : null,
  );
  return requireNative(BROWSER_CONTROL_ACTIONS.find((known) => known === action));
}

export function browserControlDetailAction(tool: string) {
  const action = native.detailAction(tool);
  return BROWSER_CONTROL_DETAIL_ACTIONS.find((known) => known === action);
}
