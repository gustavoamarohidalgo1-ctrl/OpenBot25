import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { TurnContext } from "../src/backend/agent/turn-context";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "turn-context-native-e2e");
mkdirSync(outDir, { recursive: true });

interface DecodeCase {
  readonly name: string;
  readonly input: unknown;
}

const memoryCases: DecodeCase[] = [
  {
    name: "valid-context",
    input: {
      memoryContext: {
        memories: [
          { id: "m1", text: "one", origin: "automatic" },
          { id: "m2", text: "two", origin: "manual", site: "example.com" },
        ],
        storedCount: 12,
        limit: 50,
      },
    }
  },
  {
    name: "filtered-entries",
    input: {
      memoryContext: {
        memories: [
          { id: "m1", text: "one", origin: "automatic" },
          { id: "m2", text: "bad origin", origin: "imported" },
          { text: "no id", origin: "manual" },
          "junk",
          { id: "m3", text: 42, origin: "manual" },
        ],
        storedCount: 3,
        limit: 10,
      },
    }
  },
  { name: "missing-counts", input: { memoryContext: { memories: [] } } },
  {
    name: "count-nonnumber",
    input: { memoryContext: { memories: [], storedCount: "3", limit: 10 } }
  },
  {
    name: "memories-not-array",
    input: { memoryContext: { memories: "x", storedCount: 1, limit: 2 } }
  },
  { name: "no-context", input: {} },
  { name: "null-params", input: null },
  {
    name: "nonascii-fallback",
    input: { memoryContext: { memories: [{ id: "m1", text: "café", origin: "automatic" }], storedCount: 1, limit: 2 } }
  },
];

const sectionCases: DecodeCase[] = [
  {
    name: "valid-section",
    input: { name: "Team", members: [{ id: "a1", name: "Ada", title: "Writer" }] }
  },
  {
    name: "filtered-members",
    input: {
      name: "Team",
      members: [
        { id: "a1", name: "Ada", title: "Writer" },
        { id: "a2", name: "Bo" },
        "junk",
        { id: 3, name: "Cy", title: "Dev" },
      ],
    }
  },
  { name: "empty-members", input: { name: "Team", members: [] } },
  { name: "all-filtered", input: { name: "Team", members: [{ id: "a1" }] } },
  { name: "missing-name", input: { members: [{ id: "a1", name: "Ada", title: "Writer" }] } },
  { name: "members-not-array", input: { name: "Team", members: "x" } },
  { name: "null-value", input: null },
  {
    name: "nonascii-fallback",
    input: { name: "Team", members: [{ id: "a1", name: "Renée", title: "Writer" }] }
  },
];

const fileCases: DecodeCase[] = [
  { name: "valid-file", input: { fileName: "AGENTS.md", text: "rules", truncated: false } },
  { name: "claude-file", input: { fileName: "CLAUDE.md", text: "rules", truncated: true } },
  { name: "bad-name", input: { fileName: "README.md", text: "rules", truncated: false } },
  { name: "empty-text", input: { fileName: "AGENTS.md", text: "", truncated: false } },
  { name: "text-nonstring", input: { fileName: "AGENTS.md", text: 42, truncated: false } },
  { name: "truncated-nonbool", input: { fileName: "AGENTS.md", text: "rules", truncated: "no" } },
  { name: "null-value", input: null },
  {
    name: "nonascii-fallback",
    input: { fileName: "AGENTS.md", text: "café rules", truncated: false }
  },
];

const carriesCases: DecodeCase[] = [
  { name: "with-section", input: { sectionTeammates: { name: "T", members: [] } } },
  { name: "with-null-section", input: { sectionTeammates: null } },
  { name: "without-section", input: { other: 1 } },
  { name: "null-params", input: null },
  { name: "array-params", input: [1, 2] },
];

function lines(params: unknown): string[] {
  const context = new TurnContext();
  context.set("thread-1", params, false);
  return context.take("thread-1");
}

const inputs = [
  ...memoryCases.map((entry) => ({ name: `memory:${entry.name}`, params: entry.input })),
  ...sectionCases.map((entry) => ({ name: `section:${entry.name}`, params: { sectionTeammates: entry.input } })),
  ...fileCases.map((entry) => ({ name: `file:${entry.name}`, params: { instructionsFile: entry.input } })),
  ...carriesCases.map((entry) => ({ name: `carries:${entry.name}`, params: entry.input })),
];

const EXPECTED: Readonly<Record<string, string>> = {
  "memory:valid-context": "sha256:1ab4882a8efc117f12dc7d411bd39d3b898792401d998113a3e86f941496bdf2",
  "memory:filtered-entries": "sha256:88d6329d4671aa5a86b316df01df0a916eeb1a99684077c4a324cf9adcd3d124",
  "memory:missing-counts": "[]",
  "memory:count-nonnumber": "[]",
  "memory:memories-not-array": "[]",
  "memory:no-context": "[]",
  "memory:null-params": "[]",
  "memory:nonascii-fallback": "sha256:5dc4ac514f877952334d03eec542a0aecc2457a818e8ba94664e1d1a33287166",
  "section:valid-section":
    '["<openbot_section_teammates>\\nYou and these agents share a sidebar section. This list replaces any earlier one. For work you cannot finish alone, send it to a suitable section teammate first. Go outside the section only when no section teammate fits, more expertise is needed, or the user names another agent. Named recipients and replies take priority.\\n{\\"section\\":\\"Team\\",\\"agents\\":[{\\"id\\":\\"a1\\",\\"name\\":\\"Ada\\",\\"title\\":\\"Writer\\"}]}\\n</openbot_section_teammates>"]',
  "section:filtered-members":
    '["<openbot_section_teammates>\\nYou and these agents share a sidebar section. This list replaces any earlier one. For work you cannot finish alone, send it to a suitable section teammate first. Go outside the section only when no section teammate fits, more expertise is needed, or the user names another agent. Named recipients and replies take priority.\\n{\\"section\\":\\"Team\\",\\"agents\\":[{\\"id\\":\\"a1\\",\\"name\\":\\"Ada\\",\\"title\\":\\"Writer\\"}]}\\n</openbot_section_teammates>"]',
  "section:empty-members": "[]",
  "section:all-filtered": "[]",
  "section:missing-name": "[]",
  "section:members-not-array": "[]",
  "section:null-value": "[]",
  "section:nonascii-fallback":
    '["<openbot_section_teammates>\\nYou and these agents share a sidebar section. This list replaces any earlier one. For work you cannot finish alone, send it to a suitable section teammate first. Go outside the section only when no section teammate fits, more expertise is needed, or the user names another agent. Named recipients and replies take priority.\\n{\\"section\\":\\"Team\\",\\"agents\\":[{\\"id\\":\\"a1\\",\\"name\\":\\"Renée\\",\\"title\\":\\"Writer\\"}]}\\n</openbot_section_teammates>"]',
  "file:valid-file":
    '["<openbot_agent_instructions>\\nYour instruction file, AGENTS.md at your workspace root: your Instructions, as they are now. This text replaces any earlier text of the file:\\n<agent_instructions>\\nrules\\n</agent_instructions>\\n</openbot_agent_instructions>"]',
  "file:claude-file":
    '["<openbot_agent_instructions>\\nYour instruction file, CLAUDE.md at your workspace root: your Instructions, as they are now. This text replaces any earlier text of the file:\\n<agent_instructions>\\nrules\\n</agent_instructions>\\nThis is the start of the file only; read the rest in CLAUDE.md.\\n</openbot_agent_instructions>"]',
  "file:bad-name": "[]",
  "file:empty-text": "[]",
  "file:text-nonstring": "[]",
  "file:truncated-nonbool": "[]",
  "file:null-value": "[]",
  "file:nonascii-fallback":
    '["<openbot_agent_instructions>\\nYour instruction file, AGENTS.md at your workspace root: your Instructions, as they are now. This text replaces any earlier text of the file:\\n<agent_instructions>\\ncafé rules\\n</agent_instructions>\\n</openbot_agent_instructions>"]',
  "carries:with-section": "[]",
  "carries:with-null-section": "[]",
  "carries:without-section": "[]",
  "carries:null-params": "[]",
  "carries:array-params": "[]",
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

const cases = inputs.map(({ name, params }) => ({
  name,
  check: () => assert.equal(outcome(() => lines(params)), EXPECTED[name]),
}));

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
