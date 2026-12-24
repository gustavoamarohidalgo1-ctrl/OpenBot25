import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  decodeGeneratedImage,
  generatedImageName,
  generatedMediaKind,
  generatedVideoName,
  imageGenerationFailure,
  imageGenerationUsageLimited,
} from "../src/backend/agent/image-generation";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { getRecord, getString, type ThreadItem } from "../src/backend/protocol";

const callNativeObject = nativeInlineAdapter("agent/image-generation", "openbot_native_image_generation_v1");
const imageGenerationOps = callNativeObject.api;

function decodeGeneratedImageNative(value: string, limit: number) {
  return callNativeObject({ op: "decodeImage", value, limit });
}

function itemInfo(item: ThreadItem) {
  const failure = getRecord(item, "failure");
  return imageGenerationOps.imageGenerationInfoNative({
    type: item.type,
    failureMessage: getString(failure, "message"),
    errorString: getString(item, "error"),
    failureString: getString(item, "failure"),
    failureType: getString(failure, "type"),
  });
}
function isVideoGenerationItem(item: ThreadItem): boolean {
  const native = itemInfo(item);
  if (native) return native.isVideo;
  return item.type === "videoGeneration";
}
function isImageGenerationItem(item: ThreadItem): boolean {
  const native = itemInfo(item);
  if (native) return native.isImage;
  return item.type === "image_generation_call" || item.type === "imageGeneration";
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "image-generation-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "item-image-call": { isImage: true, isVideo: false, kind: "image", failure: null, usageLimited: false },
  "item-image-gen": { isImage: true, isVideo: false, kind: "image", failure: null, usageLimited: false },
  "item-video-gen": { isImage: false, isVideo: true, kind: "video", failure: null, usageLimited: false },
  "item-other-type": { isImage: false, isVideo: false, kind: null, failure: null, usageLimited: false },
  "item-failure-message": { isImage: true, isVideo: false, kind: "image", failure: "boom", usageLimited: false },
  "item-failure-error-string": {
    isImage: true,
    isVideo: false,
    kind: "image",
    failure: "bad output",
    usageLimited: false,
  },
  "item-failure-string-field": {
    isImage: false,
    isVideo: true,
    kind: "video",
    failure: "broken pipe",
    usageLimited: false,
  },
  "item-usage-limited": { isImage: true, isVideo: false, kind: "image", failure: "slow down", usageLimited: true },
  "item-failure-type-other": { isImage: true, isVideo: false, kind: "image", failure: "nope", usageLimited: false },
  "item-empty-item": { isImage: false, isVideo: false, kind: null, failure: null, usageLimited: false },
  "image-name-0": "generated-image.png",
  "image-name-1": "generated-image.jpg",
  "image-name-2": "generated-image.jpeg",
  "image-name-3": "generated-image.jpeg",
  "image-name-4": "generated-image.webp",
  "image-name-5": "generated-image.gif",
  "image-name-6": "generated-image.avif",
  "image-name-7": "generated-image.png",
  "image-name-8": "generated-image.png",
  "image-name-9": "generated-image.png",
  "image-name-10": "generated-image.png",
  "image-name-11": "generated-image.png",
  "image-name-12": "generated-image.png",
  "image-name-13": "generated-image.webp",
  "video-name-0": "a-red-apple-falls.mp4",
  "video-name-1": "one-two-three-four-five-six.webm",
  "video-name-2": "generated-video.mov",
  "video-name-3": "generated-video.mov",
  "video-name-4": "generated-video.mov",
  "video-name-5": "hello-world.mp4",
  "video-name-6": "some-prompt-here.mp4",
  "video-name-7": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.mp4",
  "video-name-8": "123456789-123456789-123456789-123456789-12345678.mp4",
  "video-name-9": "caf-au-lait.mp4",
  "video-name-10": "under-score-words-here.mp4",
  "decode-0": { hex: "68656c6c6f", error: null },
  "decode-1": { hex: "68656c6c6f", error: null },
  "decode-2": { hex: "68656c6c6f", error: null },
  "decode-3": { hex: "61", error: null },
  "decode-4": { hex: "6162", error: null },
  "decode-5": { hex: "61", error: null },
  "decode-6": { hex: "6162", error: null },
  "decode-7": { hex: null, error: "Error: Generated image data is invalid or too large." },
  "decode-8": { hex: null, error: "Error: Generated image exceeds the 100 MB limit." },
  "decode-9": { hex: null, error: "Error: Generated image data is invalid or too large." },
  "decode-10": { hex: null, error: "Error: Generated image exceeds the 100 MB limit." },
  "decode-11": { hex: null, error: "Error: Generated image data is invalid." },
  "decode-12": { hex: null, error: "Error: Generated image data is invalid." },
  "decode-13": { hex: null, error: "Error: Generated image exceeds the 100 MB limit." },
  "decode-14": { hex: "68656c6c6f20776f726c64", error: null },
};

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: JSON.stringify(run()) === JSON.stringify(EXPECTED[name]) });
}

interface ItemInfoRun {
  readonly isImage: boolean;
  readonly isVideo: boolean;
  readonly kind: "image" | "video" | null;
  readonly failure: string | null;
  readonly usageLimited: boolean;
}

function itemInfoAll(item: ThreadItem): ItemInfoRun {
  return {
    isImage: isImageGenerationItem(item),
    isVideo: isVideoGenerationItem(item),
    kind: generatedMediaKind(item),
    failure: imageGenerationFailure(item),
    usageLimited: imageGenerationUsageLimited(item),
  };
}

const items: Array<{ readonly name: string; readonly item: ThreadItem }> = [
  { name: "image-call", item: { type: "image_generation_call" } },
  { name: "image-gen", item: { type: "imageGeneration" } },
  { name: "video-gen", item: { type: "videoGeneration" } },
  { name: "other-type", item: { type: "message" } },
  { name: "failure-message", item: { type: "imageGeneration", failure: { message: "boom" } } },
  { name: "failure-error-string", item: { type: "imageGeneration", failure: {}, error: "bad output" } },
  { name: "failure-string-field", item: { type: "videoGeneration", failure: "broken pipe" } },
  {
    name: "usage-limited",
    item: { type: "imageGeneration", failure: { type: "usageLimitExceeded", message: "slow down" } },
  },
  { name: "failure-type-other", item: { type: "imageGeneration", failure: { type: "invalid", message: "nope" } } },
  { name: "empty-item", item: { type: "" } },
];

for (const entry of items) {
  compare(`item-${entry.name}`, () => itemInfoAll(entry.item));
}

const imagePaths: readonly string[] = [
  "a/b.PNG",
  "x.jpg",
  "x.jpeg",
  "x.JPEG",
  "x.webp",
  "x.gif",
  "x.avif",
  "x.tiff",
  "noext",
  "a.tar.gz",
  ".png",
  "x.",
  "dir.with.dots/file",
  "UPPER.WEBP",
];
for (const [index, path] of imagePaths.entries()) {
  compare(`image-name-${index}`, () => generatedImageName(path));
}

const videoCases: Array<{ readonly path: string; readonly prompt?: string | null }> = [
  { path: "clip.MP4", prompt: "A Red Apple Falls" },
  { path: "clip.webm", prompt: "one two three four five six seven eight" },
  { path: "clip.mov", prompt: "" },
  { path: "clip.mov", prompt: null },
  { path: "clip.mov" },
  { path: "clip.txt", prompt: "hello world" },
  { path: "noext", prompt: "some prompt here" },
  { path: "clip.mp4", prompt: `${"a".repeat(47)} bbbbb` },
  { path: "clip.mp4", prompt: "123456789 123456789 123456789 123456789 123456789 123456789" },
  { path: "clip.mp4", prompt: "café au lait" },
  { path: "clip.mp4", prompt: "under_score words here" },
];
for (const [index, entry] of videoCases.entries()) {
  compare(`video-name-${index}`, () => generatedVideoName(entry.path, entry.prompt));
}

interface DecodeRun {
  readonly hex: string | null;
  readonly error: string | null;
}

function decodeRun(value: string): DecodeRun {
  try {
    return { hex: Buffer.from(decodeGeneratedImage(value)).toString("hex"), error: null };
  } catch (error) {
    return { hex: null, error: error instanceof Error ? `${error.name}: ${error.message}` : String(error) };
  }
}

const decodeValues: readonly string[] = [
  "aGVsbG8=",
  "data:image/png;base64,aGVsbG8=",
  "aGVsbG8",
  "YQ==",
  "YWI=",
  "YQ",
  "YWI",
  "",
  "data:,abc",
  "data:text/plain;base64,",
  "aGVs*bG8=",
  "YQ==YQ==",
  "====",
  "YQ===",
  "aGVsbG8gd29ybGQ=",
];
for (const [index, value] of decodeValues.entries()) {
  compare(`decode-${index}`, () => decodeRun(value));
}

results.push({
  name: "direct-decode-facade",
  pass:
    decodeGeneratedImageNative("aGVsbG8=", 100) !== undefined &&
    decodeGeneratedImageNative("aGVsbG8=", 100)?.bytesHex === Buffer.from("hello").toString("hex"),
});
results.push({
  name: "direct-decode-too-large-encoded",
  pass: decodeGeneratedImageNative("QUJDREVGR0hJSg==", 4)?.errorKind === "tooLarge",
});
results.push({
  name: "direct-decode-too-large-decoded",
  pass: decodeGeneratedImageNative("aGVsbG8=", 2)?.errorKind === "invalidOrTooLarge",
});
results.push({
  name: "direct-info-facade",
  pass:
    imageGenerationOps.imageGenerationInfoNative({
      type: "videoGeneration",
      failureMessage: null,
      errorString: null,
      failureString: "broken",
      failureType: null,
    })?.kind === "video",
});
const halfEmoji: ThreadItem = { type: "imageGeneration", failure: { type: "usageLimitExceeded", message: "límite \ud83d" } };
results.push({
  name: "failure-half-emoji",
  pass: imageGenerationFailure(halfEmoji) === "límite \ufffd" && imageGenerationUsageLimited(halfEmoji),
});
results.push({
  name: "direct-video-unicode",
  pass: imageGenerationOps.generatedVideoNameNative("clip.mp4", "café au lait") === EXPECTED["video-name-9"],
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} image-generation case(s) differ. See ${join(outDir, "report.json")}`);
}
