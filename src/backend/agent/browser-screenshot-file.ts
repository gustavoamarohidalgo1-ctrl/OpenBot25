import { randomUUID } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createOpenBotLogger, toLogValue } from "@openbot/logging";
import { Effect } from "effect";
import { parseBrowserToolCall } from "../browser-tools";
import { nativeAdapter } from "../native-request";
import type { DynamicToolResult } from "../protocol";

const logger = createOpenBotLogger("browser-screenshot-file");
const native = nativeAdapter("agent/browser-screenshot-file").required;

const withNote = (result: DynamicToolResult, text: string): DynamicToolResult => ({
  ...result,
  contentItems: [{ type: "inputText", text }, ...result.contentItems],
});

function savesFile(input: unknown): boolean {
  try {
    const { tool, args } = parseBrowserToolCall("screenshot", input);
    return tool === "screenshot" && args.save === true;
  } catch {
    return false;
  }
}

export const saveBrowserScreenshot = Effect.fn("saveBrowserScreenshot")(function* (
  workspace: () => string,
  input: unknown,
  result: DynamicToolResult,
) {
  if (!result.success || !savesFile(input)) return result;
  const image = native.imageDataNative(result.contentItems);
  if (!image) return withNote(result, "The image was not saved as a file.");
  return yield* Effect.tryPromise(async () => {
    const folder = join(workspace(), "browser-screenshots");
    const name = native.screenshotFileNameNative({
      isoDash: new Date().toISOString().replace(/[:.]/g, "-"),
      uuid8: randomUUID().slice(0, 8),
      extension: image.extension,
    });
    const path = join(folder, name);
    await mkdir(folder, { recursive: true, mode: 0o700 });
    await writeFile(path, Buffer.from(image.data, "base64"), { flag: "wx", mode: 0o600 });
    return withNote(result, native.savedNoteNative(path));
  }).pipe(
    Effect.catch((error) =>
      Effect.sync(() => {
        logger.warn("Could not save a browser screenshot.", { error: toLogValue(error.cause) });
        return withNote(
          result,
          "The image was not saved as a file: the workspace folder cannot be written.",
        );
      }),
    ),
  );
});
