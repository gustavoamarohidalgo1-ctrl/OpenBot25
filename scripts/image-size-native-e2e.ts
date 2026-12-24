import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type ImageSize, imageSizeFromBytes } from "@openbot/contracts/image-size";
import { isDynamicRecord, isNumber } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { imageSizeOfBytes, readImageHeaderSize, readImageHeaderSizes } from "../src/backend/image-header-size";
import { nativeBinary } from "../src/backend/native-translation";

const outDir = join(import.meta.dir, "..", ".openbot-build", "image-size-native-e2e");
const fixtureDir = join(outDir, "fixtures");
mkdirSync(fixtureDir, { recursive: true });

interface Fixture {
  readonly name: string;
  readonly bytes: Buffer;
}

function png(width: number, height: number, ihdr = true): Buffer {
  const bytes = Buffer.alloc(24);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
  bytes.writeUInt32BE(13, 8);
  bytes.write(ihdr ? "IHDR" : "XXXX", 12, "ascii");
  bytes.writeUInt32BE(width, 16);
  bytes.writeUInt32BE(height, 20);
  return bytes;
}

function gif(width: number, height: number): Buffer {
  const bytes = Buffer.alloc(10);
  bytes.write("GIF89a", 0, "ascii");
  bytes.writeUInt16LE(width, 6);
  bytes.writeUInt16LE(height, 8);
  return bytes;
}

function webp(chunk: string, body: (bytes: Buffer) => void): Buffer {
  const bytes = Buffer.alloc(30);
  bytes.write("RIFF", 0, "ascii");
  bytes.writeUInt32LE(22, 4);
  bytes.write("WEBP", 8, "ascii");
  bytes.write(chunk, 12, "ascii");
  body(bytes);
  return bytes;
}

function jpegSegment(marker: number, payload: Buffer): Buffer {
  const bytes = Buffer.alloc(4 + payload.length);
  bytes[0] = 0xff;
  bytes[1] = marker;
  bytes.writeUInt16BE(payload.length + 2, 2);
  payload.copy(bytes, 4);
  return bytes;
}

function sof(width: number, height: number, marker = 0xc0): Buffer {
  const payload = Buffer.alloc(15);
  payload[0] = 8;
  payload.writeUInt16BE(height, 1);
  payload.writeUInt16BE(width, 3);
  payload[5] = 3;
  return jpegSegment(marker, payload);
}

function exifApp1(orientation: number): Buffer {
  const tiff = Buffer.alloc(6 + 8 + 2 + 12 + 4);
  tiff.write("Exif\0\0", 0, "latin1");
  tiff.write("II", 6, "ascii");
  tiff.writeUInt16LE(42, 8);
  tiff.writeUInt32LE(8, 10);
  tiff.writeUInt16LE(1, 14);
  tiff.writeUInt16LE(0x0112, 16);
  tiff.writeUInt16LE(3, 18);
  tiff.writeUInt32LE(1, 20);
  tiff.writeUInt16LE(orientation, 24);
  return jpegSegment(0xe1, tiff);
}

function jpeg(...parts: Buffer[]): Buffer {
  return Buffer.concat([Buffer.from([0xff, 0xd8]), ...parts]);
}

const fixtures: Fixture[] = [
  { name: "png-800x600", bytes: png(800, 600) },
  { name: "png-wrong-chunk", bytes: png(800, 600, false) },
  { name: "png-truncated", bytes: png(800, 600).subarray(0, 23) },
  { name: "png-zero-width", bytes: png(0, 600) },
  { name: "png-over-maximum", bytes: png(100001, 600) },
  { name: "gif-320x200", bytes: gif(320, 200) },
  { name: "gif-max-u16", bytes: gif(65535, 65535) },
  {
    name: "webp-vp8x-640x480",
    bytes: webp("VP8X", (bytes) => {
      bytes.writeUIntLE(639, 24, 3);
      bytes.writeUIntLE(479, 27, 3);
    }),
  },
  {
    name: "webp-vp8-1024x768",
    bytes: webp("VP8 ", (bytes) => {
      bytes.writeUInt16LE(1024, 26);
      bytes.writeUInt16LE(768, 28);
    }),
  },
  {
    name: "webp-vp8l-300x150",
    bytes: webp("VP8L", (bytes) => {
      bytes[20] = 0x2f;
      bytes.writeUInt32LE(299 | (149 << 14), 21);
    }),
  },
  { name: "webp-unknown-chunk", bytes: webp("XYZW", () => {}) },
  { name: "jpeg-sof0-1920x1080", bytes: jpeg(sof(1920, 1080)) },
  {
    name: "jpeg-app0-then-sof2-640x480",
    bytes: jpeg(jpegSegment(0xe0, Buffer.from("JFIF\0 padded app0", "latin1")), sof(640, 480, 0xc2)),
  },
  { name: "jpeg-exif-orientation-6", bytes: jpeg(exifApp1(6), sof(1000, 500)) },
  { name: "jpeg-exif-orientation-1", bytes: jpeg(exifApp1(1), sof(1000, 500)) },
  { name: "jpeg-padding-ff", bytes: Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xff]), sof(111, 222)]) },
  { name: "jpeg-bad-marker", bytes: Buffer.from([0xff, 0xd8, 0x00, 0x11, 0x22, 0x33]) },
  { name: "jpeg-truncated-segment", bytes: jpeg(jpegSegment(0xe0, Buffer.alloc(4))) },
  { name: "jpeg-sof-truncated", bytes: Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00])]) },
  { name: "empty", bytes: Buffer.alloc(0) },
  { name: "ascii-text", bytes: Buffer.from("this is not an image at all, just text padding", "utf8") },
];

function sameSize(
  left: { width: number; height: number } | null,
  right: { width: number; height: number } | null,
): boolean {
  if (left === null || right === null) return left === right;
  return left.width === right.width && left.height === right.height;
}

function binarySize(
  binary: string,
  request: Record<string, string>,
  name: string,
): { width: number; height: number } | null {
  const result = spawnSync(binary, [], { input: `${JSON.stringify(request)}\n`, encoding: "utf8", timeout: 10_000 });
  if (result.status !== 0) throw new Error(`native process stopped with code ${result.status}: ${result.stderr}`);
  const parsed = JSON.parse(result.stdout.trim());
  if (!isDynamicRecord(parsed)) throw new Error(`${name}: invalid native answer`);
  if (parsed.ok !== true || !isDynamicRecord(parsed.result)) {
    throw new Error(`${name}: native process reported failure`);
  }
  const size = parsed.result.size;
  if (size === null) return null;
  if (!isDynamicRecord(size) || !isNumber(size.width) || !isNumber(size.height)) {
    throw new Error(`${name}: invalid native size`);
  }
  return { width: size.width, height: size.height };
}

const binary = nativeBinary("image-size", true)();
if (!binary) {
  throw new Error("openbot-image-size binary not found. Run: cargo build --release -p openbot-image-size");
}

interface CaseResult {
  readonly name: string;
  readonly expected: ImageSize | null;
  readonly byPath: ImageSize | null;
  readonly byBytes: ImageSize | null;
  readonly bridgeNative: ImageSize | null;
  readonly bridgeFallback: ImageSize | null;
  readonly bytesNative: ImageSize | null;
  readonly bytesFallback: ImageSize | null;
  readonly pass: boolean;
}

const cases: CaseResult[] = [];
for (const fixture of fixtures) {
  const path = join(fixtureDir, `${fixture.name}.bin`);
  writeFileSync(path, fixture.bytes);
  const expected = imageSizeFromBytes(fixture.bytes);
  const byPath = binarySize(binary, { path }, fixture.name);
  const byBytes = binarySize(binary, { bytesHex: fixture.bytes.toString("hex") }, fixture.name);
  const bridgeNative = await Effect.runPromise(readImageHeaderSize(path));
  const bytesNative = await Effect.runPromise(imageSizeOfBytes(fixture.bytes));
  process.env.OPENBOT_IMAGE_SIZE_DISABLED = "1";
  const bridgeFallback = await Effect.runPromise(readImageHeaderSize(path));
  const bytesFallback = await Effect.runPromise(imageSizeOfBytes(fixture.bytes));
  delete process.env.OPENBOT_IMAGE_SIZE_DISABLED;
  const pass =
    sameSize(expected, byPath) &&
    sameSize(expected, byBytes) &&
    sameSize(expected, bridgeNative) &&
    sameSize(expected, bridgeFallback) &&
    sameSize(expected, bytesNative) &&
    sameSize(expected, bytesFallback);
  cases.push({
    name: fixture.name,
    expected,
    byPath,
    byBytes,
    bridgeNative,
    bridgeFallback,
    bytesNative,
    bytesFallback,
    pass,
  });
}

const spotChecks = {
  exifOrientation6Swaps: sameSize(
    imageSizeFromBytes(fixtures.find((f) => f.name === "jpeg-exif-orientation-6")?.bytes ?? Buffer.alloc(0)),
    { width: 500, height: 1000 },
  ),
  pngOverMaximumNull: imageSizeFromBytes(png(100001, 600)) === null,
};
const batchPaths = fixtures.map((fixture) => join(fixtureDir, `${fixture.name}.bin`));
batchPaths.splice(1, 0, join(fixtureDir, "missing.bin"));
const expectedBatch: Array<ImageSize | null> = fixtures.map((fixture) => imageSizeFromBytes(fixture.bytes));
expectedBatch.splice(1, 0, null);
const directBatchRun = spawnSync(binary, [], {
  input: `${JSON.stringify({ paths: batchPaths })}\n`,
  encoding: "utf8",
  timeout: 10_000,
});
if (directBatchRun.status !== 0) throw new Error(`batch native process stopped with code ${directBatchRun.status}`);
const directBatchParsed = JSON.parse(directBatchRun.stdout.trim());
if (
  !isDynamicRecord(directBatchParsed) ||
  directBatchParsed.ok !== true ||
  !isDynamicRecord(directBatchParsed.result)
) {
  throw new Error("batch native answer is invalid");
}
const directBatchRaw = directBatchParsed.result.sizes;
if (!Array.isArray(directBatchRaw) || directBatchRaw.length !== batchPaths.length) {
  throw new Error("batch native answer length differs");
}
const directBatch: Array<ImageSize | null> = directBatchRaw.map((entry) => {
  if (entry === null) return null;
  if (!isDynamicRecord(entry) || !isNumber(entry.width) || !isNumber(entry.height)) {
    throw new Error("batch native entry is invalid");
  }
  return { width: entry.width, height: entry.height };
});
const bridgeBatch = await Effect.runPromise(readImageHeaderSizes(batchPaths));
process.env.OPENBOT_IMAGE_SIZE_DISABLED = "1";
const fallbackBatch = await Effect.runPromise(readImageHeaderSizes(batchPaths));
delete process.env.OPENBOT_IMAGE_SIZE_DISABLED;
const batchPass =
  JSON.stringify(directBatch) === JSON.stringify(expectedBatch) &&
  JSON.stringify(bridgeBatch) === JSON.stringify(expectedBatch) &&
  JSON.stringify(fallbackBatch) === JSON.stringify(expectedBatch);

const failed = cases.filter((entry) => entry.pass !== true);
const report = {
  binary,
  total: cases.length + 1,
  failed: failed.length + (batchPass ? 0 : 1),
  spotChecks,
  batchPass,
  cases,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ binary, total: report.total, failed: report.failed, spotChecks, batchPass }, null, 2)}\n`,
);
if (report.failed > 0 || !spotChecks.exifOrientation6Swaps || !spotChecks.pngOverMaximumNull) {
  throw new Error(`${report.failed} image size case(s) differ. See ${join(outDir, "report.json")}`);
}
