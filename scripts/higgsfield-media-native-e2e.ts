import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  operations as higgsfieldMediaOps,
  requestMediasNative,
} from "../src/backend/workflows/higgsfield-media-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/higgsfield-media-native-e2e");

function libraryFile():
  | "openbot_higgsfield_media.dll"
  | "libopenbot_higgsfield_media.dylib"
  | "libopenbot_higgsfield_media.so" {
  if (process.platform === "win32") return "openbot_higgsfield_media.dll";
  if (process.platform === "darwin") return "libopenbot_higgsfield_media.dylib";
  return "libopenbot_higgsfield_media.so";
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
  check("failure-kind", () => {
    assert.strictEqual(
      higgsfieldMediaOps.higgsfieldFailureKindNative({
        intent: "topup",
        reason: null,
        hasUpgradeUrl: false,
        recoveryTool: null,
      }),
      "credits",
    );
    assert.strictEqual(
      higgsfieldMediaOps.higgsfieldFailureKindNative({
        intent: null,
        reason: "You need the Pro plan or higher",
        hasUpgradeUrl: false,
        recoveryTool: null,
      }),
      "plan",
    );
    assert.strictEqual(
      higgsfieldMediaOps.higgsfieldFailureKindNative({
        intent: null,
        reason: "boom",
        hasUpgradeUrl: false,
        recoveryTool: null,
      }),
      "failed",
    );
    assert.strictEqual(
      higgsfieldMediaOps.higgsfieldFailureKindNative({
        intent: null,
        reason: null,
        hasUpgradeUrl: true,
        recoveryTool: null,
      }),
      "credits",
    );
    assert.strictEqual(
      higgsfieldMediaOps.higgsfieldFailureKindNative({
        intent: null,
        reason: null,
        hasUpgradeUrl: false,
        recoveryTool: null,
      }),
      "generic",
    );
  });
  check("pictures-and-medias", () => {
    assert.deepStrictEqual(
      higgsfieldMediaOps.requestPicturesNative({
        start: true,
        end: true,
        endNeedsStart: false,
        exclusive: false,
        referenceRole: null,
        references: 0,
        total: null,
        firsts: [],
        lasts: ["l1"],
        referenceList: ["r1", "r2"],
      }),
      [
        { value: "r1", role: "start_image" },
        { value: "l1", role: "end_image" },
      ],
    );
    assert.deepStrictEqual(
      requestMediasNative({
        start: false,
        end: false,
        endNeedsStart: false,
        exclusive: false,
        referenceRole: "image",
        references: 2,
        total: null,
        firsts: ["f1"],
        lasts: ["l1"],
        referenceList: ["r1", "r2", "r3"],
        inputs: ["references"],
        videoClips: ["v1", "v2"],
        audioClips: ["a1"],
        videosPlan: { max: 1, role: "video" },
        audiosPlan: null,
      }),
      [
        { value: "r1", role: "image" },
        { value: "r2", role: "image" },
      ],
    );
  });
  check("mode-options-choices", () => {
    assert.strictEqual(
      higgsfieldMediaOps.requestModeNative({
        modePresent: true,
        modeText: "text-mode",
        modeFrames: null,
        modeReferences: "ref-mode",
        roles: ["image"],
      }),
      "ref-mode",
    );
    assert.deepStrictEqual(
      higgsfieldMediaOps.requestOptionsNative({
        options: [{ name: "size", value: "large" }],
        defaults: [{ name: "quality", value: "hd" }],
        planOptions: { size: { large: "1024" }, quality: { hd: true } },
      }),
      { size: "1024", quality: true },
    );
    assert.deepStrictEqual(
      higgsfieldMediaOps.requestChoicesNative({
        optionsSent: { size: "1024" },
        aspect: "16:9",
        resolutionEntry: { resolution: "720p" },
        kind: "image",
        duration: null,
        backgroundEntry: { remove_bg: true },
      }),
      { size: "1024", aspect_ratio: "16:9", resolution: "720p", remove_bg: true },
    );
  });
  check("polling-settled-catalog-price", () => {
    assert.strictEqual(higgsfieldMediaOps.pollDelaySecondsNative(99, "image"), 15);
    assert.strictEqual(higgsfieldMediaOps.pollDelaySecondsNative(null, "video"), 6);
    assert.strictEqual(higgsfieldMediaOps.settledKindNative("Completed"), "completed");
    assert.strictEqual(higgsfieldMediaOps.settledKindNative("nsfw"), "blocked");
    assert.strictEqual(higgsfieldMediaOps.settledKindNative("running"), "pending");
    assert.strictEqual(higgsfieldMediaOps.catalogNextNative(true, "tok"), "tok");
    assert.strictEqual(higgsfieldMediaOps.catalogNextNative(false, "tok"), null);
    assert.strictEqual(higgsfieldMediaOps.priceCreditsNative(12.5), 12.5);
    assert.strictEqual(higgsfieldMediaOps.priceCreditsNative(-1), null);
    assert.strictEqual(higgsfieldMediaOps.mediaTypeKindNative("video/mp4"), "video");
    assert.strictEqual(higgsfieldMediaOps.firstRecordIndexNative([false, true]), 1);
    assert.strictEqual(
      higgsfieldMediaOps.chosenModeNative({ value: "m1", modesPresent: true, modeKeys: ["m1"] }),
      "m1",
    );
    assert.strictEqual(higgsfieldMediaOps.isMediaHostNative(true, "cdn.higgsfield.ai", []), true);
    assert.strictEqual(higgsfieldMediaOps.isMediaHostNative(true, "evil.com", []), false);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_HIGGSFIELD_MEDIA_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `higgsfield media library not found at ${libraryPath}`);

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
