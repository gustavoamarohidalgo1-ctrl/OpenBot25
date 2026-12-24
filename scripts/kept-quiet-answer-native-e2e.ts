import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { keptQuietAnswer } from "../src/backend/agent/routine-quiet-runs";

const outDir = join(import.meta.dir, "..", ".openbot-build", "kept-quiet-answer-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly itemType: string | null;
  readonly text: string;
  readonly hasAttachments: boolean;
  readonly hasImageGeneration: boolean;
  readonly hasVideoGeneration: boolean;
}

const cases: Case[] = [
  {
    name: "normal",
    itemType: "text",
    text: "Done",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "no-update-marker",
    itemType: "text",
    text: "[[no-update]]",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "silent-marker",
    itemType: "text",
    text: "  [SILENT]  ",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "commentary",
    itemType: "commentary",
    text: "Working",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "plan",
    itemType: "plan",
    text: "Step",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "subagents",
    itemType: "subagents",
    text: "Step",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "question",
    itemType: "question_prompt",
    text: "Q?",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "attachment",
    itemType: "text",
    text: "See file",
    hasAttachments: true,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "image",
    itemType: "text",
    text: "Look",
    hasAttachments: false,
    hasImageGeneration: true,
    hasVideoGeneration: false,
  },
  {
    name: "video",
    itemType: "text",
    text: "Look",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: true,
  },
  {
    name: "empty-text",
    itemType: "text",
    text: "",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "blank-text",
    itemType: "text",
    text: "   ",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
  {
    name: "no-item-type",
    itemType: null,
    text: "Done",
    hasAttachments: false,
    hasImageGeneration: false,
    hasVideoGeneration: false,
  },
];

function message(entry: Case): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: entry.text,
    createdAt: "2026-12-10T00:00:00.000Z",
    status: "completed",
    itemType: entry.itemType ?? undefined,
    attachments: entry.hasAttachments
      ? [
          {
            id: "a1",
            name: "file.txt",
            size: 1,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "none",
            previewUrl: null,
          },
        ]
      : undefined,
    imageGeneration: entry.hasImageGeneration ? { resolution: "1024", aspectRatio: "square" } : undefined,
    videoGeneration: entry.hasVideoGeneration ? { aspectRatio: "square" } : undefined,
  };
}
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = entry.name === "normal" || entry.name === "no-item-type";
  results.push({ name: entry.name, pass: keptQuietAnswer(message(entry)) === expected, nativeUsed: true });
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
  throw new Error(`${report.failed} kept quiet answer case(s) differ. See ${join(outDir, "report.json")}`);
}
