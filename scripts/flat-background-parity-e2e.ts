import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { clearFlatBackground } from "../src/backend/workflows/flat-background";

const OUT = resolve(import.meta.dirname, "../.openbot-build/flat-background-parity-e2e");

interface ImageCase {
  readonly name: string;
  readonly width: number;
  readonly height: number;
  readonly pixels: Uint8Array;
}

function solid(width: number, height: number, rgba: readonly [number, number, number, number]): Uint8Array {
  const pixels = new Uint8Array(width * height * 4);
  for (let index = 0; index < width * height; index += 1) pixels.set(rgba, index * 4);
  return pixels;
}

function withPixel(
  pixels: Uint8Array,
  width: number,
  x: number,
  y: number,
  rgba: readonly [number, number, number, number],
): Uint8Array {
  pixels.set(rgba, (y * width + x) * 4);
  return pixels;
}

function patterned(width: number, height: number): Uint8Array {
  const pixels = new Uint8Array(width * height * 4);
  let state = 22222;
  const next = (): number => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state % 256;
  };
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const offset = (y * width + x) * 4;
      const edge = x < 2 || y < 2 || x >= width - 2 || y >= height - 2;
      if (edge) pixels.set([240, 245, 250, 255], offset);
      else if (x >= 10 && x < 20 && y >= 8 && y < 18) pixels.set([next(), next(), next(), 255], offset);
      else pixels.set([230 + (next() % 16), 235 + (next() % 16), 240 + (next() % 16), 255], offset);
    }
  }
  return pixels;
}

function cases(): ImageCase[] {
  const white = solid(16, 16, [255, 255, 255, 255]);
  const gray = solid(12, 12, [128, 128, 128, 255]);
  const object = solid(16, 16, [200, 200, 200, 255]);
  for (let y = 6; y < 10; y += 1) for (let x = 6; x < 10; x += 1) withPixel(object, 16, x, y, [10, 10, 10, 255]);
  const halfAlpha = withPixel(solid(16, 16, [255, 255, 255, 255]), 16, 8, 0, [171, 255, 255, 255]);
  const spill = withPixel(solid(16, 16, [255, 128, 128, 255]), 16, 8, 8, [255, 60, 60, 255]);
  const split = new Uint8Array(16 * 16 * 4);
  for (let y = 0; y < 16; y += 1) {
    for (let x = 0; x < 16; x += 1) split.set(x < 8 ? [0, 0, 0, 255] : [255, 255, 255, 255], (y * 16 + x) * 4);
  }
  const translucent = withPixel(solid(8, 8, [255, 255, 255, 255]), 8, 4, 4, [255, 255, 255, 100]);
  return [
    { name: "flat-white", width: 16, height: 16, pixels: white },
    { name: "flat-gray-all-strong", width: 12, height: 12, pixels: gray },
    { name: "flat-with-object", width: 16, height: 16, pixels: object },
    { name: "half-alpha-edge", width: 16, height: 16, pixels: halfAlpha },
    { name: "spill", width: 16, height: 16, pixels: spill },
    { name: "split-edge-not-flat", width: 16, height: 16, pixels: split },
    { name: "translucent-input", width: 8, height: 8, pixels: translucent },
    { name: "too-small", width: 2, height: 2, pixels: solid(2, 2, [255, 255, 255, 255]) },
    { name: "short-buffer", width: 4, height: 4, pixels: new Uint8Array(10).fill(255) },
    { name: "patterned-64x48", width: 64, height: 48, pixels: patterned(64, 48) },
  ];
}

const EXPECTED: Readonly<Record<string, readonly [cleared: boolean, pixelsSha256Start: string]>> = {
  "flat-white": [true, "5f70bf18a0860070"],
  "flat-gray-all-strong": [true, "1a0295f4bf5986c5"],
  "flat-with-object": [true, "e0655484ae78821e"],
  "half-alpha-edge": [true, "9a03ad7f719b70e6"],
  spill: [true, "d2c9184b9ce62325"],
  "split-edge-not-flat": [false, "59e532a7c734c451"],
  "translucent-input": [false, "432992c4a6da6919"],
  "too-small": [false, "5ac6a5945f165009"],
  "short-buffer": [false, "0083af118d18a63c"],
  "patterned-64x48": [true, "a780ae998bce266d"],
};

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const names: string[] = [];
  for (const entry of cases()) {
    const pixels = Uint8Array.from(entry.pixels);
    const cleared = clearFlatBackground(pixels, entry.width, entry.height);
    const digest = createHash("sha256").update(pixels).digest("hex").slice(0, 16);
    assert.deepEqual([cleared, digest], EXPECTED[entry.name], `${entry.name} differs`);
    names.push(entry.name);
  }
  const white = solid(16, 16, [255, 255, 255, 255]);
  assert.equal(clearFlatBackground(white, 16, 16), true);
  assert.ok(
    white.every((byte) => byte === 0),
    "flat white pixels not cleared",
  );
  assert.throws(() => clearFlatBackground(solid(16, 16, [255, 255, 255, 255]), 4.5, 16));
  await writeFile(join(OUT, "report.json"), `${JSON.stringify({ ok: true, cases: names }, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, cases: names })}\n`);
  process.exit(0);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
