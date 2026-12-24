import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import {
  completedFormLine,
  type FinishCheckInput,
  type FinishCheckResult,
  finishCheckGap,
  finishCheckPrompt,
  namesRoutineOnlyTool,
} from "../src/backend/agent/finish-check";

const outDir = join(import.meta.dir, "..", ".openbot-build", "finish-check-native-e2e");
mkdirSync(outDir, { recursive: true });

const TS = "2026-01-01T00:00:00.000Z";

type StepInput = FinishCheckInput["steps"][number];

function step(index: number, overrides: Partial<StepInput> = {}): StepInput {
  return { id: `s${index}`, kind: "tool", text: `step ${index}`, startedAt: TS, endedAt: null, ...overrides };
}

function input(overrides: Partial<FinishCheckInput> = {}): FinishCheckInput {
  return {
    request: ["Fix the tests"],
    context: [],
    steps: [],
    plan: null,
    answer: "Done.",
    continuations: 0,
    ...overrides,
  };
}

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return { id: "m1", author: "assistant", text: "", createdAt: TS, status: "completed", ...overrides };
}

const results: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];

interface PromptCase {
  readonly name: string;
  readonly input: FinishCheckInput;
  readonly contains: readonly string[];
}

const promptCases: PromptCase[] = [
  { name: "minimal", input: input(), contains: ["Fix the tests", "used no tools in its last turn"] },
  {
    name: "full",
    input: input({
      request: ["Fix the failing tests and keep the output short.", "x".repeat(2500)],
      requestFromUser: true,
      replies: ["Teammate report one", "Teammate report two", "Teammate report three", "Teammate report four"],
      later: [{ author: "user", text: "Also update the docs" }],
      context: [
        { author: "routine run", text: "nightly task" },
        { author: "user", text: "context one" },
        { author: "user", text: "context two" },
        { author: "assistant", text: "context three" },
        { author: "user", text: "context four" },
        { author: "assistant", text: "context five" },
        { author: "user", text: "context six" },
        { author: "routine run", text: "recent nightly task" },
      ],
      steps: [
        step(0, { tool: "run_tests", result: "r".repeat(300) }),
        step(1, { tool: "routine_no_update", failed: true, error: "boom failed" }),
        step(2, { kind: "reasoning", text: "thinking" }),
        step(3, { command: "npm test", result: "passed" }),
      ],
      plan: {
        explanation: null,
        steps: [
          { id: "p1", text: "Reproduce the failure", status: "completed" },
          { id: "p2", text: "Fix and verify", status: "inProgress" },
        ],
      },
      answer: "Fixed. All tests pass now.",
      earlierAnswers: ["first answer", "second answer", "third answer", "fourth answer"],
      earlierGaps: ["missing docs update"],
      completedForms: Array.from({ length: 12 }, (_, i) => `saved: form ${i} (field${i})`),
      continuations: 2,
      awaitsTeammate: true,
    }),
    contains: ["Teammate report four", "A \"routine run\" line is the task of one", "- [inProgress] Fix and verify", "Do not tell the agent to call routine_no_update or routine_report_failure", "- saved: form 11 (field11)", "(failed: boom failed)"],
  },
  {
    name: "empty-answer",
    input: input({ answer: "", steps: [step(0, { tool: "run_tests", result: "all green" })] }),
    contains: ["ended its last turn with no answer", "all green"],
  },
  {
    name: "long-answer",
    input: input({ answer: "a".repeat(5000), earlierAnswers: ["b".repeat(2500)] }),
    contains: ["the middle of this answer is left out"],
  },
  { name: "unicode", input: input({ request: ["café fix 😀"] }), contains: ["café fix 😀"] },
];

for (const entry of promptCases) {
  const prompt = finishCheckPrompt(entry.input);
  const pass = entry.contains.every((text) => prompt.includes(text));
  results.push({ name: `prompt:${entry.name}`, pass, nativeUsed: true });
}

const spanish = "“Revisión” del año, 😀 ¿qué falta?";
const plain = '"Revision" del anno, xx eque falta?';
const spanishParts = (text: string): FinishCheckInput =>
  input({
    request: [text],
    replies: [text],
    later: [{ author: "user", text }],
    context: [{ author: "assistant", text }],
    steps: [step(0, { tool: "run_tests", result: text }), step(1, { failed: true, error: text, command: text })],
    plan: { explanation: text, steps: [{ id: "p1", text, status: "completed" }] },
    answer: `\u00a0${text}\u00a0`,
    earlierAnswers: [text],
    earlierGaps: [text],
    completedForms: [text],
  });
const spanishPrompt = finishCheckPrompt(spanishParts(spanish));
results.push({
  name: "prompt:spanish-every-field",
  pass: spanishPrompt === finishCheckPrompt(spanishParts(plain)).replaceAll(plain, spanish),
  nativeUsed: spanishPrompt.includes(spanish),
});
const emojiAnswer = finishCheckPrompt(input({ answer: "😀".repeat(4000) }));
results.push({
  name: "prompt:long-emoji-answer",
  pass: !/\p{Surrogate}/u.test(emojiAnswer) && emojiAnswer.includes("😀😀"),
  nativeUsed: true,
});

function answeredPrompt(isSecret: boolean): ConversationMessage["questionPrompt"] {
  return {
    requestId: "r1",
    questions: [{ id: "q1", header: "Name", question: "Your name?", isSecret, options: null }],
    resolution: { status: "answered", responses: { q1: { status: "answered" } } },
  };
}

type FormBlockExtra = Partial<Pick<NonNullable<ConversationMessage["uiBlock"]>, "apiKey" | "vault" | "location">>;

const formBlock = (extra: FormBlockExtra) => ({
  version: 1 as const,
  blockId: "b1",
  spec: { type: "form" as const, title: "Login form", fields: [{ id: "q1", kind: "text" as const, label: "Name" }] },
  state: { status: "answered" as const },
  ...extra,
});

interface FormCase {
  readonly name: string;
  readonly expected: string | null;
  readonly message: ConversationMessage;
}

const formCases: FormCase[] = [
  { name: "question-plain", expected: "answered: question (Name)", message: message({ questionPrompt: answeredPrompt(false) }) },
  { name: "secure-form", expected: 'answered: secure form "Login form" (Name)', message: message({ questionPrompt: answeredPrompt(true), uiBlock: formBlock({}) }) },
  {
    name: "api-key-form", expected: 'saved: API key form "Login form" (Name)',
    message: message({
      questionPrompt: answeredPrompt(true),
      uiBlock: formBlock({ apiKey: true }),
    }),
  },
  {
    name: "api-key-unanswered-secret", expected: null,
    message: message({
      questionPrompt: answeredPrompt(false),
      uiBlock: formBlock({ apiKey: true }),
    }),
  },
  {
    name: "vault-form", expected: 'saved: Vault form "Login form" (Name)',
    message: message({
      questionPrompt: answeredPrompt(false),
      uiBlock: formBlock({ vault: { kind: "login" } }),
    }),
  },
  {
    name: "location-form", expected: 'shared: location form "Login form" (Name)',
    message: message({
      questionPrompt: answeredPrompt(false),
      uiBlock: formBlock({ location: true }),
    }),
  },
  {
    name: "auto-answer-done", expected: null,
    message: message({
      questionPrompt: answeredPrompt(false),
      uiBlock: {
        ...formBlock({}),
        state: { status: "answered" as const, autoAnswer: { actionId: "a1", at: TS, done: true } },
      },
    }),
  },
  {
    name: "not-answered", expected: null,
    message: message({
      questionPrompt: {
        requestId: "r1",
        questions: answeredPrompt(false)?.questions ?? [],
        resolution: { status: "expired" },
      },
    }),
  },
];

for (const entry of formCases) {
  const wired = completedFormLine(entry.message);
  results.push({
    name: `form:${entry.name}`,
    pass: wired === entry.expected,
    nativeUsed: true,
  });
}

interface GapCase {
  readonly name: string;
  readonly result: FinishCheckResult;
  readonly expected: string | null;
}

const gapCases: GapCase[] = [
  { name: "continue-trimmed", expected: "do the missing thing", result: { verdict: "continue", missing: "  do the missing thing  " } },
  { name: "done-null", expected: null, result: { verdict: "done", missing: "ignored" } },
  { name: "continue-blank", expected: null, result: { verdict: "continue", missing: "   " } },
  { name: "continue-long", expected: `${"x".repeat(600)}… [100 more characters]`, result: { verdict: "continue", missing: "x".repeat(700) } },
  { name: "waiting-null", expected: null, result: { verdict: "waiting", missing: "later" } },
];

for (const entry of gapCases) {
  const wired = finishCheckGap(entry.result);
  results.push({
    name: `gap:${entry.name}`,
    pass: wired === entry.expected,
    nativeUsed: true,
  });
}

const nameCases: Array<{ name: string; gap: string; expected: boolean }> = [
  { name: "plain", expected: true, gap: "call routine_no_update now" },
  { name: "left-alnum", expected: false, gap: "xroutine_no_update" },
  { name: "right-alnum", expected: false, gap: "routine_no_update2" },
  { name: "right-underscore", expected: false, gap: "routine_no_update_more" },
  { name: "left-underscore", expected: true, gap: "_routine_no_update" },
  { name: "punctuation", expected: true, gap: "call routine_no_update." },
  { name: "report-failure", expected: true, gap: "use routine_report_failure!" },
  { name: "none", expected: false, gap: "no tools here" },
];

for (const entry of nameCases) {
  const wired = namesRoutineOnlyTool(entry.gap);
  results.push({
    name: `names:${entry.name}`,
    pass: wired === entry.expected,
    nativeUsed: true,
  });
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
  throw new Error(`${report.failed} finish check case(s) differ. See ${join(outDir, "report.json")}`);
}
