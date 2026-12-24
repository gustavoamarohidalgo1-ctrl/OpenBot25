import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { snapshotReply } from "../src/backend/browser-snapshot-native";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "browser-shortcut-native-e2e");
mkdirSync(outDir, { recursive: true });

const withoutNullCharacter = ({ character, ...plan }: DynamicRecord) =>
  character === null ? plan : { ...plan, character };

interface Case {
  readonly name: string;
  readonly shortcut: string;
  readonly platform: string;
}

const shortcuts: Case[] = [
  { name: "control c", shortcut: "Control+C", platform: "linux" },
  { name: "cmd shift p darwin", shortcut: "cmd+shift+p", platform: "darwin" },
  { name: "shift a", shortcut: "Shift+A", platform: "linux" },
  { name: "shift one", shortcut: "Shift+1", platform: "linux" },
  { name: "enter", shortcut: "Enter", platform: "linux" },
  { name: "escape alias", shortcut: "esc", platform: "linux" },
  { name: "f5", shortcut: "F5", platform: "linux" },
  { name: "f24", shortcut: "f24", platform: "darwin" },
  { name: "space alias", shortcut: "Space", platform: "linux" },
  { name: "single letter", shortcut: "a", platform: "linux" },
  { name: "single upper", shortcut: "A", platform: "linux" },
  { name: "single digit", shortcut: "1", platform: "linux" },
  { name: "multi char word", shortcut: "ab", platform: "linux" },
  { name: "control backquote", shortcut: "Control+`", platform: "linux" },
  { name: "meta arrowup darwin", shortcut: "Meta+ArrowUp", platform: "darwin" },
  { name: "meta arrowup linux", shortcut: "Meta+ArrowUp", platform: "linux" },
  { name: "control home darwin", shortcut: "Control+Home", platform: "darwin" },
  { name: "alt tab", shortcut: "Alt+Tab", platform: "linux" },
  { name: "shift alone", shortcut: "Shift", platform: "linux" },
  { name: "empty", shortcut: "", platform: "linux" },
  { name: "spaces only", shortcut: "   ", platform: "linux" },
  { name: "plus only", shortcut: "+", platform: "linux" },
  { name: "trailing plus", shortcut: "Control+", platform: "linux" },
  { name: "too many parts", shortcut: "Control+Shift+Alt+Meta+A+B", platform: "linux" },
  { name: "bad modifier", shortcut: "Hyper+A", platform: "linux" },
  { name: "bad key chars", shortcut: "Control+Bad Key!", platform: "linux" },
  { name: "unicode key", shortcut: "Control+é", platform: "linux" },
  { name: "long key", shortcut: `Control+${"a".repeat(21)}`, platform: "linux" },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "control c":
    '{"plan":{"modifierNames":["Control"],"keyInfo":{"key":"C","code":"KeyC","windowsVirtualKeyCode":67},"modifiers":2,"character":"C"}}',
  "cmd shift p darwin":
    '{"plan":{"modifierNames":["Meta","Shift"],"keyInfo":{"key":"p","code":"KeyP","windowsVirtualKeyCode":80},"modifiers":12,"character":"p"}}',
  "shift a":
    '{"plan":{"modifierNames":["Shift"],"keyInfo":{"key":"A","code":"KeyA","windowsVirtualKeyCode":65},"modifiers":8,"character":"A"}}',
  "shift one":
    '{"plan":{"modifierNames":["Shift"],"keyInfo":{"key":"1","code":"1","windowsVirtualKeyCode":49},"modifiers":8}}',
  enter:
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"Enter","code":"Enter","windowsVirtualKeyCode":13},"modifiers":0,"character":"\\r"}}',
  "escape alias":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"Escape","code":"Escape","windowsVirtualKeyCode":27},"modifiers":0}}',
  f5: '{"plan":{"modifierNames":[],"keyInfo":{"key":"F5","code":"F5","windowsVirtualKeyCode":116},"modifiers":0}}',
  f24: '{"plan":{"modifierNames":[],"keyInfo":{"key":"F24","code":"F24","windowsVirtualKeyCode":135},"modifiers":0}}',
  "space alias":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":" ","code":"Space","windowsVirtualKeyCode":32},"modifiers":0,"character":" "}}',
  "single letter":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"a","code":"KeyA","windowsVirtualKeyCode":65},"modifiers":0,"character":"a"}}',
  "single upper":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"A","code":"KeyA","windowsVirtualKeyCode":65},"modifiers":0,"character":"A"}}',
  "single digit":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"1","code":"1","windowsVirtualKeyCode":49},"modifiers":0,"character":"1"}}',
  "multi char word": '{"plan":{"modifierNames":[],"keyInfo":{"key":"ab","code":"ab"},"modifiers":0}}',
  "control backquote":
    '{"plan":{"modifierNames":["Control"],"keyInfo":{"key":"`","code":"`","windowsVirtualKeyCode":192},"modifiers":2,"character":"`"}}',
  "meta arrowup darwin":
    '{"plan":{"modifierNames":["Meta"],"keyInfo":{"key":"ArrowUp","code":"ArrowUp","windowsVirtualKeyCode":38,"nativeVirtualKeyCode":126},"modifiers":4}}',
  "meta arrowup linux":
    '{"plan":{"modifierNames":["Meta"],"keyInfo":{"key":"ArrowUp","code":"ArrowUp","windowsVirtualKeyCode":38},"modifiers":4}}',
  "control home darwin":
    '{"plan":{"modifierNames":["Control"],"keyInfo":{"key":"Home","code":"Home","windowsVirtualKeyCode":36,"nativeVirtualKeyCode":115},"modifiers":2}}',
  "alt tab":
    '{"plan":{"modifierNames":["Alt"],"keyInfo":{"key":"Tab","code":"Tab","windowsVirtualKeyCode":9},"modifiers":1}}',
  "shift alone":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"Shift","code":"ShiftLeft","windowsVirtualKeyCode":16},"modifiers":0}}',
  empty: '{"error":"Invalid browser shortcut."}',
  "spaces only": '{"error":"Invalid browser shortcut."}',
  "plus only": '{"error":"Invalid browser shortcut."}',
  "trailing plus":
    '{"plan":{"modifierNames":[],"keyInfo":{"key":"Control","code":"ControlLeft","windowsVirtualKeyCode":17},"modifiers":0}}',
  "too many parts": '{"error":"Invalid browser shortcut."}',
  "bad modifier": '{"error":"Invalid browser shortcut: Hyper+A"}',
  "bad key chars": '{"error":"Unsupported browser key: Bad Key!"}',
  "unicode key": '{"error":"Unsupported browser key: é"}',
  "long key": '{"error":"Unsupported browser key: aaaaaaaaaaaaaaaaaaaaa"}',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

const cases = shortcuts.map(({ name, shortcut, platform }) => ({
  name,
  check: () => {
    const reply = snapshotReply("snapshotShortcut", "shortcutPlan", { shortcut, platform });
    const answer = "error" in reply ? { error: reply.error } : { plan: withoutNullCharacter(reply.plan) };
    assert.equal(outcome(() => answer), EXPECTED[name]);
  },
}));

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
