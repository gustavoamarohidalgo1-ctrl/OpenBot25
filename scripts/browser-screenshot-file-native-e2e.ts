import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const withNoteItemsNative = (text: string, items: readonly object[]) => {
  const result = nativeAdapter("agent/browser-screenshot-file")({ op: "withNoteItems", text, items });
  return Array.isArray(result?.items) ? result.items[0] : undefined;
};

const imageDataNative = nativeAdapter("agent/browser-screenshot-file").api.imageDataNative;
const savedNoteNative = nativeAdapter("agent/browser-screenshot-file").api.savedNoteNative;
const screenshotFileNameNative = nativeAdapter("agent/browser-screenshot-file").api.screenshotFileNameNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-screenshot-file-native-e2e");

function libraryFile():
  | "openbot_browser_screenshot_file.dll"
  | "libopenbot_browser_screenshot_file.dylib"
  | "libopenbot_browser_screenshot_file.so" {
  if (process.platform === "win32") return "openbot_browser_screenshot_file.dll";
  if (process.platform === "darwin") return "libopenbot_browser_screenshot_file.dylib";
  return "libopenbot_browser_screenshot_file.so";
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

function directChecks(): void {
  check("image-data", () => {
    assert.deepStrictEqual(
      imageDataNative([
        { type: "inputText", text: "x" },
        { type: "inputImage", imageUrl: "data:image/png;base64,QUJD" },
      ]),
      { extension: "png", data: "QUJD" },
    );
    assert.strictEqual(imageDataNative([{ type: "inputImage", imageUrl: "data:image/gif;base64,QQ==" }]), null);
    assert.strictEqual(imageDataNative([]), null);
  });
  check("name-and-notes", () => {
    assert.strictEqual(
      screenshotFileNameNative({ isoDash: "2026-01-02T03-04-05-006Z", uuid8: "abcd1234", extension: "jpeg" }),
      "screenshot-2026-01-02T03-04-05-006Z-abcd1234.jpg",
    );
    assert.strictEqual(screenshotFileNameNative({ isoDash: "t", uuid8: "u", extension: "png" }), "screenshot-t-u.png");
    assert.deepStrictEqual(withNoteItemsNative("note", [{ type: "inputText", text: "old" }]), {
      type: "inputText",
      text: "note",
    });
    assert.strictEqual(
      savedNoteNative("/ws/browser-screenshots/x.png"),
      "Saved as /ws/browser-screenshots/x.png. To show it to the user, pass this path to openbot.attach_files_to_response.",
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_SCREENSHOT_FILE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser screenshot file library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_BROWSER_SCREENSHOT_FILE_DISABLED = "1";
  const disabledUndefined =
    imageDataNative([]) === undefined &&
    screenshotFileNameNative({ isoDash: "t", uuid8: "u", extension: "png" }) === undefined &&
    withNoteItemsNative("n", []) === undefined &&
    savedNoteNative("/x") === undefined;
  delete process.env.OPENBOT_BROWSER_SCREENSHOT_FILE_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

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
