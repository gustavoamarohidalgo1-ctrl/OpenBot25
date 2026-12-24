import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  type ConversationMessage,
  type ConversationTraceStep,
  isContextResetMarker,
  skillConversationEventItemType,
} from "@openbot/contracts/ipc";
import { pendingSkillSuggestionNote } from "../src/backend/agent/skill-suggestion";
import { createNativeRequest, requireNative } from "../src/backend/native-request";

const callNative = createNativeRequest("openbot_skill_suggestion", "utf8_growing");
const operations = callNative.operations("agent/skill-suggestion", true);

const EXPECTED: Readonly<Record<string, unknown>> = {
  "saved:update-by-skill-id": true,
  "saved:update-other-skill": false,
  "saved:create-first-answer": true,
  "saved:create-second-answer-name-match": true,
  "saved:create-no-match": false,
  "saved:create-revised-not-created": false,
  "saved:no-target": false,
  "saved:index-out-of-range": false,
  "saved:nonascii-name-fallback": true,
  "steps:basic-steps": [
    {
      step: "ls -la"
    },
    {
      step: "read file"
    }
  ],
  "steps:empty-command-beats-text": [],
  "steps:failed-and-error": [
    {
      step: "make",
      failed: true,
      error: "boom"
    }
  ],
  "steps:long-step-sliced": [
    {
      step: "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
      error: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
    }
  ],
  "steps:cap-with-failed-priority": [
    {
      step: "cmd-10",
      failed: true,
      error: "err-10"
    },
    {
      step: "cmd-11"
    },
    {
      step: "cmd-22"
    },
    {
      step: "cmd-23"
    },
    {
      step: "cmd-24"
    },
    {
      step: "cmd-25"
    },
    {
      step: "cmd-26"
    },
    {
      step: "cmd-27"
    },
    {
      step: "cmd-28"
    },
    {
      step: "cmd-29"
    },
    {
      step: "cmd-30"
    },
    {
      step: "cmd-31"
    },
    {
      step: "cmd-32"
    },
    {
      step: "cmd-33"
    },
    {
      step: "cmd-34"
    },
    {
      step: "cmd-35"
    },
    {
      step: "cmd-36"
    },
    {
      step: "cmd-37"
    },
    {
      step: "cmd-38"
    },
    {
      step: "cmd-39"
    },
    {
      step: "cmd-40"
    },
    {
      step: "cmd-41"
    },
    {
      step: "cmd-42"
    },
    {
      step: "cmd-43"
    },
    {
      step: "cmd-44"
    },
    {
      step: "cmd-45"
    },
    {
      step: "cmd-46"
    },
    {
      step: "cmd-47"
    },
    {
      step: "cmd-48"
    },
    {
      step: "cmd-49"
    },
    {
      step: "cmd-50",
      failed: true,
      error: "err-50"
    },
    {
      step: "cmd-51"
    },
    {
      step: "cmd-52"
    },
    {
      step: "cmd-53"
    },
    {
      step: "cmd-54"
    },
    {
      step: "cmd-55"
    },
    {
      step: "cmd-56"
    },
    {
      step: "cmd-57"
    },
    {
      step: "cmd-58"
    },
    {
      step: "cmd-59"
    },
    {
      step: "cmd-60"
    },
    {
      step: "cmd-61"
    },
    {
      step: "cmd-62"
    },
    {
      step: "cmd-63"
    },
    {
      step: "cmd-64"
    },
    {
      step: "cmd-65"
    },
    {
      step: "cmd-66"
    },
    {
      step: "cmd-67"
    },
    {
      step: "cmd-68"
    },
    {
      step: "cmd-69"
    },
    {
      step: "cmd-70"
    },
    {
      step: "cmd-71"
    },
    {
      step: "cmd-72"
    },
    {
      step: "cmd-73"
    },
    {
      step: "cmd-74"
    },
    {
      step: "cmd-75"
    },
    {
      step: "cmd-76"
    },
    {
      step: "cmd-77"
    },
    {
      step: "cmd-78"
    },
    {
      step: "cmd-79"
    },
    {
      step: "cmd-80"
    },
    {
      step: "cmd-81"
    },
    {
      step: "cmd-82"
    },
    {
      step: "cmd-83"
    },
    {
      step: "cmd-84"
    },
    {
      step: "cmd-85"
    },
    {
      step: "cmd-86"
    },
    {
      step: "cmd-87"
    },
    {
      step: "cmd-88"
    },
    {
      step: "cmd-89"
    },
    {
      step: "cmd-90"
    },
    {
      step: "cmd-91"
    },
    {
      step: "cmd-92"
    },
    {
      step: "cmd-93"
    },
    {
      step: "cmd-94"
    },
    {
      step: "cmd-95"
    },
    {
      step: "cmd-96"
    },
    {
      step: "cmd-97"
    },
    {
      step: "cmd-98"
    },
    {
      step: "cmd-99"
    }
  ],
  "steps:no-traces": [],
  "steps:nonascii-fallback": [
    {
      step: "echo café"
    }
  ],
  "reviewed:same-turn-filtered": [
    {
      id: "m142",
      author: "user",
      text: "a",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t0"
    }
  ],
  "reviewed:suggestion-without-turn": [
    {
      id: "m146",
      author: "user",
      text: "a",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t0"
    },
    {
      id: "m147",
      author: "assistant",
      text: "b",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "m148",
      author: "user",
      text: "c",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "reviewed:no-turn-filter": [
    {
      id: "m150",
      author: "user",
      text: "a",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed"
    },
    {
      id: "m151",
      author: "assistant",
      text: "b",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed"
    }
  ],
  "reviewed:reset-marker-stops": [
    {
      id: "m155",
      author: "user",
      text: "after",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t0"
    }
  ],
  "reviewed:cleared-chat-returned": [
    {
      id: "m159",
      author: "user",
      text: "kept one",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "m160",
      author: "assistant",
      text: "kept two",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "reviewed:system-before-suggestion": [
    {
      id: "m162",
      author: "user",
      text: "before",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "t0"
    },
    {
      id: "m163",
      author: "system",
      text: "note",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      source: "system"
    }
  ],
  "reviewed:empty-messages": [],
  "reviewed:nonascii-fallback": [
    {
      id: "m165",
      author: "user",
      text: "plain",
      createdAt: "2026-12-01T00:00:00.000Z",
      status: "completed",
      turnId: "café-turn"
    }
  ],
  "pending-suggestion-note":
    "After your last answer, a review of this chat asked the user this question in your name:\n--- suggestion ---\nSave a skill for this?\n--- end suggestion ---\nIf the user's message below agrees, make the skill with create_skill. Write it from this chat and follow openbot-skill-creator:\n- Write the procedure first: the steps in their order, with the commands, tools and decision points that worked. Attach each pitfall to its step, as a rule with one clause of why.\n- Keep the rules general: no dates, PR or issue numbers, or quotes of the user, and no failed attempts as a method.\n- Do not repeat what the workspace instructions or the tool descriptions already say.\n- When the skill says something wrong, change that sentence; state each lesson once.\nIf the user declines, or writes about something else, do not save it and do not ask again.",
};

function messagesAt(
  messages: readonly ConversationMessage[],
  indices: readonly number[],
): ConversationMessage[] {
  return indices.flatMap((index) => {
    const message = messages[index];
    return message === undefined ? [] : [message];
  });
}

function reviewedIndices(messages: readonly ConversationMessage[], index: number): number[] {
  return operations.reviewedChat(
    index,
    messages.map((message) => message.author),
    messages.map(isContextResetMarker),
    messages.map((message) => message.turnId ?? null),
  );
}

const skillSuggestionSaved = (messages: readonly ConversationMessage[], index: number) =>
  callNative.select("boolean", { op: "suggestionSavedFromMessages", messages, index }, "saved");

const workSteps = (messages: readonly ConversationMessage[]) =>
  callNative.decode("workStepsNative", { op: "workStepsFromMessages", messages });

const skillDetail = (skill: object) =>
  requireNative(callNative.decode("skillDetailNative", { op: "skillDetailFromInput", skill }));

const outDir = join(import.meta.dir, "..", ".openbot-build", "skill-suggestion-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const SKILL_ID = "local-skill-123e4567-e89b-42d3-a456-426614174000";
let counter = 4;
function msg(extra: Partial<ConversationMessage> = {}): ConversationMessage {
  counter += 1;
  return {
    id: `m${counter}`,
    author: "assistant",
    text: "text",
    createdAt: "2026-12-01T00:00:00.000Z",
    status: "completed",
    ...extra,
  };
}

function suggestionCreate(name = "Cooking"): ConversationMessage {
  return msg({
    author: "system",
    source: "system",
    itemType: "skill-suggestion:create",
    skillSuggestion: { name },
    text: "Save this as a skill?",
  });
}

function suggestionUpdate(): ConversationMessage {
  return msg({
    author: "system",
    source: "system",
    itemType: `skill-suggestion:update:${SKILL_ID}`,
    skillSuggestion: { name: "Cooking" },
    text: "Update this skill?",
  });
}

function skillEvent(
  action: "created" | "revised" | "installed",
  skillId: string,
  skillName: string,
): ConversationMessage {
  return msg({
    author: "system",
    source: "system",
    itemType: skillConversationEventItemType({ action, skillId, revision: 1 }),
    text: skillName,
  });
}

function resetMarker(): ConversationMessage {
  return msg({ author: "system", source: "system", itemType: "context-reset" });
}

interface SavedCase {
  readonly name: string;
  readonly messages: ConversationMessage[];
  readonly index: number;
}

const savedCases: SavedCase[] = [
  {
    name: "update-by-skill-id",
    messages: [suggestionUpdate(), skillEvent("revised", SKILL_ID, "Cooking")],
    index: 0,
  },
  {
    name: "update-other-skill",
    messages: [
      suggestionUpdate(),
      skillEvent("revised", "local-skill-123e4567-e89b-42d3-a456-426614174001", "Cooking"),
    ],
    index: 0,
  },
  {
    name: "create-first-answer",
    messages: [suggestionCreate(), msg({ author: "user", text: "yes" }), skillEvent("created", SKILL_ID, "Other")],
    index: 0,
  },
  {
    name: "create-second-answer-name-match",
    messages: [
      suggestionCreate("Cooking"),
      msg({ author: "user", text: "hmm" }),
      msg({ author: "user", text: "yes" }),
      skillEvent("created", SKILL_ID, "  cooking "),
    ],
    index: 0,
  },
  {
    name: "create-no-match",
    messages: [
      suggestionCreate("Cooking"),
      msg({ author: "user", text: "hmm" }),
      msg({ author: "user", text: "yes" }),
      skillEvent("created", SKILL_ID, "Baking"),
    ],
    index: 0,
  },
  {
    name: "create-revised-not-created",
    messages: [suggestionCreate(), skillEvent("revised", SKILL_ID, "Cooking")],
    index: 0,
  },
  {
    name: "no-target",
    messages: [msg({ author: "user", text: "hi" }), skillEvent("created", SKILL_ID, "Cooking")],
    index: 0,
  },
  {
    name: "index-out-of-range",
    messages: [suggestionCreate()],
    index: 5,
  },
  {
    name: "nonascii-name-fallback",
    messages: [suggestionCreate("Café cooking"), skillEvent("created", SKILL_ID, "Café cooking")],
    index: 0,
  },
];

for (const entry of savedCases) {
  record(
    `saved:${entry.name}`,
    skillSuggestionSaved(entry.messages, entry.index) === EXPECTED[`saved:${entry.name}`],
  );
}

function traceStep(extra: Partial<ConversationTraceStep>): ConversationTraceStep {
  counter += 1;
  return {
    id: `step-${counter}`,
    kind: "tool",
    startedAt: "2026-12-01T00:00:00.000Z",
    endedAt: null,
    ...extra,
  };
}

function tracedMessage(steps: ConversationTraceStep[]): ConversationMessage {
  return msg({
    trace: { startedAt: "2026-12-01T00:00:00.000Z", endedAt: null, steps },
  });
}

const manySteps: ConversationTraceStep[] = [];
for (let index = 0; index < 100; index += 1) {
  manySteps.push(
    traceStep({
      command: `cmd-${index}`,
      ...(index === 10 || index === 50 ? { failed: true as const, error: `err-${index}` } : {}),
    }),
  );
}

interface StepsCase {
  readonly name: string;
  readonly messages: ConversationMessage[];
}

const stepsCases: StepsCase[] = [
  {
    name: "basic-steps",
    messages: [
      tracedMessage([
        traceStep({ command: "ls -la", text: "ignored" }),
        traceStep({ text: "  read file  " }),
        traceStep({ kind: "message", text: "not a tool" }),
        traceStep({ command: "   " }),
      ]),
    ],
  },
  {
    name: "empty-command-beats-text",
    messages: [tracedMessage([traceStep({ command: "", text: "fallback text" })])],
  },
  {
    name: "failed-and-error",
    messages: [tracedMessage([traceStep({ command: "make", failed: true, error: "boom" })])],
  },
  {
    name: "long-step-sliced",
    messages: [tracedMessage([traceStep({ command: "c".repeat(400), error: "e".repeat(400) })])],
  },
  { name: "cap-with-failed-priority", messages: [tracedMessage(manySteps)] },
  { name: "no-traces", messages: [msg({ text: "plain" })] },
  {
    name: "nonascii-fallback",
    messages: [tracedMessage([traceStep({ command: "echo café" })])],
  },
];

for (const entry of stepsCases) {
  record(`steps:${entry.name}`, same(workSteps(entry.messages), EXPECTED[`steps:${entry.name}`]));
}

interface ReviewedCase {
  readonly name: string;
  readonly messages: ConversationMessage[];
  readonly index: number;
  readonly expectedIndices: number[];
}

const reviewedCases: ReviewedCase[] = [
  {
    name: "same-turn-filtered",
    expectedIndices: [0],
    index: 3,
    messages: [
      msg({ author: "user", text: "a", turnId: "t0" }),
      msg({ author: "assistant", text: "b", turnId: "t1" }),
      msg({ author: "user", text: "c", turnId: "t1" }),
      { ...suggestionCreate(), turnId: "t1" },
    ],
  },
  {
    name: "suggestion-without-turn",
    expectedIndices: [0, 1, 2],
    index: 3,
    messages: [
      msg({ author: "user", text: "a", turnId: "t0" }),
      msg({ author: "assistant", text: "b", turnId: "t1" }),
      msg({ author: "user", text: "c", turnId: "t1" }),
      suggestionCreate(),
    ],
  },
  {
    name: "no-turn-filter",
    expectedIndices: [0, 1],
    index: 2,
    messages: [msg({ author: "user", text: "a" }), msg({ author: "assistant", text: "b" }), suggestionCreate()],
  },
  {
    name: "reset-marker-stops",
    expectedIndices: [2],
    index: 3,
    messages: [
      msg({ author: "user", text: "before", turnId: "t0" }),
      resetMarker(),
      msg({ author: "user", text: "after", turnId: "t0" }),
      suggestionCreate(),
    ],
  },
  {
    name: "cleared-chat-returned",
    expectedIndices: [2, 3],
    index: 4,
    messages: [
      msg({ author: "user", text: "old", turnId: "t9" }),
      resetMarker(),
      msg({ author: "user", text: "kept one", turnId: "t1" }),
      msg({ author: "assistant", text: "kept two", turnId: "t1" }),
      suggestionCreate(),
    ],
  },
  {
    name: "system-before-suggestion",
    expectedIndices: [0, 1],
    index: 2,
    messages: [
      msg({ author: "user", text: "before", turnId: "t0" }),
      msg({ author: "system", source: "system", text: "note" }),
      suggestionCreate(),
    ],
  },
  { name: "empty-messages", expectedIndices: [], index: 0, messages: [] },
  {
    name: "nonascii-fallback",
    expectedIndices: [0],
    index: 1,
    messages: [msg({ author: "user", text: "plain", turnId: "café-turn" }), suggestionCreate()],
  },
];

for (const entry of reviewedCases) {
  const indices = reviewedIndices(entry.messages, entry.index);
  record(
    `reviewed:${entry.name}`,
    same(indices, entry.expectedIndices) &&
      same(messagesAt(entry.messages, indices), EXPECTED[`reviewed:${entry.name}`]),
  );
}

record(
  "skill-summary",
  JSON.stringify(
    operations.skillSummaryNative({
      id: "s1",
      slug: "my-skill",
      name: "My Skill",
      description: "Does things.",
      version: 3,
      updatedAt: "2026-01-01T00:00:00.000Z",
    }),
  ) ===
    '{"id":"s1","slug":"my-skill","name":"My Skill","description":"Does things.","version":3,"updatedAt":"2026-01-01T00:00:00.000Z"}',
);
record(
  "skill-detail",
  JSON.stringify(
    skillDetail({
      id: "s1",
      slug: "my-skill",
      name: "My Skill",
      description: "Does things.",
      version: 3,
      updatedAt: "2026-01-01T00:00:00.000Z",
      files: ["SKILL.md", "scripts/run.sh"],
      instructions: "Do the thing.",
      examplePrompt: "Try it",
    }),
  ) ===
    '{"id":"s1","slug":"my-skill","name":"My Skill","description":"Does things.","version":3,"updatedAt":"2026-01-01T00:00:00.000Z","files":["SKILL.md","scripts/run.sh"],"instructions":"Do the thing.","examplePrompt":"Try it"}' &&
    !(
      "examplePrompt" in
      skillDetail({
        id: "s1",
        slug: "my-skill",
        name: "My Skill",
        description: "Does things.",
        version: 3,
        updatedAt: "2026-01-01T00:00:00.000Z",
        files: [],
        instructions: "Do the thing.",
      })
    ),
);

record(
  "pending-scan-and-bounds",
  JSON.stringify(
    callNative.decode("pendingSuggestionScanNative", {
      op: "pendingSuggestionScan",
      entries: [
        { present: true, id: "m1", authorUser: true, isReset: false, hasTarget: false, saved: false },
        { present: true, id: "m2", authorUser: false, isReset: true, hasTarget: false, saved: false },
        { present: true, id: "m3", authorUser: false, isReset: false, hasTarget: true, saved: false },
      ],
      deliveryId: "delivery-1",
    }),
  ) === '{"kind":"found","index":2,"clearedAt":1}' &&
    operations.clearBeforeIndexNative(
      [
        { present: true, isReset: true, authorSystem: false },
        { present: true, isReset: false, authorSystem: true },
      ],
      2,
    ) === 0 &&
    operations.clearBeforeIndexNative([{ present: true, isReset: false, authorSystem: false }], 1) === null &&
    JSON.stringify(operations.clearedChatBounds([false, true, true, false, false], 3)) === '{"start":0,"end":1}' &&
    JSON.stringify(operations.clearedChatBounds([false, true, false, false, true], 4)) === '{"start":2,"end":4}',
);
record(
  "cleared-blocks-and-note-text",
  JSON.stringify(operations.clearedChatBlocksNative({ transcript: "TRANSCRIPT", hasSteps: true, stepsJson: "[]" })) ===
    JSON.stringify([
      "The user started a new chat after it, so you no longer have the chat that the review read. Here it is:",
      "<reviewed_chat>",
      "TRANSCRIPT",
      "</reviewed_chat>",
      "<reviewed_work_steps>",
      "[]",
      "</reviewed_work_steps>",
    ]) &&
    operations.skillSuggestionNoteTextNative({
      action: "create",
      skillId: null,
      question: "Save this skill?",
      chat: [],
    })?.includes("--- suggestion ---\nSave this skill?\n--- end suggestion ---") === true,
);
const pendingMessages: ConversationMessage[] = [
  { id: "u1", author: "user", text: "hello", createdAt: "2026-01-01T00:00:00.000Z", status: "completed" },
  {
    id: "s1",
    turnId: "t1",
    author: "system",
    source: "system",
    text: "Save a skill for this?",
    createdAt: "2026-01-01T00:01:00.000Z",
    status: "completed",
    itemType: "skill-suggestion:create",
    skillSuggestion: { name: "Greeting" },
  },
];
const pendingDelivery: Parameters<typeof pendingSkillSuggestionNote>[0] = { id: "u2", sender: { kind: "user" } };
const pendingNote = pendingSkillSuggestionNote(pendingDelivery, pendingMessages, "Agent");
record("pending-suggestion-note", pendingNote === EXPECTED["pending-suggestion-note"]);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} skill suggestion case(s) differ. See ${join(outDir, "report.json")}`);
}
