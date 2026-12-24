import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { type ConversationMessage, isConversationMessage } from "@openbot/contracts/ipc";

import type { ReviewSkill, SkillReviewSuggestion } from "../src/backend/agent/memory-review-prompt";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeLibrary } from "../src/backend/native-request";

const memoryReviewNativeCallNative = nativeLibrary("agent/memory-review");

type RedactedMessageStepPrep = NativeRecord<"RedactedMessageStepPrep">;

function redactedMessageNative(message: ConversationMessage, text: string, steps: readonly RedactedMessageStepPrep[]): ConversationMessage | undefined {
  const result = memoryReviewNativeCallNative({ op: "redactedMessage", message, text, steps });
  if (!result || !isConversationMessage(result.message))
    return undefined;
  const out = result.message;
  const trace = message.trace;
  if (trace && out.trace) {
    const mapped = out.trace.steps.map((nativeStep, index) => {
      const step = trace.steps[index];
      if (!step)
        return nativeStep;
      return { ...nativeStep, ...("text" in step && !("text" in nativeStep) ? { text: undefined } : {}), ...("command" in step && !("command" in nativeStep) ? { command: undefined } : {}), ...("error" in step && !("error" in nativeStep) ? { error: undefined } : {}) };
    });
    return { ...out, trace: { ...out.trace, steps: mapped } };
  }
  return out;
}

function skillSuggestionMessageNative(fields: NativeRecord<"SkillSuggestionMessageInput">): ConversationMessage | undefined {
  const result = memoryReviewNativeCallNative({ op: "skillSuggestionMessage", ...fields });
  if (!result || !isConversationMessage(result.message))
    return undefined;
  return result.message;
}

const LOCAL_ID = "local-skill-123e4567-e89b-1234-5678-1234567890ab";

const OUT = resolve(import.meta.dirname, "../.openbot-build/memory-review-parity-e2e");

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface SuggestionCase {
  readonly name: string;
  readonly suggestion: SkillReviewSuggestion | null | undefined;
  readonly skills: readonly ReviewSkill[];
  readonly canCreate: boolean;
}

const CASES: readonly SuggestionCase[] = [
  { name: "null-suggestion", suggestion: null, skills: [], canCreate: true },
  { name: "undefined-suggestion", suggestion: undefined, skills: [], canCreate: true },
  {
    name: "update-local-found",
    suggestion: { action: "update", skillId: LOCAL_ID, name: "Old Name", message: "Do it this way." },
    skills: [{ skillId: LOCAL_ID, name: "  My Skill  " }],
    canCreate: false,
  },
  {
    name: "update-local-not-found",
    suggestion: { action: "update", skillId: LOCAL_ID, name: "Old Name", message: "Do it this way." },
    skills: [{ skillId: "local-skill-123e4567-e89b-1234-5678-1234567890ac", name: "Other Skill" }],
    canCreate: true,
  },
  {
    name: "update-nonlocal-id",
    suggestion: { action: "update", skillId: "remote-1", name: "Old Name", message: "Do it this way." },
    skills: [{ skillId: "remote-1", name: "Remote Skill" }],
    canCreate: true,
  },
  {
    name: "update-blank-skill-name",
    suggestion: { action: "update", skillId: LOCAL_ID, name: "Old Name", message: "Do it this way." },
    skills: [{ skillId: LOCAL_ID, name: "   " }],
    canCreate: true,
  },
  {
    name: "update-no-skill-id",
    suggestion: { action: "update", name: "Old Name", message: "Do it this way." },
    skills: [{ skillId: LOCAL_ID, name: "My Skill" }],
    canCreate: true,
  },
  {
    name: "create-not-allowed",
    suggestion: { action: "create", name: "New Skill", message: "Lesson here." },
    skills: [],
    canCreate: false,
  },
  {
    name: "create-ok",
    suggestion: { action: "create", name: "New Skill", message: "Lesson here." },
    skills: [{ skillId: LOCAL_ID, name: "Other Skill" }],
    canCreate: true,
  },
  {
    name: "create-clash-trim-case",
    suggestion: { action: "create", name: "Cloud Worker", message: "Lesson here." },
    skills: [{ skillId: LOCAL_ID, name: "  cloud worker " }],
    canCreate: true,
  },
  {
    name: "create-similar-not-clash",
    suggestion: { action: "create", name: "Cloud Worker", message: "Lesson here." },
    skills: [{ skillId: LOCAL_ID, name: "cloud workers" }],
    canCreate: true,
  },
  {
    name: "gate-locale-i-fallback",
    suggestion: { action: "create", name: "DIY Project", message: "Lesson here." },
    skills: [{ skillId: LOCAL_ID, name: "diy project" }],
    canCreate: true,
  },
  {
    name: "gate-nonascii-fallback",
    suggestion: { action: "create", name: "Café Deploy", message: "Lesson here." },
    skills: [{ skillId: LOCAL_ID, name: "café deploy" }],
    canCreate: true,
  },
];

const ACCEPTED: Readonly<Record<string, SkillReviewSuggestion>> = {
  "update-local-found": { action: "update", skillId: LOCAL_ID, name: "My Skill", message: "Do it this way." },
  "create-ok": { action: "create", name: "New Skill", message: "Lesson here." },
  "create-similar-not-clash": { action: "create", name: "Cloud Worker", message: "Lesson here." },
};

function reviewedSuggestion(entry: SuggestionCase): unknown {
  const skill = entry.suggestion && { signal: "correction", ...entry.suggestion };
  const outcome = memoryReviewNativeCallNative({
    op: "reviewOutcome",
    json: { operations: [], skill },
    memoryEnabled: false,
    base: { memories: [] },
    redactedTexts: [],
    skillInput: { skills: entry.skills, canCreate: entry.canCreate },
    excerpt: [],
  });
  return outcome?.suggestion;
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });

  for (const entry of CASES) {
    const expected = ACCEPTED[entry.name] ?? null;
    results.push({ name: entry.name, pass: JSON.stringify(reviewedSuggestion(entry)) === JSON.stringify(expected) });
  }

  const message = redactedMessageNative(
    {
      id: "m1",
      author: "user",
      text: "my secret text",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      trace: {
        startedAt: "2026-01-01T00:00:00.000Z",
        endedAt: null,
        steps: [
          {
            id: "s1",
            kind: "tool",
            text: "secret step",
            command: "run secret",
            startedAt: "2026-01-01T00:00:00.000Z",
            endedAt: null,
          },
        ],
      },
    },
    "my *** text",
    [
      {
        hasText: true,
        text: "*** step",
        hasCommand: true,
        command: "run ***",
        hasError: false,
        error: null,
      },
    ],
  );
  results.push({
    name: "redacted-message",
    pass:
      message?.text === "my *** text" &&
      message.trace?.steps[0]?.text === "*** step" &&
      message.trace?.steps[0]?.command === "run ***" &&
      !("error" in (message.trace?.steps[0] ?? {})),
  });

  const suggestionMessage = skillSuggestionMessageNative({
    turnId: "memory-review-3",
    createdAt: "2026-01-01T00:00:00.000Z",
    itemType: "skill-suggestion:create",
    text: "Use this.",
    name: "A very long skill name that exceeds",
    nameLimit: 10,
  });

  results.push({
    name: "skill-suggestion-message",
    pass:
      suggestionMessage?.id === "memory-review-3:skill-suggestion" &&
      suggestionMessage.itemType === "skill-suggestion:create" &&
      suggestionMessage.skillSuggestion?.name === "A very lon",
  });

  const failed = results.filter((entry) => !entry.pass);

  const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
