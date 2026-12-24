import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import {
  generatedMediaInfo,
  generationInterruptedText,
  imageGenerationAspectRatio,
} from "../src/backend/agent/image-generation";
import type { ThreadItem } from "../src/backend/protocol";
import { nativeAdapter } from "../src/backend/native-request";

const { generatedMediaKindNative, generationInterruptedKindNative, imageGenerationAspectRatioNative } = nativeAdapter("agent/generated-media").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "generated-media-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const aspectCases: { name: string; value: string | null }[] = [
  { name: "square", value: "square" },
  { name: "portrait", value: "portrait" },
  { name: "landscape", value: "landscape" },
  { name: "other", value: "wide" },
  { name: "missing", value: null },
];

const mediaCases: { name: string; itemType: string | null; hasImage: boolean; hasVideo: boolean; expected: string }[] =
  [
    { name: "image", itemType: "image_generation", hasImage: true, hasVideo: false, expected: "image" },
    { name: "video", itemType: "video_generation", hasImage: false, hasVideo: true, expected: "video" },
    { name: "image-without-info", itemType: "image_generation", hasImage: false, hasVideo: false, expected: "" },
    { name: "other-type", itemType: "text", hasImage: true, hasVideo: true, expected: "" },
  ];
const results: CaseResult[] = [];
for (const entry of aspectCases) {
  const item: ThreadItem = JSON.parse(JSON.stringify({ aspectRatio: entry.value }));
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const expected = imageGenerationAspectRatio(item);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const nativeRaw = imageGenerationAspectRatioNative(entry.value);
  const native = nativeRaw === undefined ? undefined : nativeRaw === "" ? null : nativeRaw;
  const wired = imageGenerationAspectRatio(item);
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const fallback = imageGenerationAspectRatio(item);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const pass = wired === expected && fallback === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: nativeRaw !== undefined });
}
for (const entry of mediaCases) {
  const message: ConversationMessage = JSON.parse(
    JSON.stringify({
      itemType: entry.itemType,
      imageGeneration: entry.hasImage ? { resolution: "1024", aspectRatio: "square" } : undefined,
      videoGeneration: entry.hasVideo ? { aspectRatio: "square" } : undefined,
      text: "x",
    }),
  );
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const expected = generatedMediaInfo(message);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const native = generatedMediaKindNative(entry.itemType, entry.hasImage, entry.hasVideo);
  const wired = generatedMediaInfo(message);
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const fallback = generatedMediaInfo(message);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const pass =
    JSON.stringify(wired) === JSON.stringify(expected) &&
    JSON.stringify(fallback) === JSON.stringify(expected) &&
    native === entry.expected;
  results.push({ name: `media-${entry.name}`, pass, nativeUsed: native !== undefined });
}
for (const kind of ["video", "image"] as const) {
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const expected = generationInterruptedText(kind);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const native = generationInterruptedKindNative(kind);
  const wired = generationInterruptedText(kind);
  process.env.OPENBOT_GENERATED_MEDIA_DISABLED = "1";
  const fallback = generationInterruptedText(kind);
  delete process.env.OPENBOT_GENERATED_MEDIA_DISABLED;
  const pass = wired === expected && fallback === expected && native === kind;
  results.push({ name: `interrupted-${kind}`, pass, nativeUsed: native !== undefined });
}
const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} generated media case(s) differ. See ${join(outDir, "report.json")}`);
}
