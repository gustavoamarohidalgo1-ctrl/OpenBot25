import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { higgsfieldCatalogEntry } from "../src/backend/workflows/higgsfield-catalog";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "text-limit": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [],
      transparent: false,
      inputs: [
        "frames",
        "references",
        "videos",
        "audios"
      ],
      frameCount: 2
    },
    plan: {
      referenceRole: "image_references",
      references: 4,
      start: true,
      end: true,
      videos: {
        role: "video_references",
        max: 2
      },
      audios: {
        role: "audio_references",
        max: 3
      }
    }
  },
  "text-limit-null": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [],
      transparent: false,
      inputs: [
        "frames",
        "references",
        "videos",
        "audios"
      ],
      frameCount: 2
    },
    plan: {
      referenceRole: "image_references",
      references: 16,
      start: true,
      end: true,
      videos: {
        role: "video_references",
        max: 3
      },
      audios: {
        role: "audio_references",
        max: 3
      }
    }
  },
  "role-texts": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [],
      transparent: false,
      inputs: [
        "frames",
        "references",
        "videos",
        "audios"
      ],
      frameCount: 2
    },
    plan: {
      referenceRole: "image_references",
      references: 16,
      start: true,
      end: true,
      videos: {
        role: "video_references",
        max: 3
      },
      audios: {
        role: "audio_references",
        max: 3
      }
    }
  },
  "catalog-durations": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        1,
        3,
        5,
        10
      ],
      resolutions: [],
      transparent: false,
      inputs: []
    },
    plan: {
      referenceRole: null,
      references: 0,
      start: false,
      end: false
    }
  },
  "video-durations-options": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        4,
        6,
        8
      ],
      resolutions: [],
      transparent: false,
      inputs: []
    },
    plan: {
      referenceRole: null,
      references: 0,
      start: false,
      end: false
    }
  },
  "video-durations-span": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        3,
        4,
        5,
        6,
        7
      ],
      resolutions: [],
      transparent: false,
      inputs: []
    },
    plan: {
      referenceRole: null,
      references: 0,
      start: false,
      end: false
    }
  },
  "video-durations-range": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [],
      transparent: false,
      inputs: []
    },
    plan: {
      referenceRole: null,
      references: 0,
      start: false,
      end: false
    }
  },
  "resolution-and-option-choices": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [
        "1080p",
        "720p"
      ],
      transparent: false,
      options: [
        {
          name: "style",
          kind: "choice",
          values: [
            "auto",
            "cinematic",
            "anime"
          ],
          default: "cinematic"
        },
        {
          name: "enhance",
          kind: "switch",
          values: [
            "off",
            "on"
          ],
          default: "on"
        }
      ],
      inputs: []
    },
    plan: {
      referenceRole: null,
      references: 0,
      start: false,
      end: false,
      resolution: {
        param: "resolution",
        values: {
          "1080p": "1080p",
          "720p": "720p"
        }
      },
      options: {
        style: {
          auto: "auto",
          cinematic: "cinematic",
          anime: "anime"
        },
        enhance: {
          off: false,
          on: true
        }
      }
    }
  },
  "chosen-modes": {
    model: {
      id: "higgsfield-my_model_v2_final-3",
      provider: "higgsfield",
      providerModel: "my_model_v2_final-3",
      name: "My Model V2 Final 3",
      maker: "Higgsfield",
      kinds: [
        "video"
      ],
      aspects: [
        "16:9"
      ],
      durations: [
        2,
        3,
        4,
        5
      ],
      resolutions: [],
      transparent: false,
      options: [
        {
          name: "mode",
          kind: "choice",
          values: [
            "text-to-video",
            "image-to-video",
            "reference-to-video",
            "omni_reference"
          ],
          default: "text-to-video"
        }
      ],
      inputs: [
        "frames",
        "references",
        "videos",
        "audios"
      ],
      frameCount: 2,
      modes: [
        {
          value: "text-to-video",
          inputs: []
        },
        {
          value: "image-to-video",
          inputs: [
            "frames"
          ]
        },
        {
          value: "reference-to-video",
          inputs: [
            "references",
            "videos",
            "audios"
          ]
        },
        {
          value: "omni_reference",
          inputs: [
            "frames",
            "references",
            "videos",
            "audios"
          ]
        }
      ]
    },
    plan: {
      referenceRole: "image_references",
      references: 16,
      start: true,
      end: true,
      mode: {
        text: "text-to-video",
        frames: "image-to-video",
        references: "reference-to-video"
      },
      modes: {
        "text-to-video": [],
        "image-to-video": [
          "frames"
        ],
        "reference-to-video": [
          "references",
          "videos",
          "audios"
        ],
        omni_reference: [
          "frames",
          "references",
          "videos",
          "audios"
        ]
      },
      videos: {
        role: "video_references",
        max: 3
      },
      audios: {
        role: "audio_references",
        max: 3
      },
      options: {
        mode: {
          "text-to-video": "text-to-video",
          "image-to-video": "image-to-video",
          "reference-to-video": "reference-to-video",
          omni_reference: "omni_reference"
        }
      }
    }
  }
};

const parameters = [
  { name: "resolution", options: ["720p", "1080p"], default: "1080p" },
  { name: "quality", options: ["1k", "2k"], default: "2k" },
  { name: "style", options: ["auto", "cinematic", "anime"], default: "cinematic" },
  { name: "enhance", type: "boolean", default: true },
  { name: "seed", options: ["a", "b"] },
];
const modeParameter = {
  name: "mode",
  options: ["text-to-video", "image-to-video", "reference-to-video", "omni_reference"],
};
const roles = ["start_image", "end_image", "image_references", "video_references", "audio_references"];

function entryOf(item: DynamicRecord) {
  return higgsfieldCatalogEntry({
    id: "my_model_v2_final-3",
    output_type: "video",
    name: "",
    provider_name: "",
    aspect_ratios: ["16:9"],
    parameters: [],
    medias: [],
    duration_range: { min: 2, max: 5 },
    ...item,
  });
}

const cases = [
  {
    name: "text-limit",
    run: () =>
      entryOf({ medias: [{ roles, description: "Media roles: image_references — at most 4 images | video_references — max 2" }] }),
  },
  { name: "text-limit-null", run: () => entryOf({ medias: [{ roles }] }) },
  {
    name: "role-texts",
    run: () => entryOf({ medias: [{ roles, description: "Media roles: plain text without separators" }] }),
  },
  { name: "catalog-durations", run: () => entryOf({ parameters: [{ name: "duration", options: [5, 1, 10, 5, 3] }] }) },
  {
    name: "video-durations-options",
    run: () => entryOf({ durations: [9], parameters: [{ name: "duration", options: [4, 6, 8] }] }),
  },
  {
    name: "video-durations-span",
    run: () =>
      entryOf({
        duration_range: null,
        durations: [],
        parameters: [{ name: "duration", description: "Between (3 - 7) seconds" }],
      }),
  },
  { name: "video-durations-range", run: () => entryOf({}) },
  { name: "resolution-and-option-choices", run: () => entryOf({ parameters }) },
  { name: "chosen-modes", run: () => entryOf({ parameters: [modeParameter], medias: [{ roles }] }) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "higgsfield-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} higgsfield-helpers-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
