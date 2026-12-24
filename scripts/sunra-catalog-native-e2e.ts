import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isSunraModelList, sunraCatalogEntry, sunraFixedPlan } from "../src/backend/workflows/sunra-catalog";
import { WORKFLOW_MEDIA_ASPECTS, WORKFLOW_MEDIA_CATALOG_DURATIONS_MAX } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../src/backend/native-request";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "entry:image-base": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:video-base": {
    model: {
      id: "sunra-veo-3",
      provider: "sunra",
      providerModel: "veo-3",
      name: "Veo 3",
      maker: "Google",
      kinds: [
        "video"
      ],
      aspects: [
        "9:16"
      ],
      durations: [
        4,
        8,
        12
      ],
      resolutions: [
        "720p"
      ],
      transparent: false
    },
    plan: {
      references: 3,
      start: true,
      end: true,
      transparent: false
    }
  },
  "entry:video-edits-no-start": null,
  "entry:video-edits-with-start": {
    model: {
      id: "sunra-veo-3",
      provider: "sunra",
      providerModel: "veo-3",
      name: "Veo 3",
      maker: "Google",
      kinds: [
        "video"
      ],
      aspects: [
        "9:16"
      ],
      durations: [
        4,
        8,
        12
      ],
      resolutions: [
        "720p"
      ],
      transparent: false
    },
    plan: {
      references: 0,
      start: true,
      end: false,
      transparent: false
    }
  },
  "entry:invalid-id-space": null,
  "entry:id-too-long": null,
  "entry:id-exact-120": {
    model: {
      id: "sunra-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      provider: "sunra",
      providerModel: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      name: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      maker: "Sunra",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1"
      ],
      durations: [],
      resolutions: [],
      transparent: false
    },
    plan: {
      references: 0,
      start: false,
      end: false,
      transparent: false
    }
  },
  "entry:unknown-type": null,
  "entry:no-known-aspects": null,
  "entry:image-no-capabilities": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: false
    },
    plan: {
      references: 0,
      start: false,
      end: false,
      transparent: false
    }
  },
  "entry:unset-references": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 4,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:max-ref-string": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 4,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:max-ref-fraction": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 0,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:max-ref-negative": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 0,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:name-blank": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "nano-banana-2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:name-long": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:maker-openai": {
    model: {
      id: "sunra-gpt-image-1",
      provider: "sunra",
      providerModel: "gpt-image-1",
      name: "Nano Banana 2",
      maker: "OpenAI",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:maker-flux": {
    model: {
      id: "sunra-flux-pro",
      provider: "sunra",
      providerModel: "flux-pro",
      name: "Nano Banana 2",
      maker: "Black Forest Labs",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:maker-kling": {
    model: {
      id: "sunra-kling-2",
      provider: "sunra",
      providerModel: "kling-2",
      name: "Nano Banana 2",
      maker: "Kuaishou",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:maker-unknown": {
    model: {
      id: "sunra-zzz-model",
      provider: "sunra",
      providerModel: "zzz-model",
      name: "Nano Banana 2",
      maker: "Sunra",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:resolution-fallback-missing": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "1K",
        "2K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:resolution-empty-fallback": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "",
        "1K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:resolution-long-dropped": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "1K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:resolutions-slice": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "r19",
        "r0",
        "r1",
        "r2",
        "r3",
        "r4",
        "r5",
        "r6",
        "r7",
        "r8",
        "r9",
        "r10",
        "r11",
        "r12",
        "r13",
        "r14"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "entry:durations-subsample": {
    model: {
      id: "sunra-veo-3",
      provider: "sunra",
      providerModel: "veo-3",
      name: "Veo 3",
      maker: "Google",
      kinds: [
        "video"
      ],
      aspects: [
        "9:16"
      ],
      durations: [
        1,
        3,
        4,
        6,
        7,
        9,
        10,
        12,
        14,
        15,
        17,
        18,
        20,
        21,
        23,
        25,
        26,
        28,
        29,
        31,
        32,
        34,
        36,
        37,
        39,
        40,
        42,
        43,
        45,
        47,
        48,
        50,
        51,
        53,
        54,
        56,
        58,
        59,
        61,
        62,
        64,
        65,
        67,
        69,
        70,
        72,
        73,
        75,
        76,
        78,
        80,
        81,
        83,
        84,
        86,
        87,
        89,
        91,
        92,
        94,
        95,
        97,
        98,
        100
      ],
      resolutions: [
        "720p"
      ],
      transparent: false
    },
    plan: {
      references: 3,
      start: true,
      end: true,
      transparent: false
    }
  },
  "entry:durations-empty-video": null,
  "entry:capabilities-nonarray": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Nano Banana 2",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: false
    },
    plan: {
      references: 0,
      start: false,
      end: false,
      transparent: false
    }
  },
  "entry:nonascii-fallback": {
    model: {
      id: "sunra-nano-banana-2",
      provider: "sunra",
      providerModel: "nano-banana-2",
      name: "Café Model",
      maker: "Google",
      kinds: [
        "image"
      ],
      aspects: [
        "1:1",
        "4:3",
        "16:9"
      ],
      durations: [],
      resolutions: [
        "2K",
        "1K",
        "4K"
      ],
      transparent: true
    },
    plan: {
      references: 8,
      start: false,
      end: false,
      transparent: true
    }
  },
  "fixed-plan:image": {
    references: 16,
    start: false,
    end: false,
    transparent: false
  },
  "fixed-plan:video": {
    references: 16,
    start: true,
    end: true,
    transparent: false
  }
};

const native = nativeInlineAdapter("workflows/sunra-catalog", "openbot_native_sunra_catalog_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "sunra-catalog-native-e2e");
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
  return JSON.stringify(left) === JSON.stringify(right);
}

const imageBase = {
  model_id: "nano-banana-2",
  type: "image",
  name: "Nano Banana 2",
  supported_aspect_ratios: ["16:9", "1:1", "bogus", "4:3"],
  capabilities: ["image-editing", "transparent-background"],
  supported_resolutions: ["1K", "2K", "4K"],
  default_resolution: "2K",
  max_ref_images: 8,
};

const videoBase = {
  model_id: "veo-3",
  type: "video",
  name: "Veo 3",
  supported_aspect_ratios: ["9:16"],
  capabilities: ["image-to-video", "reference-images", "end-frame"],
  supported_durations: [8, 4, 4, 12, 0, -1, 2.5, "x"],
  supported_resolutions: ["720p"],
  default_resolution: "720p",
  max_ref_images: 3,
};

const cases = [
  { name: "image-base", item: { ...imageBase } },
  { name: "video-base", item: { ...videoBase } },
  {
    name: "video-edits-no-start",
    item: { ...videoBase, capabilities: ["video-to-video"] },
  },
  {
    name: "video-edits-with-start",
    item: { ...videoBase, capabilities: ["video-to-video", "image-to-video"] },
  },
  { name: "invalid-id-space", item: { ...imageBase, model_id: "Bad Id!" } },
  { name: "id-too-long", item: { ...imageBase, model_id: "a".repeat(121) } },
  {
    name: "id-exact-120",
    item: {
      model_id: "b".repeat(120),
      type: "image",
      supported_aspect_ratios: ["1:1"],
    },
  },
  { name: "unknown-type", item: { ...imageBase, type: "audio" } },
  {
    name: "no-known-aspects",
    item: { ...imageBase, supported_aspect_ratios: ["2:1"] },
  },
  {
    name: "image-no-capabilities",
    item: { ...imageBase, capabilities: [], supported_durations: [5, 10] },
  },
  {
    name: "unset-references",
    item: { ...imageBase, max_ref_images: undefined },
  },
  {
    name: "max-ref-string",
    item: { ...imageBase, max_ref_images: "9" },
  },
  { name: "max-ref-fraction", item: { ...imageBase, max_ref_images: 2.5 } },
  { name: "max-ref-negative", item: { ...imageBase, max_ref_images: -3 } },
  { name: "name-blank", item: { ...imageBase, name: "   " } },
  { name: "name-long", item: { ...imageBase, name: "n".repeat(200) } },
  { name: "maker-openai", item: { ...imageBase, model_id: "gpt-image-1" } },
  { name: "maker-flux", item: { ...imageBase, model_id: "flux-pro" } },
  { name: "maker-kling", item: { ...imageBase, model_id: "kling-2" } },
  { name: "maker-unknown", item: { ...imageBase, model_id: "zzz-model" } },
  {
    name: "resolution-fallback-missing",
    item: { ...imageBase, default_resolution: "8K" },
  },
  {
    name: "resolution-empty-fallback",
    item: { ...imageBase, supported_resolutions: ["", "1K"], default_resolution: undefined },
  },
  {
    name: "resolution-long-dropped",
    item: { ...imageBase, supported_resolutions: ["1K", "this-resolution-is-too-long"], default_resolution: "1K" },
  },
  {
    name: "resolutions-slice",
    item: {
      ...imageBase,
      supported_resolutions: Array.from({ length: 20 }, (_, index) => `r${index}`),
      default_resolution: "r19",
    },
  },
  {
    name: "durations-subsample",
    item: {
      ...videoBase,
      supported_durations: Array.from({ length: 100 }, (_, index) => index + 1),
    },
  },
  {
    name: "durations-empty-video",
    item: { ...videoBase, supported_durations: [0, "x", 2.5] },
  },
  {
    name: "capabilities-nonarray",
    item: { ...imageBase, capabilities: "image-editing" },
  },
  {
    name: "nonascii-fallback",
    item: { ...imageBase, name: "Café Model" },
  },
];

for (const entry of cases) {
  const item = JSON.parse(JSON.stringify(entry.item));
  const expected = EXPECTED[`entry:${entry.name}`];
  const direct = native.api.sunraCatalogEntry(item, WORKFLOW_MEDIA_ASPECTS, WORKFLOW_MEDIA_CATALOG_DURATIONS_MAX);
  record(`entry:${entry.name}`, same(direct, expected) && same(sunraCatalogEntry(item), expected), true);
}

for (const kind of ["image", "video"] as const) {
  const expected = EXPECTED[`fixed-plan:${kind}`];
  const direct = native.decode("sunraFixedPlanNative", { op: "sunraFixedPlan", kind });
  record(`fixed-plan:${kind}`, same(direct, expected) && same(sunraFixedPlan(kind), expected), true);
}

const listCases = [
  { name: "records", value: [{}, { a: 1 }], expected: true },
  { name: "array-entry", value: [{}, []], expected: false },
  { name: "null-entry", value: [{}, null], expected: false },
  { name: "string-value", value: "text", expected: false },
  { name: "null-value", value: null, expected: false },
  { name: "missing-value", value: undefined, expected: false },
];

for (const entry of listCases) {
  record(`model-list:${entry.name}`, isSunraModelList(entry.value) === entry.expected, true);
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
  throw new Error(`${report.failed} sunra catalog case(s) differ. See ${join(outDir, "report.json")}`);
}
