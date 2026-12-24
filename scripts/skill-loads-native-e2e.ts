import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { shownFileCommands, skillLoads } from "../src/backend/agent/skill-loads";

const outDir = join(import.meta.dir, "..", ".openbot-build", "skill-loads-native-e2e");
mkdirSync(outDir, { recursive: true });

interface LoadCase {
  readonly name: string;
  readonly item: unknown;
  readonly filePaths: unknown[];
}

const loadCases: LoadCase[] = [
  { name: "skill-tool-valid", item: { type: "toolCall", name: "Skill", skill: "alpha" }, filePaths: [] },
  {
    name: "skill-tool-openbot-prefix",
    item: { type: "toolCall", name: "Skill", skill: "openbot:alpha" },
    filePaths: [],
  },
  { name: "skill-tool-agents-prefix", item: { type: "toolCall", name: "Skill", skill: "agents:beta" }, filePaths: [] },
  { name: "skill-tool-plugin", item: { type: "toolCall", name: "Skill", skill: "myorg:alpha" }, filePaths: [] },
  { name: "skill-tool-invalid", item: { type: "toolCall", name: "Skill", skill: "bad name!" }, filePaths: [] },
  { name: "skill-tool-numeric", item: { type: "toolCall", name: "Skill", skill: 42 }, filePaths: [] },
  {
    name: "skill-status-failed",
    item: { type: "toolCall", name: "Skill", skill: "alpha", status: "failed" },
    filePaths: [],
  },
  {
    name: "skill-status-declined",
    item: { type: "commandExecution", status: "declined", command: "cat skills/a/SKILL.md" },
    filePaths: [],
  },
  {
    name: "bash-cat",
    item: { type: "commandExecution", command: "cat /home/u/.agents/skills/alpha/SKILL.md" },
    filePaths: [],
  },
  {
    name: "bash-sed-in-place",
    item: { type: "commandExecution", command: "sed -i 's/x/y/' /p/skills/beta/SKILL.md" },
    filePaths: [],
  },
  {
    name: "bash-multi",
    item: { type: "commandExecution", command: "cat a/skills/one/SKILL.md && cat b/skills/two/SKILL.md; ls" },
    filePaths: [],
  },
  {
    name: "bash-redirect",
    item: { type: "commandExecution", command: "cat skills/gamma/SKILL.md > out.txt" },
    filePaths: [],
  },
  {
    name: "bash-echo-not-read",
    item: { type: "commandExecution", command: "echo skills/zeta/SKILL.md" },
    filePaths: [],
  },
  { name: "bash-quoted", item: { type: "commandExecution", command: "cat 'skills/eta/SKILL.md'" }, filePaths: [] },
  {
    name: "bash-bak-suffix",
    item: { type: "commandExecution", command: "cat skills/theta/SKILL.md.bak" },
    filePaths: [],
  },
  {
    name: "bash-name-tool",
    item: { type: "toolCall", name: "Bash", command: "cat skills/iota/SKILL.md" },
    filePaths: [],
  },
  {
    name: "bash-windows-path",
    item: { type: "commandExecution", command: "cat C:\\Users\\u\\.agents\\skills\\kappa\\SKILL.md" },
    filePaths: [],
  },
  {
    name: "bash-dedupe",
    item: { type: "commandExecution", command: "cat a/skills/one/SKILL.md; cat b/skills/one/SKILL.md" },
    filePaths: [],
  },
  {
    name: "read-tool-arguments",
    item: { type: "toolCall", name: "Read", arguments: { path: "/x/skills/delta/SKILL.md" } },
    filePaths: [],
  },
  {
    name: "read-toolkind-filepaths",
    item: { type: "toolCall", name: "Other", toolKind: "read", arguments: {} },
    filePaths: ["/y/skills/epsilon/SKILL.md", 123],
  },
  {
    name: "read-non-skill-path",
    item: { type: "toolCall", name: "Read", arguments: { path: "/x/other/file.txt" } },
    filePaths: [],
  },
  { name: "item-not-record", item: "just a string", filePaths: [] },
  { name: "item-null", item: null, filePaths: [] },
];

const shownCases: Array<{ name: string; line: string }> = [
  { name: "shown-multi", line: "cat a.txt && ls -la; cat b.txt | head -5" },
  { name: "shown-sed-in-place", line: "sed -i s/x/y/ file.txt" },
  { name: "shown-sed-print", line: "sed -n 1p file.txt" },
  { name: "shown-sed-in-place-long", line: "sed --in-place s/x/y/ file.txt" },
  { name: "shown-echo-redirect", line: "echo hi > out" },
  { name: "shown-empty", line: "" },
  { name: "shown-separators-only", line: "&&&" },
  { name: "shown-cat-redirect", line: "cat a.txt>out.txt" },
  { name: "shown-get-content", line: "Get-Content file.txt" },
  { name: "shown-gc", line: "gc file.txt" },
  { name: "shown-catalog", line: "catalog file.txt" },
  { name: "shown-cat-eol", line: "cat" },
  { name: "shown-paren-boundary", line: "(cat file.txt)" },
  { name: "shown-head-pipe", line: "head -5 skills/alpha/SKILL.md" },
];

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
for (const entry of loadCases) {
  process.env.OPENBOT_SKILL_LOADS_DISABLED = "1";
  const expected = skillLoads(entry.item, entry.filePaths);
  delete process.env.OPENBOT_SKILL_LOADS_DISABLED;
  const native = skillLoads(entry.item, entry.filePaths);
  process.env.OPENBOT_SKILL_LOADS_DISABLED = "1";
  const fallback = skillLoads(entry.item, entry.filePaths);
  delete process.env.OPENBOT_SKILL_LOADS_DISABLED;
  results.push({
    name: `loads:${entry.name}`,
    pass: JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback),
  });
}
for (const entry of shownCases) {
  process.env.OPENBOT_SKILL_LOADS_DISABLED = "1";
  const expected = shownFileCommands(entry.line);
  delete process.env.OPENBOT_SKILL_LOADS_DISABLED;
  const native = shownFileCommands(entry.line);
  process.env.OPENBOT_SKILL_LOADS_DISABLED = "1";
  const fallback = shownFileCommands(entry.line);
  delete process.env.OPENBOT_SKILL_LOADS_DISABLED;
  results.push({
    name: `shown:${entry.name}`,
    pass: JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback),
  });
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} skill load case(s) differ. See ${join(outDir, "report.json")}`);
}
