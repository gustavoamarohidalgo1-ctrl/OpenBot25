import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserUnsentTextOps = nativeInlineAdapter("browser-unsent-text","openbot_native_browser_unsent_text_v1").required;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-unsent-text-native-e2e");

function libraryFile():
  | "openbot_browser_unsent_text.dll"
  | "libopenbot_browser_unsent_text.dylib"
  | "libopenbot_browser_unsent_text.so" {
  if (process.platform === "win32") return "openbot_browser_unsent_text.dll";
  if (process.platform === "darwin") return "libopenbot_browser_unsent_text.dylib";
  return "libopenbot_browser_unsent_text.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const EXPECTED_HELD = `(element) => {
  const role = element.getAttribute("role") ?? "";
  if (role === "searchbox" || role === "combobox" || element.closest("[role=search], search")) return false;
  const text = element.isContentEditable
    ? element.textContent
    : element.localName === "textarea" || (element.localName === "input" && /^(?:text|email|url|tel|number)$/.test(element.type))
      ? element.value
      : "";
  return typeof text === "string" && text.replace(/[\\s\\u200b\\ufeff]/g, "") !== "";
}`;

const EXPECTED_WATCH = `(() => {
  if (globalThis.openbotUserEdits) return;
  const edited = new Set();
  globalThis.openbotUserEdits = edited;
  addEventListener("input", (event) => {
    if (event.isTrusted) edited.add(event.composedPath()[0]);
  }, true);
  addEventListener("keydown", (event) => {
    const target = event.composedPath()[0];
    if (event.isTrusted && event.key === "Enter" && target?.localName === "input") edited.delete(target);
  }, true);
  addEventListener("submit", (event) => {
    for (const element of edited) if (event.target.contains(element)) edited.delete(element);
  }, true);
})()`;

function directChecks(): void {
  check("held-and-watch-scripts", () => {
    assert.strictEqual(browserUnsentTextOps.heldTextFunctionNative(), EXPECTED_HELD);
    assert.strictEqual(browserUnsentTextOps.watchEditsScriptNative(), EXPECTED_WATCH);
  });
  check("edited-and-frame-scripts", () => {
    const expectedEdited = `(() => {
  const heldText = ${EXPECTED_HELD};
  const edited = globalThis.openbotUserEdits;
  if (!edited) return false;
  for (const element of edited) {
    if (!element.isConnected) {
      edited.delete(element);
      continue;
    }
    if (heldText(element)) return true;
  }
  return false;
})()`;
    assert.strictEqual(browserUnsentTextOps.editedTextScriptNative(EXPECTED_HELD), expectedEdited);
    const expectedFrame = `(() => {
  const heldText = ${EXPECTED_HELD};
  for (const element of document.querySelectorAll("input, textarea")) {
    if (element.value !== element.defaultValue && heldText(element)) return true;
  }
  return document.body !== null && (document.designMode === "on" || document.body.isContentEditable) && heldText(document.body);
})()`;
    assert.strictEqual(browserUnsentTextOps.frameTextScriptNative(EXPECTED_HELD), expectedFrame);
  });
  check("any-held", () => {
    assert.strictEqual(browserUnsentTextOps.anyHeldNative([false, false]), false);
    assert.strictEqual(browserUnsentTextOps.anyHeldNative([false, true]), true);
    assert.strictEqual(browserUnsentTextOps.anyHeldNative([]), false);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_UNSENT_TEXT_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser unsent text library not found at ${libraryPath}`);

  directChecks();

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
