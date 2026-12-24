import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chatContextMenuItems, isBrowserViewShortcut, isCloseBrowserTabShortcut, isCollapseBrowserShortcut, isGlobalSearchShortcut, isSelectAllShortcut, isToggleDevToolsShortcut } from "../src/backend/browser-shortcuts";
import type { ChatContextMenuParams } from "../src/backend/browser-shortcuts-types";
import { nativeInlineAdapter } from "../src/backend/native-request";

const shortcutNative = nativeInlineAdapter("browser-shortcuts","openbot_native_browser_shortcuts_v1").required.shortcutNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-shortcuts-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const SHORTCUT_HITS = {
  "collapse": [0],
  "close-tab": [3, 4, 15],
  "global-search": [6],
  "select-all": [8],
  "dev-tools": [22, 24, 25],
  "view": [3, 9, 11, 12, 13, 14, 15, 16, 18, 19],
};

const CHAT_MENUS = [
  [{"kind":"edit","action":"undo","enabled":true},{"kind":"edit","action":"redo","enabled":false},{"kind":"separator"},{"kind":"edit","action":"cut","enabled":true},{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"paste","enabled":false},{"kind":"edit","action":"pasteAndMatchStyle","enabled":false},{"kind":"edit","action":"delete","enabled":true},{"kind":"separator"},{"kind":"edit","action":"selectAll","enabled":false}],
  [{"kind":"edit","action":"undo","enabled":true},{"kind":"edit","action":"redo","enabled":false},{"kind":"separator"},{"kind":"edit","action":"cut","enabled":true},{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"paste","enabled":false},{"kind":"edit","action":"delete","enabled":true},{"kind":"separator"},{"kind":"edit","action":"selectAll","enabled":false}],
  [{"kind":"copy-link"},{"kind":"separator"},{"kind":"spelling","suggestion":"the"},{"kind":"spelling","suggestion":"teh"},{"kind":"separator"},{"kind":"edit","action":"undo","enabled":true},{"kind":"edit","action":"redo","enabled":false},{"kind":"separator"},{"kind":"edit","action":"cut","enabled":true},{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"paste","enabled":false},{"kind":"edit","action":"delete","enabled":true},{"kind":"separator"},{"kind":"edit","action":"selectAll","enabled":false}],
  [{"kind":"edit","action":"undo","enabled":true},{"kind":"edit","action":"redo","enabled":false},{"kind":"separator"},{"kind":"edit","action":"cut","enabled":true},{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"paste","enabled":false},{"kind":"edit","action":"delete","enabled":true},{"kind":"separator"},{"kind":"edit","action":"selectAll","enabled":false}],
  [{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"selectAll","enabled":true}],
  [],
  [{"kind":"copy-link"},{"kind":"copy-image"},{"kind":"separator"},{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"selectAll","enabled":true}],
  [{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"selectAll","enabled":true}],
  [{"kind":"copy-link"}],
  [{"kind":"edit","action":"copy","enabled":true},{"kind":"edit","action":"selectAll","enabled":true}],
];

function check(name: string, run: () => unknown, expected: unknown): void {
  results.push({ name, pass: JSON.stringify(run()) === JSON.stringify(expected) });
}

interface ShortcutCase {
  readonly type?: string;
  readonly key: string;
  readonly control?: boolean;
  readonly meta?: boolean;
  readonly alt?: boolean;
  readonly shift?: boolean;
  readonly mac?: boolean;
}

function shortcutInput(entry: ShortcutCase) {
  return {
    type: entry.type ?? "keyDown",
    key: entry.key,
    control: entry.control ?? false,
    meta: entry.meta ?? false,
    alt: entry.alt ?? false,
    shift: entry.shift ?? false,
  };
}

const shortcutCases: readonly ShortcutCase[] = [
  { key: "Escape" },
  { key: "escape" },
  { key: "Escape", shift: true },
  { key: "w", control: true },
  { key: "W", meta: true },
  { key: "w", control: true, shift: true },
  { key: "k", meta: true },
  { key: "K", control: true, alt: true },
  { key: "a", control: true },
  { key: "Tab", control: true },
  { key: "Tab", control: true, meta: true },
  { key: "PageUp", control: true, shift: true },
  { key: "PageDown", control: true, shift: true },
  { key: "t", meta: true, mac: true },
  { key: "t", control: true },
  { key: "w", meta: true, mac: true },
  { key: "1", meta: true, mac: true },
  { key: "0", meta: true, mac: true },
  { key: "[", control: true },
  { key: "ArrowLeft", meta: true, alt: true, mac: true },
  { key: "ArrowLeft", meta: true, alt: true },
  { key: "ArrowRight", control: true, alt: true },
  { key: "F12" },
  { key: "f12", control: true },
  { key: "i", control: true, alt: true },
  { key: "i", control: true, shift: true },
  { key: "i", control: true, alt: true, shift: true },
  { key: "Escape", type: "keyUp" },
];
for (const [index, entry] of shortcutCases.entries()) {
  const input = shortcutInput(entry);
  check(`collapse-${index}`, () => isCollapseBrowserShortcut(input), SHORTCUT_HITS["collapse"].includes(index));
  check(`close-tab-${index}`, () => isCloseBrowserTabShortcut(input), SHORTCUT_HITS["close-tab"].includes(index));
  check(`global-search-${index}`, () => isGlobalSearchShortcut(input), SHORTCUT_HITS["global-search"].includes(index));
  check(`select-all-${index}`, () => isSelectAllShortcut(input), SHORTCUT_HITS["select-all"].includes(index));
  check(`dev-tools-${index}`, () => isToggleDevToolsShortcut(input), SHORTCUT_HITS["dev-tools"].includes(index));
  check(`view-${index}`, () => isBrowserViewShortcut(input, entry.mac ?? false), SHORTCUT_HITS["view"].includes(index));
}

function chatParams(partial: Partial<ChatContextMenuParams>): ChatContextMenuParams {
  return {
    selectionText: "",
    isEditable: false,
    linkURL: "",
    mediaType: "",
    hasImageContents: false,
    misspelledWord: "",
    dictionarySuggestions: [],
    editFlags: {
      canUndo: false,
      canRedo: false,
      canCut: false,
      canCopy: false,
      canPaste: false,
      canDelete: false,
      canSelectAll: false,
    },
    pasteAndMatchStyle: false,
    ...partial,
  };
}

const allFlags = {
  canUndo: true,
  canRedo: false,
  canCut: true,
  canCopy: true,
  canPaste: false,
  canDelete: true,
  canSelectAll: false,
};

const chatCases: ChatContextMenuParams[] = [
  chatParams({ isEditable: true, editFlags: allFlags, pasteAndMatchStyle: true }),
  chatParams({ isEditable: true, editFlags: allFlags }),
  chatParams({
    isEditable: true,
    editFlags: allFlags,
    misspelledWord: "teh",
    dictionarySuggestions: ["the", "teh"],
    linkURL: "https://example.com",
  }),
  chatParams({ isEditable: true, editFlags: allFlags, misspelledWord: "teh" }),
  chatParams({ selectionText: "hello" }),
  chatParams({ selectionText: "   " }),
  chatParams({ selectionText: "hi", linkURL: "https://x.test", mediaType: "image", hasImageContents: true }),
  chatParams({ mediaType: "image", hasImageContents: false, selectionText: "hi" }),
  chatParams({ linkURL: "https://x.test" }),
  chatParams({ selectionText: "café" }),
];
for (const [index, params] of chatCases.entries()) {
  check(`chat-menu-${index}`, () => chatContextMenuItems(params), CHAT_MENUS[index]);
}

results.push({
  name: "direct-shortcut",
  pass:
    shortcutNative("collapse", shortcutInput({ key: "Escape" }), false) === true &&
    shortcutNative("collapse", shortcutInput({ key: "escape" }), false) === false &&
    shortcutNative("view", shortcutInput({ key: "t", meta: true }), true) === true,
});

results.push({
  name: "spanish-key-and-selection",
  pass:
    shortcutNative("collapse", shortcutInput({ key: "ñ" }), false) === false &&
    JSON.stringify(chatContextMenuItems(chatParams({ selectionText: "canción “ñ” 😀" }))) ===
      JSON.stringify(chatContextMenuItems(chatParams({ selectionText: "hello" }))),
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-shortcuts case(s) differ. See ${join(outDir, "report.json")}`);
}
