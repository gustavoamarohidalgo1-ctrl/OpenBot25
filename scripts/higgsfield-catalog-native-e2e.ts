import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { higgsfieldCatalogEntry, higgsfieldFixedPlan } from "../src/backend/workflows/higgsfield-catalog";

const outDir = join(import.meta.dir, "..", ".openbot-build", "higgsfield-catalog-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return isDeepStrictEqual(left, right);
}

const imageBase: DynamicRecord = {
  id: "gpt_image_2_6",
  output_type: "image",
  name: "GPT Image 2",
  provider_name: "OpenAI",
  aspect_ratios: ["16:9", "1:1", "bogus"],
  parameters: [
    { name: "resolution", options: ["1k", "2k", "4k"], default: "2k" },
    { name: "background", options: ["opaque", "transparent"] },
    { name: "enhance", type: "boolean", default: true },
  ],
  medias: [{ roles: ["image_references"], max: 5, description: "" }],
};

const videoBase: DynamicRecord = {
  id: "seedance_2_0",
  output_type: "video",
  name: "",
  provider_name: "",
  aspect_ratios: ["16:9"],
  parameters: [
    { name: "mode", options: ["text-to-video", "image-to-video", "reference-to-video"] },
    { name: "duration", options: [5, 10] },
  ],
  medias: [
    {
      roles: ["start_image", "end_image", "video_references", "audio_references"],
      max: 2,
      description: "",
    },
  ],
};

interface EntryCase {
  name: string;
  item: DynamicRecord;
  check: (entry: ReturnType<typeof higgsfieldCatalogEntry>) => boolean;
}

const entryCases: EntryCase[] = [
  {
    name: "image-basic",
    item: imageBase,
    check: (entry) =>
      entry?.model.id === "higgsfield-gpt_image_2_6" &&
      entry.model.maker === "OpenAI" &&
      same(entry.model.aspects, ["1:1", "16:9"]) &&
      same(entry.model.resolutions, ["2K", "1K", "4K"]) &&
      entry.model.transparent === true &&
      entry.plan.references === 16 &&
      entry.plan.referenceRole === "image_references" &&
      entry.plan.resolution?.param === "resolution" &&
      same(entry.plan.resolution?.values, { "2K": "2k", "1K": "1k", "4K": "4k" }) &&
      same(entry.plan.background, { param: "background", opaque: true }) &&
      same(entry.plan.options, { enhance: { off: false, on: true } }),
  },
  {
    name: "video-seedance",
    item: videoBase,
    check: (entry) =>
      entry?.model.name === "Seedance 2.0" &&
      entry.model.maker === "Higgsfield" &&
      same(entry.model.durations, [5, 10]) &&
      same(entry.model.inputs, ["frames", "videos", "audios"]) &&
      entry.model.frameCount === 2 &&
      same(entry.plan.modes, {
        "text-to-video": [],
        "image-to-video": ["frames"],
        "reference-to-video": ["videos", "audios"],
      }) &&
      entry.plan.total === 9 &&
      entry.plan.references === 0 &&
      entry.plan.start === true &&
      entry.plan.end === true &&
      same(entry.plan.videos, { role: "video_references", max: 3 }) &&
      same(entry.plan.audios, { role: "audio_references", max: 3 }),
  },
  {
    name: "required-param-rejected",
    item: { ...imageBase, parameters: [{ name: "size", required: "required" }] },
    check: (entry) => entry === null,
  },
  {
    name: "mode-required-ok",
    item: {
      ...imageBase,
      parameters: [{ name: "mode", required: "required", options: ["t2v", "i2v"] }],
      medias: [{ roles: ["image_references", "start_image"], max: 4, description: "" }],
    },
    check: (entry) =>
      entry !== null &&
      entry.plan.referenceRole === null &&
      entry.plan.references === 0 &&
      entry.plan.start === false &&
      same(entry.plan.modes, { t2v: [], i2v: ["frames"] }) &&
      entry.plan.mode?.text === "t2v" &&
      entry.plan.mode?.frames === null,
  },
  {
    name: "medias-required-rejected",
    item: { ...imageBase, medias: [{ required: true, roles: ["image"] }] },
    check: (entry) => entry === null,
  },
  {
    name: "no-image-role",
    item: { ...imageBase, medias: [{ roles: ["video_references"], description: "" }] },
    check: (entry) => entry === null,
  },
  {
    name: "needs-input-emdash",
    item: {
      ...imageBase,
      medias: [{ roles: ["start_image"], description: "start_image — exactly one image is required" }],
    },
    check: (entry) => entry === null,
  },
  {
    name: "invalid-id",
    item: { ...imageBase, id: "Bad Id!" },
    check: (entry) => entry === null,
  },
  {
    name: "id-too-long",
    item: { ...imageBase, id: "a".repeat(118) },
    check: (entry) => entry === null,
  },
  {
    name: "id-exact-117",
    item: {
      id: "b".repeat(117),
      output_type: "image",
      name: "Exact",
      aspect_ratios: ["1:1"],
    },
    check: (entry) => entry?.model.providerModel === "b".repeat(117),
  },
  {
    name: "unknown-type",
    item: { ...imageBase, output_type: "audio" },
    check: (entry) => entry === null,
  },
  {
    name: "no-aspects",
    item: { ...imageBase, aspect_ratios: ["2:1"] },
    check: (entry) => entry === null,
  },
  {
    name: "video-no-durations",
    item: { ...videoBase, parameters: [] },
    check: (entry) => entry === null,
  },
  {
    name: "duration-span",
    item: {
      ...videoBase,
      parameters: [{ name: "duration", description: "Range (5 - 10) seconds" }],
    },
    check: (entry) => same(entry?.model.durations, [5, 6, 7, 8, 9, 10]),
  },
  {
    name: "duration-minmax",
    item: {
      ...videoBase,
      parameters: [{ name: "duration", min: 3, max: 6 }],
    },
    check: (entry) => same(entry?.model.durations, [3, 4, 5, 6]),
  },
  {
    name: "duration-range-field",
    item: {
      ...videoBase,
      parameters: [],
      duration_range: { min: 2, max: 4 },
    },
    check: (entry) => same(entry?.model.durations, [2, 3, 4]),
  },
  {
    name: "known-limit-nano",
    item: {
      ...imageBase,
      id: "nano_banana_pro",
      medias: [{ roles: ["image_references"], max: 99, description: "" }],
    },
    check: (entry) => entry?.plan.references === 14,
  },
  {
    name: "known-limit-mini-clips",
    item: {
      ...videoBase,
      id: "seedance_2_0_mini",
      parameters: [{ name: "duration", options: [4] }],
      medias: [{ roles: ["start_image", "video_references", "audio_references"], max: 2, description: "" }],
    },
    check: (entry) =>
      same(entry?.plan.videos, { role: "video_references", max: 3 }) &&
      same(entry?.plan.audios, { role: "audio_references", max: 3 }) &&
      entry?.plan.references === 0,
  },
  {
    name: "quality-resolution",
    item: {
      ...imageBase,
      parameters: [{ name: "quality", options: ["720p", "1080p"], default: "720p" }],
    },
    check: (entry) => entry?.plan.resolution?.param === "quality" && same(entry.model.resolutions, ["720p", "1080p"]),
  },
  {
    name: "remove-bg",
    item: { ...imageBase, parameters: [{ name: "remove_bg" }] },
    check: (entry) => entry?.model.transparent === true && same(entry.plan.background, { param: "remove_bg" }),
  },
  {
    name: "onoff-switch",
    item: {
      ...imageBase,
      parameters: [{ name: "stream", options: ["on", "off"], default: "off" }],
    },
    check: (entry) =>
      same(entry?.plan.options, { stream: { off: "off", on: "on" } }) && entry?.model.options?.[0]?.default === "off",
  },
  {
    name: "bitrate-default",
    item: {
      ...imageBase,
      parameters: [{ name: "bitrate_mode", options: ["standard", "high"], default: "standard" }],
    },
    check: (entry) =>
      same(entry?.plan.defaults, { bitrate_mode: "high" }) && entry?.model.options?.[0]?.default === "high",
  },
  {
    name: "custom-filtered-option",
    item: {
      ...imageBase,
      parameters: [{ name: "quality2", options: ["low", "custom"] }],
    },
    check: (entry) => entry !== null && !("options" in entry.plan) && !("options" in entry.model),
  },
  {
    name: "long-name-maker",
    item: { ...imageBase, name: "n".repeat(200), provider_name: "p".repeat(200) },
    check: (entry) => entry?.model.name.length === 160 && entry.model.maker.length === 120,
  },
  {
    name: "nonascii-fallback",
    item: { ...imageBase, name: "Café Model" },
    check: (entry) => entry?.model.name === "Café Model",
  },
];

for (const entry of entryCases) {
  record(`entry:${entry.name}`, entry.check(higgsfieldCatalogEntry(entry.item)), true);
}

const fixedCases: Array<{ model: string; kind: "image" | "video"; references: number; start: boolean }> = [
  { model: "gpt_image_2_6", kind: "image", references: 16, start: false },
  { model: "nano_banana_pro", kind: "video", references: 14, start: false },
  { model: "seedream_v5_pro", kind: "image", references: 10, start: false },
  { model: "flux_3_image", kind: "image", references: 10, start: false },
  { model: "seedance_2_0", kind: "video", references: 9, start: true },
  { model: "kling4_0", kind: "video", references: 10, start: true },
  { model: "wan2_7", kind: "video", references: 0, start: true },
  { model: "seedance_2_0_mini", kind: "video", references: 0, start: true },
  { model: "unknown_model", kind: "image", references: 0, start: false },
  { model: "unknown_model", kind: "video", references: 0, start: true },
];

for (const entry of fixedCases) {
  const plan = higgsfieldFixedPlan(entry.model, entry.kind);
  record(
    `fixed:${entry.model}-${entry.kind}`,
    plan.references === entry.references && plan.start === entry.start,
    true,
  );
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
  throw new Error(`${report.failed} higgsfield catalog case(s) differ. See ${join(outDir, "report.json")}`);
}
