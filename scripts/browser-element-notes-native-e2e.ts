import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { BrowserElementNote } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../src/backend/native-request";

const notesNative = nativeInlineAdapter("browser-element-notes", "openbot_native_browser_element_notes_v1");
const applyEventsNative = (events: readonly object[], notes: readonly BrowserElementNote[], limit: number) =>
  notesNative.decode("applyEventsNative", { op: "applyEvents", events, notes, limit });
const pagePinsNative = (url: string, notes: readonly BrowserElementNote[]) =>
  notesNative.decode("pagePinsNative", { op: "pagePins", url, notes });

const pageUrlNative = nativeInlineAdapter("browser-element-notes","openbot_native_browser_element_notes_v1").required.pageUrlNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-element-notes-native-e2e");

function libraryFile():
  | "openbot_browser_element_notes.dll"
  | "libopenbot_browser_element_notes.dylib"
  | "libopenbot_browser_element_notes.so" {
  if (process.platform === "win32") return "openbot_browser_element_notes.dll";
  if (process.platform === "darwin") return "libopenbot_browser_element_notes.dylib";
  return "libopenbot_browser_element_notes.so";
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

function note(id: string, overrides: Partial<BrowserElementNote> = {}): BrowserElementNote {
  return {
    id,
    text: `text-${id}`,
    url: "https://example.com/page",
    label: `label-${id}`,
    selector: `#${id}`,
    html: `<div>${id}</div>`,
    elementText: `el-${id}`,
    source: "picker",
    ...overrides,
  };
}

function directChecks(): void {
  check("page-url", () => {
    assert.strictEqual(pageUrlNative("https://example.com/path#frag", 100), "https://example.com/path");
    assert.strictEqual(pageUrlNative("https://example.com/path", 100), "https://example.com/path");
    assert.strictEqual(pageUrlNative("https://example.com/very/long/path", 10), "https://ex");
    assert.strictEqual(pageUrlNative("ab😀cd", 3), "ab");
  });
  check("spanish-note", () => {
    const spanish = note("n1", { text: "canción “ñ” 😀", label: "Año\u00a0nuevo" });
    assert.deepStrictEqual(applyEventsNative([{ kind: "save", note: spanish }], [], 10), {
      notes: [spanish],
      stopped: false,
    });
    assert.deepStrictEqual(pagePinsNative("https://example.com/page", [spanish]), [
      { id: "n1", number: 1, text: "canción “ñ” 😀", selector: "#n1" },
    ]);
  });
  check("page-pins", () => {
    const notes = [note("n1"), note("n2", { url: "https://other.example/" }), note("n3")];
    assert.deepStrictEqual(pagePinsNative("https://example.com/page", notes), [
      { id: "n1", number: 1, text: "text-n1", selector: "#n1" },
      { id: "n3", number: 3, text: "text-n3", selector: "#n3" },
    ]);
    assert.deepStrictEqual(pagePinsNative("https://example.com/page", []), []);
  });
  check("apply-events-save-remove-stop", () => {
    const result = applyEventsNative(
      [
        { kind: "save", note: note("n2") },
        { kind: "remove", id: "n1" },
        { kind: "save", note: note("n3") },
        { kind: "stop" },
      ],
      [note("n1")],
      10,
    );
    assert.deepStrictEqual(result, {
      notes: [note("n2"), note("n3")],
      stopped: true,
    });
  });
  check("apply-events-replace-and-limit", () => {
    const result = applyEventsNative(
      [
        { kind: "save", note: note("n1", { text: "updated" }) },
        { kind: "save", note: note("n2") },
      ],
      [note("n1")],
      1,
    );
    assert.deepStrictEqual(result, {
      notes: [note("n1", { text: "updated" })],
      stopped: false,
    });
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_ELEMENT_NOTES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser element notes library not found at ${libraryPath}`);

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
