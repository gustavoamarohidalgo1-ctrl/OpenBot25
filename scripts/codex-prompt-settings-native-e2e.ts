import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { CODEX_UNFIT_SKILLS, codexPromptSettings } from "../src/backend/agent/codex-prompt-settings";

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-prompt-settings-native-e2e");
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

interface SettingsCase {
  readonly name: string;
  readonly read: DynamicRecord | null;
}

const cases: SettingsCase[] = [
  { name: "null-read", read: null },
  { name: "empty-read", read: {} },
  {
    name: "reasoning-summary-present",
    read: { config: { model_reasoning_summary: "low" } }
  },
  {
    name: "reasoning-summary-nonstring",
    read: { config: { model_reasoning_summary: true } }
  },
  {
    name: "config-not-record",
    read: { config: "junk" }
  },
  {
    name: "own-entries-plus-unfit",
    read: {
      config: {
        skills: {
          config: [
            { name: "openai-docs", enabled: true, path: "/skills/openai-docs/SKILL.md" },
            { name: "custom", path: "/skills/custom/SKILL.md" },
          ],
        },
      },
    }
  },
  {
    name: "folder-match-absolute",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "/x/visualize/SKILL.md" }],
        },
      },
    }
  },
  {
    name: "folder-match-relative",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "visualize/SKILL.md" }],
        },
      },
    }
  },
  {
    name: "folder-match-root-file",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "/SKILL.md" }],
        },
      },
    }
  },
  {
    name: "folder-trailing-slash-path",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "/skills/visualize/" }],
        },
      },
    }
  },
  {
    name: "bare-filename-path",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "SKILL.md" }],
        },
      },
    }
  },
  {
    name: "all-unfit-covered-by-name",
    read: {
      config: {
        model_reasoning_summary: "high",
        skills: {
          config: CODEX_UNFIT_SKILLS.map((name) => ({ name })),
        },
      },
    }
  },
  {
    name: "empty-own-config",
    read: { config: { skills: { config: [] } } }
  },
  {
    name: "own-config-not-array",
    read: { config: { skills: { config: "junk" } } }
  },
  {
    name: "non-record-entries-filtered",
    read: {
      config: {
        skills: {
          config: ["junk", 42, null, { name: "work-pets:pets", path: 42 }],
        },
      },
    }
  },
  {
    name: "windows-shaped-paths-posix",
    read: {
      config: {
        skills: {
          config: [{ name: "other", path: "C:\\skills\\visualize\\SKILL.md" }],
        },
      },
    }
  },
  {
    name: "unicode-skill",
    read: {
      config: {
        skills: {
          config: [
            { name: "café “ñ” 😀", path: "/Users/José/e\u0301/SKILL.md", nota: "año\u00a0" },
            { name: "otra", path: "/Users/José/visualize/SKILL.md" },
          ],
        },
      },
    },
  },
  {
    name: "nonascii",
    read: {
      config: {
        skills: {
          config: [{ name: "café-skill", path: "/skills/café/SKILL.md" }],
        },
      },
    }
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "null-read": { "features.tool_suggest": false, "features.recommended_plugins": false },
  "empty-read": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "reasoning-summary-present": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "reasoning-summary-nonstring": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "config-not-record": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "own-entries-plus-unfit": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: true, path: "/skills/openai-docs/SKILL.md" },
      { name: "custom", path: "/skills/custom/SKILL.md" },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "folder-match-absolute": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "/x/visualize/SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "folder-match-relative": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "visualize/SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "folder-match-root-file": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "/SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "folder-trailing-slash-path": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "/skills/visualize/" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "bare-filename-path": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "all-unfit-covered-by-name": { "features.tool_suggest": false, "features.recommended_plugins": false },
  "empty-own-config": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "own-config-not-array": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "non-record-entries-filtered": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "work-pets:pets", path: 42 },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "windows-shaped-paths-posix": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "other", path: "C:\\skills\\visualize\\SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  "unicode-skill": {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "café “ñ” 😀", path: "/Users/José/e\u0301/SKILL.md", nota: "año\u00a0" },
      { name: "otra", path: "/Users/José/visualize/SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
  nonascii: {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": [
      { name: "café-skill", path: "/skills/café/SKILL.md" },
      { name: "openai-docs", enabled: false },
      { name: "plugin-management:plugin-management", enabled: false },
      { name: "visualize:visualize", enabled: false },
      { name: "work-pets:create-pet", enabled: false },
      { name: "work-pets:pets", enabled: false },
      { name: "work-pets:update-pet", enabled: false },
    ],
  },
};

for (const entry of cases) {
  record(entry.name, same(codexPromptSettings(entry.read), EXPECTED[entry.name]), true);
}

const nullCheck = codexPromptSettings(null);
record(
  "direct:null-read",
  same(nullCheck, { "features.tool_suggest": false, "features.recommended_plugins": false }),
  nullCheck !== undefined,
);
const emptyCheck = codexPromptSettings({});
record(
  "direct:empty-read",
  same(emptyCheck, {
    "features.tool_suggest": false,
    "features.recommended_plugins": false,
    model_reasoning_summary: "auto",
    "skills.config": CODEX_UNFIT_SKILLS.map((name) => ({ name, enabled: false })),
  }),
  emptyCheck !== undefined,
);

const hostPlatform = process.platform;
Object.defineProperty(process, "platform", { value: "win32" });
const ownWindowsSkill = { name: "otra", path: "C:\\Users\\José\\visualize\\SKILL.md" };
const windowsSettings = codexPromptSettings({ config: { skills: { config: [ownWindowsSkill] } } });
Object.defineProperty(process, "platform", { value: hostPlatform });
record(
  "windows-paths",
  same(windowsSettings["skills.config"], [
    ownWindowsSkill,
    ...CODEX_UNFIT_SKILLS.filter((name) => name !== "visualize:visualize").map((name) => ({ name, enabled: false })),
  ]),
  true,
);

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
  throw new Error(`${report.failed} codex prompt settings case(s) differ. See ${join(outDir, "report.json")}`);
}
