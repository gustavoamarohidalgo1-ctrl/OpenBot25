import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { loadAvatarFile } from "../src/backend/agent/avatar-file";
import { nativeAdapter } from "../src/backend/native-request";

const { isGifNative, webpDrawableNative } = nativeAdapter("agent/avatar-file").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/avatar-file-native-e2e");

function libraryFile(): "openbot_avatar_file.dll" | "libopenbot_avatar_file.dylib" | "libopenbot_avatar_file.so" {
  if (process.platform === "win32") return "openbot_avatar_file.dll";
  if (process.platform === "darwin") return "libopenbot_avatar_file.dylib";
  return "libopenbot_avatar_file.so";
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
  check("gif-and-webp", () => {
    assert.strictEqual(isGifNative([0x47, 0x49, 0x46, 0x38]), true);
    assert.strictEqual(isGifNative([0x47, 0x49, 0x46, 0x37]), false);
    assert.strictEqual(isGifNative([0x47, 0x49]), false);
    assert.strictEqual(webpDrawableNative(20, 12), true);
    assert.strictEqual(webpDrawableNative(19, 12), false);

  });
}

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

async function pngChecks(): Promise<void> {
  await writeFile(join(OUT, "ñ 😀.png"), PNG);
  const load = (decoder: Parameters<typeof loadAvatarFile>[2]) =>
    Effect.runPromise(loadAvatarFile("ñ 😀.png", OUT, decoder));
  for (const decoder of [null, () => true]) {
    const loaded = await load(decoder);
    results.push({
      name: `png-decoder-${decoder === null ? "missing" : "accepts"}`,
      pass: loaded.mimeType === "image/png" && PNG.equals(loaded.bytes),
    });
  }
  const damaged = await load(() => false).then(
    () => "",
    (failure) => String(failure.cause),
  );
  results.push({ name: "png-decoder-refuses", pass: damaged.includes("damaged or incomplete") });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AVATAR_FILE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `avatar file library not found at ${libraryPath}`);

  directChecks();
  await pngChecks();

  process.env.OPENBOT_AVATAR_FILE_DISABLED = "1";
  
  delete process.env.OPENBOT_AVATAR_FILE_DISABLED;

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
