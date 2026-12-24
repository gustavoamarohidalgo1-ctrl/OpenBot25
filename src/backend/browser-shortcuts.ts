import type { BrowserShortcutInput, ChatContextMenuItem, ChatContextMenuParams } from "./browser-shortcuts-types";
export type { ChatEditAction } from "./browser-shortcuts-types";
import { browserScript } from "./native-browser-script";
import { nativeInlineAdapter } from "./native-request";

const { shortcutNative, chatMenu } = nativeInlineAdapter(
  "browser-shortcuts",
  "openbot_native_browser_shortcuts_v1",
).required;

const shortcut =
  (kind: Parameters<typeof shortcutNative>[0]) =>
  (input: BrowserShortcutInput, mac = false) =>
    shortcutNative(kind, input, mac);

export const isCollapseBrowserShortcut = shortcut("collapse");
export const isCloseBrowserTabShortcut = shortcut("closeTab");
export const isGlobalSearchShortcut = shortcut("globalSearch");
export const isBrowserViewShortcut = shortcut("view");
export const isSelectAllShortcut = shortcut("selectAll");
export const isToggleDevToolsShortcut = shortcut("devTools");
export const chatContextMenuItems: (params: ChatContextMenuParams) => ChatContextMenuItem[] = chatMenu;
export const EDITABLE_FOCUS_SCRIPT = browserScript("editableFocus", browserScript("shadowHostNames"));
