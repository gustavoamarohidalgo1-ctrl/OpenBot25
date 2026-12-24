import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import type { MemoryReviewBase } from "../src/backend/agent/agent-memories-types";
import type { SkillReviewInput } from "../src/backend/agent/memory-review-prompt";
import { attemptNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const flow = <T>(op: string, input: object) =>
  attemptNative(() => bridgeValue({ op: `memoryFlow.${op}`, ...input }) as T);
const logic = <T>(op: string, ...a: unknown[]) =>
  attemptNative(() => bridgeValue({ op: `schedulerVoiceLogic.${op}`, a: JSON.parse(JSON.stringify(a)) }) as T);

type SuggestionPlan = { kind: string; index?: number; suggestion?: object };
type ReviewOutcome = { operations: object[]; suggestion: object | null };
type RedactedTexts = { path: string; title: string | null; name: string | null };

const turnEndedPlanNative = (input: object) => flow<object>("turnEndedPlan", input);
const startDecisionNative = (input: object) => flow<string>("startDecision", input);
const idleDecisionNative = (input: object) => flow<boolean>("idleDecision", input);
const firstWaitingKeyNative = (conversations: object[]) => flow<string | null>("firstWaitingKey", { conversations });
const suggestionPlanNative = (messages: ConversationMessage[], messageId: string) =>
  flow<SuggestionPlan>("suggestionPlan", { messages, messageId });
const earlierSkillLinesNative = (messages: ConversationMessage[]) => flow<string[]>("earlierSkillLines", { messages });
const skillWriterResultNative = (input: { json: object; currentInstructions?: string }) =>
  flow<object>("skillWriterResult", { currentInstructions: null, ...input });
const reviewOutcomeNative = (input: object) => flow<ReviewOutcome>("reviewOutcome", input);
const skillSuggestionConversationMessageNative = (input: object) =>
  flow<ConversationMessage>("skillSuggestionMessage", input);
const learnCurrentDecisionNative = (input: Record<string, string>) =>
  logic<{ problem: string }>(
    "mlc",
    { description: input.currentDescription, instructions: input.currentInstructions },
    input.shownDescription,
    input.shownInstructions,
  )?.problem;
const learnCapacityNative = (input: Record<string, boolean>) =>
  logic<boolean>("mlp", input.userAsked, input.busy, input.hasSpare, input.stopping);
const skillEventMessageNative = (input: { turnId: string; createdAt: string; event: object; text: string }) =>
  logic<ConversationMessage>("msm", input.turnId, input.createdAt, input.event, input.text);
const redactedStepNative = (step: object, texts: RedactedTexts) =>
  logic<object>("mrs", step, texts.path, texts.title, texts.name);
const buildReviewPrompt = (
  reviewed: object,
  reviewBase: MemoryReviewBase,
  chat: ConversationMessage[],
  skills?: SkillReviewInput,
  steps: object[] = [],
) => {
  const texts = reviewBase.memories.map((entry) => entry.memory.text);
  const prompt = logic<string>("mrp", reviewed, reviewBase, texts, true, chat, skills ?? null, steps);
  assert.ok(prompt);
  return prompt;
};

const OUT = resolve(import.meta.dirname, "../.openbot-build/memory-review-core-e2e");
const results: { name: string; pass: boolean; detail?: unknown }[] = [];

function check(name: string, run: () => unknown): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

const LOCAL_SKILL_ID = "local-skill-123e4567-e89b-1234-5678-1234567890ab";

function message(
  partial: Partial<ConversationMessage> & Pick<ConversationMessage, "id" | "author" | "text">,
): ConversationMessage {
  const base: ConversationMessage = {
    id: partial.id,
    author: partial.author,
    text: partial.text,
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
  };
  return Object.assign(base, partial);
}

const skillInput: SkillReviewInput = {
  skills: [
    { skillId: LOCAL_SKILL_ID, name: "Release notes", description: "How to write release notes." },
    { skillId: "catalog-skill", name: "Docs style" },
  ],
  earlierSuggestions: ["one", "two", "three", "four", "five", "six"],
  automatic: false,
  canCreate: true,
};

const base = {
  epoch: 1,
  limit: 50,
  essentialBytes: 40,
  memories: [
    {
      memory: {
        id: "m1",
        agentId: "agent-1",
        text: "The user prefers short answers.",
        origin: "automatic",
        sourceTurnId: null,
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T00:00:00.000Z",
      },
      inclusion: "essential",
      userControlled: false,
    },
    {
      memory: {
        id: "m2",
        agentId: "agent-1",
        text: "The user's favourite island is Zanzibar.",
        origin: "automatic",
        sourceTurnId: null,
        createdAt: "2026-01-02T00:00:00.000Z",
        site: "example.com",
        updatedAt: "2026-01-02T00:00:00.000Z",
      },
      inclusion: "searchable",
      userControlled: true,
    },
    {
      memory: {
        id: "m3",
        agentId: "agent-1",
        text: "Unrelated fact about aardvarks.",
        origin: "manual",
        sourceTurnId: null,
        createdAt: "2026-01-03T00:00:00.000Z",
        updatedAt: "2026-01-03T00:00:00.000Z",
      },
      inclusion: "searchable",
      userControlled: false,
    },
  ],
} satisfies MemoryReviewBase;

const agent = { name: "Ada", title: " Helper ", description: "" };
const messages: ConversationMessage[] = [
  message({ id: "e1", author: "user", text: "Tell me about Zanzibar and <tags>." }),
  message({ id: "e2", author: "assistant", text: "The user likes trips." }),
];
const browsing = [
  {
    at: Date.parse("2026-01-01T12:30:45.123Z"),
    kind: "page" as const,
    host: "example.com",
    path: "/docs",
    title: "Docs",
  },
  {
    at: Date.parse("2026-01-01T12:31:00.000Z"),
    kind: "click" as const,
    host: "example.com",
    path: "/docs",
    role: "button",
    name: "Save",
  },
];

async function main(): Promise<void> {
  check("turn-ended-plan", () => {
    const resetSkip = turnEndedPlanNative({
      counts: true,
      memoryCommitted: true,
      turns: 5,
      interval: 20,
      learnsSkills: true,
      stopping: false,
      idleTurns: 3,
    });
    assert.deepEqual(resetSkip, { kind: "resetSkip", turns: 0, start: false, idle: false });
    const resetCursor = turnEndedPlanNative({
      counts: true,
      memoryCommitted: true,
      turns: 5,
      interval: 20,
      learnsSkills: false,
      stopping: false,
      idleTurns: 3,
    });
    assert.deepEqual(resetCursor, { kind: "resetCursor", turns: 0, start: false, idle: false });
    assert.deepEqual(
      turnEndedPlanNative({
        counts: true,
        memoryCommitted: false,
        turns: 18,
        interval: 20,
        learnsSkills: false,
        stopping: false,
        idleTurns: 3,
      }),
      { kind: "turn", turns: 19, start: false, idle: true },
    );
    assert.deepEqual(
      turnEndedPlanNative({
        counts: true,
        memoryCommitted: false,
        turns: 19,
        interval: 20,
        learnsSkills: false,
        stopping: false,
        idleTurns: 3,
      }),
      { kind: "turn", turns: 20, start: true, idle: true },
    );
    assert.deepEqual(
      turnEndedPlanNative({
        counts: false,
        memoryCommitted: false,
        turns: 2,
        interval: 20,
        learnsSkills: false,
        stopping: false,
        idleTurns: 3,
      }),
      { kind: "turn", turns: 2, start: false, idle: false },
    );
    assert.deepEqual(
      turnEndedPlanNative({
        counts: true,
        memoryCommitted: false,
        turns: 3,
        interval: 20,
        learnsSkills: false,
        stopping: true,
        idleTurns: 3,
      }),
      { kind: "turn", turns: 4, start: false, idle: false },
    );
    assert.deepEqual(
      turnEndedPlanNative({
        counts: true,
        memoryCommitted: false,
        turns: 3,
        interval: 0,
        learnsSkills: false,
        stopping: false,
        idleTurns: 3,
      }),
      { kind: "turn", turns: 4, start: true, idle: false },
    );
  });
  check("start-decision", () => {
    assert.equal(startDecisionNative({ off: true, stopping: false, running: false, hasSpare: true }), "skip");
    assert.equal(startDecisionNative({ off: false, stopping: true, running: false, hasSpare: true }), "skip");
    assert.equal(startDecisionNative({ off: false, stopping: false, running: true, hasSpare: true }), "wait");
    assert.equal(startDecisionNative({ off: false, stopping: false, running: false, hasSpare: false }), "wait");
    assert.equal(startDecisionNative({ off: false, stopping: false, running: false, hasSpare: true }), "start");
  });
  check("idle-decision", () => {
    assert.equal(
      idleDecisionNative({
        phase: "start",
        present: true,
        turns: 2,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: false,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "start",
        present: true,
        turns: 3,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: false,
      }),
      true,
    );
    assert.equal(
      idleDecisionNative({
        phase: "start",
        present: true,
        turns: 3,
        idleTurns: 3,
        off: true,
        stopping: false,
        turnActive: false,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "start",
        present: true,
        turns: 3,
        idleTurns: 3,
        off: false,
        stopping: true,
        turnActive: false,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "wake",
        present: false,
        turns: 3,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: false,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "wake",
        present: true,
        turns: 2,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: false,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "wake",
        present: true,
        turns: 3,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: true,
      }),
      false,
    );
    assert.equal(
      idleDecisionNative({
        phase: "wake",
        present: true,
        turns: 3,
        idleTurns: 3,
        off: false,
        stopping: false,
        turnActive: false,
      }),
      true,
    );
  });
  check("first-waiting-key", () => {
    assert.equal(
      firstWaitingKeyNative([
        { key: "a", waiting: false },
        { key: "b", waiting: true },
        { key: "c", waiting: true },
      ]),
      "b",
    );
    assert.equal(firstWaitingKeyNative([{ key: "a", waiting: false }]), null);
  });
  check("learn-decisions", () => {
    const redacted = learnCurrentDecisionNative({
      currentDescription: "a",
      currentInstructions: "b",
      shownDescription: "a",
      shownInstructions: "c",
    });
    assert.equal(redacted, "The skill holds redacted text, so the review does not rewrite it.");
    const tooLong = learnCurrentDecisionNative({
      currentDescription: "a",
      currentInstructions: "x".repeat(10_001),
      shownDescription: "a",
      shownInstructions: "x".repeat(10_001),
    });
    assert.equal(tooLong, "The skill is too long to write again, so the review does not rewrite it.");
    const lengths = ["é".repeat(10_000), "é".repeat(10_001), "🌔".repeat(5_000), "🌔".repeat(5_001)];
    assert.deepEqual(
      lengths.map((text) =>
        learnCurrentDecisionNative({
          currentDescription: "a",
          currentInstructions: text,
          shownDescription: "a",
          shownInstructions: text,
        }),
      ),
      ["", tooLong, "", tooLong],
    );
    assert.equal(
      learnCurrentDecisionNative({
        currentDescription: "a",
        currentInstructions: "  short  ",
        shownDescription: "a",
        shownInstructions: "  short  ",
      }),
      "",
    );
    assert.equal(learnCapacityNative({ userAsked: true, busy: true, hasSpare: true, stopping: false }), false);
    assert.equal(learnCapacityNative({ userAsked: true, busy: false, hasSpare: false, stopping: false }), true);
    assert.equal(learnCapacityNative({ userAsked: false, busy: true, hasSpare: true, stopping: false }), true);
    assert.equal(learnCapacityNative({ userAsked: false, busy: false, hasSpare: true, stopping: true }), false);
  });
  check("suggestion-plan", () => {
    assert.equal(suggestionPlanNative([], "gone")?.kind, "missing");
    const suggestion = message({
      id: "s1",
      author: "system",
      source: "system",
      itemType: "skill-suggestion:create",
      text: "Save this?",
      skillSuggestion: { name: "Worker deploys" },
    });
    const ready = suggestionPlanNative([suggestion, message({ id: "u1", author: "user", text: "yes" })], "s1");
    assert.deepEqual(ready, {
      kind: "ready",
      index: 0,
      suggestion: { action: "create", name: "Worker deploys", message: "Save this?" },
    });
    const saved = suggestionPlanNative(
      [
        suggestion,
        message({ id: "u1", author: "user", text: "yes" }),
        message({
          id: "ev",
          author: "system",
          source: "system",
          itemType: "skill-event:created:local-skill-00000000-0000-4000-8000-000000000002:1",
          text: "Worker deploys",
        }),
      ],
      "s1",
    );
    assert.equal(saved?.kind, "saved");
    const update = message({
      id: "s2",
      author: "system",
      source: "system",
      itemType: `skill-suggestion:update:${LOCAL_SKILL_ID}`,
      text: "Update this?",
      skillSuggestion: { name: "Old name" },
    });
    const updateReady = suggestionPlanNative([update], "s2");
    assert.deepEqual(updateReady, {
      kind: "ready",
      index: 0,
      suggestion: { action: "update", skillId: LOCAL_SKILL_ID, name: "Old name", message: "Update this?" },
    });
    const updateSaved = suggestionPlanNative(
      [
        update,
        message({
          id: "ev",
          author: "system",
          source: "system",
          itemType: `skill-event:revised:${LOCAL_SKILL_ID}:2`,
          text: "Release notes",
        }),
      ],
      "s2",
    );
    assert.equal(updateSaved?.kind, "saved");
    const otherEvent = suggestionPlanNative(
      [
        update,
        message({
          id: "ev",
          author: "system",
          source: "system",
          itemType: "skill-event:revised:local-skill-00000000-0000-4000-8000-000000000009:2",
          text: "Other",
        }),
      ],
      "s2",
    );
    assert.equal(otherEvent?.kind, "ready");
  });
  check("earlier-skill-lines", () => {
    const lines = earlierSkillLinesNative([
      message({
        id: "s",
        author: "system",
        source: "system",
        itemType: "skill-suggestion:create",
        text: "Try this skill.",
        skillSuggestion: { name: "X" },
      }),
      message({
        id: "i",
        author: "system",
        source: "system",
        itemType: "skill-event:installed:local-skill-123e4567-e89b-1234-5678-1234567890ab:1",
        text: "Installed",
      }),
      message({
        id: "u",
        author: "system",
        source: "system",
        itemType: "skill-event:created:local-skill-123e4567-e89b-1234-5678-1234567890ab:2",
        text: "New skill",
      }),
      message({ id: "p", author: "user", text: "plain" }),
    ]);
    assert.deepEqual(lines, ["Try this skill.", 'Saved a change to the skill "New skill".']);
  });
  check("skill-writer-result", () => {
    assert.deepEqual(skillWriterResultNative({ json: { description: "  Desc  ", instructions: "  1. Do it.  " } }), {
      description: "Desc",
      instructions: "1. Do it.",
    });
    assert.equal(skillWriterResultNative({ json: { description: "   ", instructions: "ok" } }), undefined);
    assert.equal(skillWriterResultNative({ json: { description: "d", instructions: "x".repeat(12_001) } }), undefined);
    assert.equal(
      skillWriterResultNative({
        json: { description: "d", instructions: "short" },
        currentInstructions: "x".repeat(1000),
      }),
      undefined,
    );
    assert.notEqual(
      skillWriterResultNative({
        json: { description: "d", instructions: "Release notes.\nTag first." },
        currentInstructions: "Release notes.",
      }),
      undefined,
    );
    assert.equal(
      skillWriterResultNative({
        json: { description: "d", instructions: "αβγδεζηθικ" },
        currentInstructions: "α".repeat(100),
      }),
      undefined,
    );
  });
  check("skill-lines-messages", () => {
    const event = skillEventMessageNative({
      turnId: "memory-review-1",
      createdAt: "2026-01-01T00:00:00.000Z",
      event: { action: "created", skillId: "local-skill-123e4567-e89b-1234-5678-1234567890ab", revision: 1 },
      text: "New skill",
    });
    assert.equal(event?.id, "memory-review-1:skill-created");
    assert.equal(event?.itemType, "skill-event:created:local-skill-123e4567-e89b-1234-5678-1234567890ab:1");
    const suggestion = skillSuggestionConversationMessageNative({
      turnId: "memory-review-1",
      createdAt: "2026-01-01T00:00:00.000Z",
      suggestion: { action: "update", skillId: LOCAL_SKILL_ID, name: "Release notes", message: "Update?" },
      text: "Update?",
      name: "Release notes",
    });
    assert.equal(suggestion?.id, "memory-review-1:skill-suggestion");
    assert.equal(suggestion?.itemType, `skill-suggestion:update:${LOCAL_SKILL_ID}`);
    assert.equal(suggestion?.skillSuggestion?.name, "Release notes");
  });
  check("redacted-step", () => {
    const redacted = redactedStepNative(
      { at: 1, kind: "page", host: "example.com", path: "/secret/path", title: "secret title" },
      { path: "/***/path", title: "*** title", name: null },
    );
    assert.deepEqual(redacted, { at: 1, kind: "page", host: "example.com", path: "/***/path", title: "*** title" });
  });
  check("review-outcome", () => {
    const json = {
      language: "English",
      operations: [
        { type: "add", text: "  New fact.  ", inclusion: "essential", site: null, extra: 1 },
        { type: "update", memoryId: "m2", text: "Changed text.", site: "x.com" },
        { type: "forget", memoryId: "m1" },
        { type: "forget", memoryId: "hidden" },
      ],
      skill: { action: "create", signal: "technique", name: " Worker deploys ", message: "  Save this lesson.  " },
    };
    const baseInput = { limit: 50, essentialBytes: 40, memories: base.memories };
    const outcome = reviewOutcomeNative({
      json,
      memoryEnabled: true,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is Zanzibar.",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: { skills: skillInput.skills, canCreate: true },
      excerpt: [],
    });
    assert.deepEqual(outcome, {
      operations: [
        { type: "add", text: "New fact.", inclusion: "essential", site: null },
        { type: "update", memoryId: "m2", text: "Changed text.", site: "x.com" },
        { type: "forget", memoryId: "m1" },
        { type: "forget", memoryId: "hidden" },
      ],
      suggestion: { action: "create", name: "Worker deploys", message: "Save this lesson." },
    });
    const hiddenOutcome = reviewOutcomeNative({
      json: {
        operations: [
          { type: "forget", memoryId: "m2" },
          { type: "add", text: "Kept.", inclusion: "searchable" },
        ],
      },
      memoryEnabled: true,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is [redacted].",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: null,
      excerpt: [],
    });
    assert.deepEqual(hiddenOutcome, {
      operations: [{ type: "add", text: "Kept.", inclusion: "searchable" }],
      suggestion: null,
    });
    const disabled = reviewOutcomeNative({
      json: { operations: [{ type: "add", text: "Dropped.", inclusion: "essential" }] },
      memoryEnabled: false,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is Zanzibar.",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: null,
      excerpt: [],
    });
    assert.deepEqual(disabled, { operations: [], suggestion: null });
    assert.equal(
      reviewOutcomeNative({
        json: { operations: [{ type: "add", text: "   ", inclusion: "essential" }] },
        memoryEnabled: true,
        base: baseInput,
        redactedTexts: ["a", "b", "c"],
        skillInput: null,
        excerpt: [],
      }),
      undefined,
    );
    const updateSuppressed = reviewOutcomeNative({
      json: {
        operations: [],
        skill: { action: "update", skillId: LOCAL_SKILL_ID, signal: "technique", name: "X", message: "Update it?" },
      },
      memoryEnabled: true,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is Zanzibar.",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: { skills: skillInput.skills, canCreate: false },
      excerpt: [
        message({
          id: "e",
          author: "system",
          source: "system",
          itemType: `skill-event:revised:${LOCAL_SKILL_ID}:2`,
          text: "Release notes",
          turnId: "turn-1",
        }),
      ],
    });
    assert.equal(updateSuppressed?.suggestion, null);
    const updateKept = reviewOutcomeNative({
      json: {
        operations: [],
        skill: { action: "update", skillId: LOCAL_SKILL_ID, signal: "technique", name: "X", message: "Update it?" },
      },
      memoryEnabled: true,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is Zanzibar.",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: { skills: skillInput.skills, canCreate: false },
      excerpt: [
        message({
          id: "e",
          author: "system",
          source: "system",
          itemType: `skill-event:revised:${LOCAL_SKILL_ID}:2`,
          text: "Release notes",
          turnId: "memory-review-3",
        }),
      ],
    });
    assert.deepEqual(updateKept?.suggestion, {
      action: "update",
      skillId: LOCAL_SKILL_ID,
      name: "Release notes",
      message: "Update it?",
    });
    const createClash = reviewOutcomeNative({
      json: {
        operations: [],
        skill: { action: "create", signal: "technique", name: "release notes", message: "Save?" },
      },
      memoryEnabled: true,
      base: baseInput,
      redactedTexts: [
        "The user prefers short answers.",
        "The user's favourite island is Zanzibar.",
        "Unrelated fact about aardvarks.",
      ],
      skillInput: { skills: skillInput.skills, canCreate: true },
      excerpt: [],
    });
    assert.equal(createClash?.suggestion, null);
  });
  check("prompt-build", () => {
    const prompt = buildReviewPrompt(agent, base, messages, skillInput, browsing);
    assert.ok(prompt.includes('"name":"Ada"'));
    assert.ok(prompt.includes('"title":"Helper"'));
    assert.ok(prompt.includes('"description":"No additional description configured."'));
    assert.ok(prompt.includes("The user's favourite island is Zanzibar."));
    assert.ok(prompt.includes("The user prefers short answers."));
    assert.ok(prompt.includes("Unrelated fact about aardvarks."));
    assert.ok(prompt.includes('"notShown":0'));
    assert.ok(prompt.includes(`"id":"${LOCAL_SKILL_ID}"`));
    assert.ok(prompt.includes('"canUpdate":true'));
    assert.ok(prompt.includes('"canUpdate":false'));
    assert.ok(prompt.includes("<earlier_skill_questions>"));
    assert.ok(prompt.includes('["two","three","four","five","six"]'));
    assert.ok(prompt.includes('"at":"2026-01-01T12:30","site":"example.com","path":"/docs","loaded":"Docs"'));
    assert.ok(prompt.includes('"clicked":"button \\"Save\\""'));
    assert.ok(prompt.includes("Tell me about Zanzibar and \\u003ctags>."));
    assert.ok(prompt.includes("Then decide the memories. Memory rules:"));
    assert.ok(prompt.includes("<user_browsing>"));
    assert.ok(prompt.includes("First decide whether to ask the user to save a skill."));
    const noSkill = buildReviewPrompt(agent, base, messages);
    assert.ok(noSkill.includes("\nRules:\n"));
    assert.ok(!noSkill.includes("<skills>"));
    assert.ok(!noSkill.includes("<user_browsing>"));
    assert.ok(prompt !== noSkill);
  });
  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch((error) => {
  process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
  process.exit(1);
});
