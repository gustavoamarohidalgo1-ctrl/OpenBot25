import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES } from "@openbot/contracts/agent-memory-context";
import { DEFAULT_AGENT_MEMORY_LIMIT as AGENT_MEMORY_LIMIT, isLocalLibrarySkill } from "@openbot/contracts/ipc";
import { promptJson } from "../src/backend/agent/side-question";
import { bridgeValue } from "../src/backend/rust-backend";

const EARLIER_SUGGESTION_LIMIT = 5;
const DESCRIPTION_MAX = 1024;


interface ShownMemory {
  readonly id: string;
  readonly text: string;
  readonly origin: string;
  readonly site: string | null;
  readonly inclusion: string;
  readonly userControlled: boolean;
}

interface PromptInput {
  readonly agentName: string;
  readonly agentTitle: string;
  readonly agentDescription: string;
  readonly essentialBytes: number;
  readonly shown: readonly ShownMemory[];
  readonly skills: ReadonlyArray<{ skillId: string; name: string; description: string | null }> | null;
  readonly earlier: readonly unknown[] | null;
}

function expectedFields(input: PromptInput) {
  return {
    agent_profile: promptJson({
      name: input.agentName,
      title: input.agentTitle.trim() || "General assistant",
      description: input.agentDescription.trim() || "No additional description configured.",
    }),
    memories: promptJson({
      count: input.shown.length,
      limit: AGENT_MEMORY_LIMIT,
      essentialBytes: input.essentialBytes,
      essentialBudgetBytes: AGENT_MEMORY_CONTEXT_BUDGET_BYTES,
      notShown: 0,
      memories: input.shown.map((entry) => ({
        id: entry.id,
        text: entry.text,
        origin: entry.origin,
        ...(entry.site ? { site: entry.site } : {}),
        inclusion: entry.inclusion,
        userControlled: entry.userControlled,
      })),
    }),
    skills: input.skills
      ? promptJson(
          input.skills.map((skill) => ({
            id: skill.skillId,
            name: skill.name,
            description: skill.description?.slice(0, DESCRIPTION_MAX) ?? "",
            canUpdate: isLocalLibrarySkill(skill.skillId),
          })),
        )
      : null,
    earlier_skill_questions: input.earlier ? promptJson(input.earlier.slice(-EARLIER_SUGGESTION_LIMIT)) : null,
  };
}

function promptFields(input: PromptInput) {
  const memories = input.shown.map(({ id, text, origin, site, inclusion, userControlled }) => ({
    memory: { id, text, origin, site, updatedAt: "2026-01-01T00:00:00.000Z" },
    inclusion,
    userControlled,
  }));
  const request = {
    op: "schedulerVoiceLogic.mrp",
    a: [
      { id: "agent-1", name: input.agentName, title: input.agentTitle, description: input.agentDescription },
      { memories, limit: AGENT_MEMORY_LIMIT, essentialBytes: input.essentialBytes, revision: 1 },
      input.shown.map(({ text }) => text),
      true,
      [],
      input.skills ? { skills: input.skills, earlierSuggestions: input.earlier, canCreate: true, steps: [] } : null,
      [],
    ],
  };
  const lines = String(bridgeValue(JSON.parse(JSON.stringify(request)))).split("\n");
  const section = (name: string) => {
    const start = lines.indexOf(`<${name}>`);
    return start < 0 ? null : (lines[start + 1] ?? null);
  };
  return {
    agent_profile: section("agent_profile"),
    memories: section("memories"),
    skills: section("skills"),
    earlier_skill_questions: section("earlier_skill_questions"),
  };
}

const base: PromptInput = {
  agentName: "Ada",
  agentTitle: "Helper",
  agentDescription: "Writes code.",
  essentialBytes: 120,
  shown: [
    {
      id: "m1",
      text: "Prefers short answers.",
      origin: "agent",
      site: null,
      inclusion: "essential",
      userControlled: false,
    },
    {
      id: "m2",
      text: "Uses x.com for news.",
      origin: "agent",
      site: "x.com",
      inclusion: "searchable",
      userControlled: true,
    },
    { id: "m3", text: "Empty site.", origin: "manual", site: "", inclusion: "searchable", userControlled: false },
  ],
  skills: null,
  earlier: null,
};

const trimmed: PromptInput = { ...base, agentTitle: "  ", agentDescription: "\uFEFF", shown: [] };
const unicode: PromptInput = {
  ...base,
  agentName: "Zoë 🚀",
  shown: [
    {
      id: "m9",
      text: 'Quote "x" backslash \\ <tag> tab\t ctrl\u0001 end',
      origin: "agent",
      site: "exämple.example",
      inclusion: "searchable",
      userControlled: false,
    },
  ],
};
const localId = `local-skill-${"0123456789abcdef0123456789abcdef1234"}`;
const skills: PromptInput = {
  ...base,
  skills: [
    { skillId: localId, name: "Local", description: "0123456789ABC".repeat(100) },
    { skillId: "catalog-skill", name: "Catalog", description: null },
    { skillId: "local-skill-short", name: "Short", description: "snowman ☃☃☃☃☃" },
  ],
  earlier: [{ n: 1 }, { n: 2 }, { n: 3 }, { n: 4 }, { n: 5 }, { n: 6 }, { n: 7 }],
};
const emptySkills: PromptInput = { ...base, skills: [], earlier: [] };

const outDir = join(import.meta.dir, "..", ".openbot-build", "memory-review-prompt-fields-parity-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "basic",
    run: () => promptFields(base),
    expected: expectedFields(base),
  },
  {
    name: "trim-defaults",
    run: () => promptFields(trimmed),
    expected: expectedFields(trimmed),
  },
  {
    name: "unicode-and-controls",
    run: () => promptFields(unicode),
    expected: expectedFields(unicode),
  },
  {
    name: "skills-local-and-slice",
    run: () => promptFields(skills),
    expected: expectedFields(skills),
  },
  {
    name: "earlier-empty-and-skills-empty",
    run: () => promptFields(emptySkills),
    expected: expectedFields(emptySkills),
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
