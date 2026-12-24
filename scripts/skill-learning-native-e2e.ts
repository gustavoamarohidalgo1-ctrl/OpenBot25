import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "skill-learning-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const TOO_LONG = "The skill is too long to write again, so the review does not rewrite it.";

function reviseProblem(instructions: string): unknown {
  const plan = bridgeValue({
    op: "schedulerVoiceLogic.mlc",
    a: [{ skillId: "skill", description: "d", instructions, revision: 1 }, "d", instructions],
  });
  return typeof plan === "object" && plan !== null && "problem" in plan ? plan.problem : plan;
}

const reviseCases = [
  { name: "short-instructions", instructions: "short skill text", expected: "" },
  { name: "empty-instructions", instructions: "", expected: "" },
  { name: "exactly-at-room-limit", instructions: "x".repeat(10_000), expected: "" },
  { name: "one-over-room-limit", instructions: "x".repeat(10_001), expected: TOO_LONG },
  { name: "padded-at-limit", instructions: `  ${"y".repeat(10_000)}  \n`, expected: "" },
  { name: "padded-over-limit", instructions: `  ${"y".repeat(10_001)}`, expected: TOO_LONG },
  { name: "nonascii", instructions: `café ${"z".repeat(100)}`, expected: "" },
];
for (const entry of reviseCases) check(`revise:${entry.name}`, () => reviseProblem(entry.instructions), entry.expected);

function keepsSkill(before: string, after: string): boolean {
  try {
    bridgeValue({
      op: "memoryFlow.skillWriterResult",
      json: { description: "d", instructions: after },
      currentInstructions: before,
    });
    return true;
  } catch {
    return false;
  }
}

const keepsCases = [
  { name: "identical", before: "same text here", after: "same text here", expected: true },
  { name: "drop-within-share", before: "a".repeat(1000), after: "a".repeat(800), expected: true },
  { name: "drop-beyond-share", before: "a".repeat(1000), after: "a".repeat(700), expected: false },
  { name: "growth-keeps", before: "short", after: "much longer text now", expected: true },
  { name: "trimmed-comparison", before: `  ${"b".repeat(500)}  `, after: `${"b".repeat(400)}\n`, expected: true },
  { name: "nonascii", before: "café skill text", after: "cafe skill text", expected: true },
];
for (const entry of keepsCases) check(`keeps:${entry.name}`, () => keepsSkill(entry.before, entry.after), entry.expected);

const writerPrompt = (action: "create" | "update", current: object | null) =>
  String(
    bridgeValue({
      op: "memoryFlow.skillWriterPrompt",
      agent: { name: "Agent", title: "", description: "" },
      suggestion: { action, name: "Deploys", message: "lesson" },
      messages: [],
      current,
    }),
  );
check(
  "prompt:create",
  () =>
    writerPrompt("create", null).startsWith(
      'You keep the skills of the agent in this profile. A review of the chat below found a lesson for a new skill "Deploys". Write the skill. You cannot use tools here.\n',
    ),
  true,
);
check(
  "prompt:update",
  () =>
    writerPrompt("update", { skillId: "skill", description: "d", instructions: "i", revision: 1 }).includes(
      '<current_skill>\n{"description":"d","instructions":"i"}\n</current_skill>',
    ),
  true,
);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} skill-learning case(s) differ. See ${join(outDir, "report.json")}`);
