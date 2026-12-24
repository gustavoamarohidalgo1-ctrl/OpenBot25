import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { modifierMask, textKeyParams } from "../src/backend/browser-cdp-input";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import { rustRules } from "../src/backend/rust-logic";

interface ShortcutStep {
  readonly change: string;
  readonly event: { readonly windowsVirtualKeyCode: number };
}

const rules = rustRules("connectionRules");
const shortcut = (keys: string, platform: string) =>
  snapshotReply("snapshotShortcut", "shortcutPlan", { shortcut: keys, platform });

function plan(keys: string, platform: string) {
  const reply = shortcut(keys, platform);
  if ("error" in reply) throw new Error(reply.error);
  return reply.plan;
}

function refusal(keys: string, platform: string): string | null {
  const reply = shortcut(keys, platform);
  return "error" in reply ? reply.error : null;
}

const heldKeyCodes = (keys: string, platform: string) =>
  rules<readonly ShortcutStep[]>("shortcutEvents", plan(keys, platform))
    .filter((step) => step.change === "press")
    .map((step) => step.event.windowsVirtualKeyCode);

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-cdp-input-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "modifier-mask",
    run: () => modifierMask(["ctrl", "shift", "Alt"]),
    expected: 11,
  },
  {
    name: "normalize-modifier",
    run: () => plan("ctrl+a", "linux").modifierNames,
    expected: ["Control"],
  },
  {
    name: "normalize-modifier-unknown",
    run: () => refusal("bogus+a", "linux"),
    expected: "Invalid browser shortcut: bogus+a",
  },
  {
    name: "shifted-letter",
    run: () => plan("shift+a", "linux").keyInfo.key,
    expected: "A",
  },
  {
    name: "shifted-digit-keeps-key",
    run: () => plan("shift+7", "linux").keyInfo.key,
    expected: "7",
  },
  {
    name: "modifier-key-code",
    run: () => heldKeyCodes("control+a", "linux")[0],
    expected: 17,
  },
  {
    name: "layout-modifier",
    run: () => heldKeyCodes("MeTa+a", "darwin")[0],
    expected: 91,
  },
  {
    name: "layout-unmapped-modifier",
    run: () => refusal("fn+a", "linux"),
    expected: "Invalid browser shortcut: fn+a",
  },
  {
    name: "layout-mac-arrow",
    run: () => plan("ArrowUp", "darwin").keyInfo,
    expected: { key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38, nativeVirtualKeyCode: 126 },
  },
  {
    name: "layout-linux-arrow",
    run: () => plan("ArrowUp", "linux").keyInfo,
    expected: { key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38 },
  },
  {
    name: "layout-function-key",
    run: () => plan("F24", "win32").keyInfo,
    expected: { key: "F24", code: "F24", windowsVirtualKeyCode: 135 },
  },
  {
    name: "layout-enter",
    run: () => plan("Enter", "linux"),
    expected: {
      modifierNames: [],
      keyInfo: { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 },
      modifiers: 0,
      character: "\r",
    },
  },
  {
    name: "printable-key-code",
    run: () => textKeyParams(["a"])[0]?.windowsVirtualKeyCode,
    expected: 65,
  },
  {
    name: "printable-key-code-letter",
    run: () => textKeyParams(["z"])[0]?.windowsVirtualKeyCode,
    expected: 90,
  },
  {
    name: "text-key-params",
    run: () => textKeyParams(["A"]),
    expected: [{ code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 8 }],
  },
  {
    name: "text-key-params-unknown",
    run: () => textKeyParams(["\u00e9", "🌍"]),
    expected: [{ code: "Unidentified" }, { code: "Unidentified" }],
  },
  {
    name: "layout-punctuation",
    run: () => textKeyParams(["?"]),
    expected: [{ code: "Slash", windowsVirtualKeyCode: 191, modifiers: 8 }],
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
