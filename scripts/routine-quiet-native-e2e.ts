import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage, ConversationSnapshot, ConversationTurnTrace } from "@openbot/contracts/ipc";
import {
  dropNoUpdateAnswers,
  isFillerAnswer,
  isNoUpdateAnswer,
  isTextAnswer,
  mayBecomeNoUpdateAnswer,
  quietRunStepsMessage,
  settleQuietChannelTurn,
  settleQuietRoutineTurn,
  writesNoAnswer,
} from "../src/backend/agent/routine-quiet-runs";

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-quiet-native-e2e");
mkdirSync(outDir, { recursive: true });

function msg(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function snapshot(messages: ConversationMessage[]): ConversationSnapshot {
  return { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 0, messages };
}

const attachment: ConversationMessage["attachments"] = [
  { id: "a1", name: "f.txt", size: 3, kind: "file", mimeType: "text/plain", previewKind: "text", previewUrl: null },
];

interface SettleCase {
  readonly name: string;
  readonly make: () => ConversationMessage[];
  readonly run: (snap: ConversationSnapshot) => boolean;
  readonly expected: boolean;
}

const cases: SettleCase[] = [
  {
    name: "routine-marker-only",
    make: () => [msg({ id: "1", turnId: "t1", text: "[[no-update]]" })],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: true,
  },
  {
    name: "routine-marker-plus-reported",
    make: () => [
      msg({ id: "1", turnId: "t1", text: "[[no-update]]" }),
      msg({ id: "2", turnId: "t1", text: "Real answer." }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: false,
  },
  {
    name: "routine-called-nonmarker",
    make: () => [msg({ id: "1", turnId: "t1", text: "Looking into it" })],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", true, undefined),
    expected: true,
  },
  {
    name: "routine-narration-codex",
    make: () => [
      msg({ id: "msg_abc123", turnId: "t1", itemType: "commentary", text: "Working on it" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, "codex"),
    expected: true,
  },
  {
    name: "routine-narration-wrong-provider",
    make: () => [
      msg({ id: "msg_abc123", turnId: "t1", itemType: "commentary", text: "Working on it" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, "claude"),
    expected: true,
  },
  {
    name: "routine-narration-duplicate",
    make: () => [
      msg({ id: "a:assistant:1", turnId: "t1", itemType: "commentary", text: "Working on it" }),
      msg({ id: "b:assistant:2", turnId: "t1", itemType: "commentary", text: "Working on it" }),
      msg({ id: "3", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, "claude"),
    expected: true,
  },
  {
    name: "routine-question-reported",
    make: () => [
      msg({ id: "1", turnId: "t1", itemType: "question_prompt", text: "Continue?" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: false,
  },
  {
    name: "routine-attachment-reported",
    make: () => [
      msg({ id: "1", turnId: "t1", text: "See file", attachments: attachment }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: false,
  },
  {
    name: "routine-other-turn-untouched",
    make: () => [
      msg({ id: "1", turnId: "t2", text: "[[no-update]]" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: true,
  },
  {
    name: "routine-user-message-ignored",
    make: () => [
      msg({ id: "1", turnId: "t1", author: "user", text: "hi" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: true,
  },
  {
    name: "routine-filler-no-call",
    make: () => [msg({ id: "1", turnId: "t1", text: "No output." })],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: false,
  },
  {
    name: "routine-silent-marker",
    make: () => [msg({ id: "1", turnId: "t1", text: "[SILENT]" })],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, undefined),
    expected: true,
  },
  {
    name: "routine-commentary-marker",
    make: () => [
      msg({ id: "a:assistant:1", turnId: "t1", itemType: "commentary", text: "[[no-update]]" }),
      msg({ id: "2", turnId: "t1", text: "[[no-update]]" }),
    ],
    run: (snap) => settleQuietRoutineTurn(snap, "t1", false, "claude"),
    expected: true,
  },
  {
    name: "channel-all-text",
    make: () => [msg({ id: "1", turnId: "t1", text: "One" }), msg({ id: "2", turnId: "t1", text: "Two" })],
    run: (snap) => settleQuietChannelTurn(snap, "t1"),
    expected: true,
  },
  {
    name: "channel-attachment-blocks",
    make: () => [
      msg({ id: "1", turnId: "t1", text: "One" }),
      msg({ id: "2", turnId: "t1", text: "See", attachments: attachment }),
    ],
    run: (snap) => settleQuietChannelTurn(snap, "t1"),
    expected: false,
  },
  {
    name: "channel-worknote-plus-text",
    make: () => [
      msg({ id: "1", turnId: "t1", itemType: "commentary", text: "Working" }),
      msg({ id: "2", turnId: "t1", text: "Done" }),
    ],
    run: (snap) => settleQuietChannelTurn(snap, "t1"),
    expected: true,
  },
  {
    name: "drop-markers-only",
    make: () => [msg({ id: "1", turnId: "t1", text: "[[no-update]]" })],
    run: (snap) => dropNoUpdateAnswers(snap, "t1"),
    expected: true,
  },
  {
    name: "drop-marker-plus-real",
    make: () => [msg({ id: "1", turnId: "t1", text: "[[no-update]]" }), msg({ id: "2", turnId: "t1", text: "Real" })],
    run: (snap) => dropNoUpdateAnswers(snap, "t1"),
    expected: false,
  },
  {
    name: "drop-no-marker",
    make: () => [msg({ id: "1", turnId: "t1", text: "Real" })],
    run: (snap) => dropNoUpdateAnswers(snap, "t1"),
    expected: false,
  },
  {
    name: "writes-marker-only",
    make: () => [msg({ id: "1", turnId: "t1", text: "[[no-update]]" })],
    run: (snap) => writesNoAnswer(snap, "t1"),
    expected: true,
  },
  {
    name: "writes-real-text",
    make: () => [msg({ id: "1", turnId: "t1", text: "Real" })],
    run: (snap) => writesNoAnswer(snap, "t1"),
    expected: false,
  },
  {
    name: "writes-worknote-only",
    make: () => [msg({ id: "1", turnId: "t1", itemType: "plan", text: "Planning" })],
    run: (snap) => writesNoAnswer(snap, "t1"),
    expected: true,
  },
  {
    name: "writes-other-turn-only",
    make: () => [msg({ id: "1", turnId: "t2", text: "Real" })],
    run: (snap) => writesNoAnswer(snap, "t1"),
    expected: true,
  },
];

const results: { name: string; pass: boolean }[] = cases.map((entry) => {
  const actual = entry.run(snapshot(entry.make()));
  return { name: entry.name, pass: actual === entry.expected };
});
const EXPECTED: Readonly<Record<string, string>> = {
  "isNoUpdateAnswer:\"[[no-update]]\"": "true",
  "isNoUpdateAnswer:\"  [[no-update]]  \"": "true",
  "isNoUpdateAnswer:\"[SILENT]\"": "true",
  "isNoUpdateAnswer:\"[Silent]\"": "true",
  "isNoUpdateAnswer:\"[[no-update]] trailing\"": "false",
  "isNoUpdateAnswer:\"\"": "false",
  "isNoUpdateAnswer:\"[[no-updat]\"": "false",
  "mayBecome:\"\"": "true",
  "mayBecome:\"[[\"": "true",
  "mayBecome:\"[[no-\"": "true",
  "mayBecome:\"[si\"": "true",
  "mayBecome:\"[SILENT\"": "true",
  "mayBecome:\"hello\"": "false",
  "mayBecome:\"[[no-update]]x\"": "false",
  "isFiller:\"No output.\"": "true",
  "isFiller:\"*** no reply ***\"": "true",
  "isFiller:\"EMPTY\"": "true",
  "isFiller:\"  no   response  \"": "true",
  "isFiller:\"no_reply\"": "true",
  "isFiller:\"real answer\"": "false",
  "isFiller:\"No output!\"": "true",
  "isFiller:\"😀 no output 😀\"": "true",
  "isTextAnswer:text-plain": "true",
  "isTextAnswer:text-commentary": "false",
  "isTextAnswer:text-plan": "false",
  "isTextAnswer:text-question": "false",
  "isTextAnswer:text-attachment": "false",
  "isTextAnswer:text-image-generation": "false",
  "steps-tool-present":
    '{"id":"t1:quiet-steps","turnId":"t1","author":"assistant","itemType":"commentary","text":"","createdAt":"2026-01-01T00:00:01.000Z","status":"completed"}',
  "steps-only-excluded": "null",
  "steps-blank-tool-text": "null",
  "steps-no-tool": "null",
  "steps-empty": "null",
  "messages:routine-marker-only": "[]",
  "messages:routine-marker-plus-reported":
    '[{"id":"2","author":"assistant","text":"Real answer.","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:routine-called-nonmarker":
    '[{"id":"1","author":"assistant","text":"Looking into it","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"}]',
  "messages:routine-narration-codex":
    '[{"id":"msg_abc123","author":"assistant","text":"Working on it","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"}]',
  "messages:routine-narration-wrong-provider": "[]",
  "messages:routine-narration-duplicate":
    '[{"id":"a:assistant:1","author":"assistant","text":"Working on it","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"}]',
  "messages:routine-question-reported":
    '[{"id":"1","author":"assistant","text":"Continue?","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"question_prompt"}]',
  "messages:routine-attachment-reported":
    '[{"id":"1","author":"assistant","text":"See file","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","attachments":[{"id":"a1","name":"f.txt","size":3,"kind":"file","mimeType":"text/plain","previewKind":"text","previewUrl":null}]}]',
  "messages:routine-other-turn-untouched":
    '[{"id":"1","author":"assistant","text":"[[no-update]]","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t2"}]',
  "messages:routine-user-message-ignored":
    '[{"id":"1","author":"user","text":"hi","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:routine-filler-no-call":
    '[{"id":"1","author":"assistant","text":"No output.","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:routine-silent-marker": "[]",
  "messages:routine-commentary-marker": "[]",
  "messages:channel-all-text":
    '[{"id":"1","author":"assistant","text":"One","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"},{"id":"2","author":"assistant","text":"Two","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"}]',
  "messages:channel-attachment-blocks":
    '[{"id":"1","author":"assistant","text":"One","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"},{"id":"2","author":"assistant","text":"See","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","attachments":[{"id":"a1","name":"f.txt","size":3,"kind":"file","mimeType":"text/plain","previewKind":"text","previewUrl":null}]}]',
  "messages:channel-worknote-plus-text":
    '[{"id":"1","author":"assistant","text":"Working","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"commentary"},{"id":"2","author":"assistant","text":"Done","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"routine_quiet_answer"}]',
  "messages:drop-markers-only": "[]",
  "messages:drop-marker-plus-real":
    '[{"id":"2","author":"assistant","text":"Real","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:drop-no-marker":
    '[{"id":"1","author":"assistant","text":"Real","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:writes-marker-only":
    '[{"id":"1","author":"assistant","text":"[[no-update]]","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:writes-real-text":
    '[{"id":"1","author":"assistant","text":"Real","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1"}]',
  "messages:writes-worknote-only":
    '[{"id":"1","author":"assistant","text":"Planning","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t1","itemType":"plan"}]',
  "messages:writes-other-turn-only":
    '[{"id":"1","author":"assistant","text":"Real","createdAt":"2026-01-01T00:00:00.000Z","status":"completed","turnId":"t2"}]',
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

function compare(name: string, run: () => unknown): void {
  const actual = outcome(run);
  results.push({ name, pass: actual === EXPECTED[name] });
  if (actual !== EXPECTED[name]) process.stderr.write(`${name}: ${actual}\n`);
}

function at(second: number): string {
  return new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString();
}

const noUpdateTexts = [
  "[[no-update]]",
  "  [[no-update]]  ",
  "[SILENT]",
  "[Silent]",
  "[[no-update]] trailing",
  "",
  "[[no-updat]",
];
for (const text of noUpdateTexts) {
  compare(`isNoUpdateAnswer:${JSON.stringify(text)}`, () => isNoUpdateAnswer(text));
}

const mayBecomeTexts = ["", "[[", "[[no-", "[si", "[SILENT", "hello", "[[no-update]]x"];
for (const text of mayBecomeTexts) {
  compare(`mayBecome:${JSON.stringify(text)}`, () => mayBecomeNoUpdateAnswer(text));
}

const fillerTexts = [
  "No output.",
  "*** no reply ***",
  "EMPTY",
  "  no   response  ",
  "no_reply",
  "real answer",
  "No output!",
  "😀 no output 😀",
];
for (const text of fillerTexts) {
  compare(`isFiller:${JSON.stringify(text)}`, () => isFillerAnswer(text));
}

const textAnswerMessages: Array<{ name: string; message: ConversationMessage }> = [
  { name: "text-plain", message: msg({ id: "1", turnId: "t1", text: "answer" }) },
  { name: "text-commentary", message: msg({ id: "1", turnId: "t1", itemType: "commentary", text: "working" }) },
  { name: "text-plan", message: msg({ id: "1", turnId: "t1", itemType: "plan", text: "planning" }) },
  { name: "text-question", message: msg({ id: "1", turnId: "t1", itemType: "question_prompt", text: "choose" }) },
  {
    name: "text-attachment",
    message: msg({
      id: "1",
      turnId: "t1",
      text: "see file",
      attachments: [
        {
          id: "a1",
          name: "f.txt",
          size: 3,
          kind: "file",
          mimeType: "text/plain",
          previewKind: "text",
          previewUrl: null,
        },
      ],
    }),
  },
  {
    name: "text-image-generation",
    message: msg({
      id: "1",
      turnId: "t1",
      imageGeneration: { prompt: "cat", resolution: "512x512", aspectRatio: "square" },
    }),
  },
];

for (const entry of textAnswerMessages) {
  compare(`isTextAnswer:${entry.name}`, () => isTextAnswer(entry.message));
}

function traceWith(steps: ConversationTurnTrace["steps"]): ConversationTurnTrace {
  return { startedAt: at(1), endedAt: at(9), steps };
}

const stepCases: Array<{ name: string; trace: ConversationTurnTrace; excluded?: string[] }> = [
  {
    name: "steps-tool-present",
    trace: traceWith([
      { id: "s1", kind: "tool", text: "running tests", startedAt: at(2), endedAt: at(3) },
      { id: "s2", kind: "message", text: "done", startedAt: at(4), endedAt: at(5) },
    ]),
  },
  {
    name: "steps-only-excluded",
    trace: traceWith([{ id: "s1", kind: "tool", text: "running tests", startedAt: at(2), endedAt: at(3) }]),
    excluded: ["s1"],
  },
  {
    name: "steps-blank-tool-text",
    trace: traceWith([{ id: "s1", kind: "tool", text: "   ", startedAt: at(2), endedAt: at(3) }]),
  },
  {
    name: "steps-no-tool",
    trace: traceWith([{ id: "s1", kind: "reasoning", text: "thinking", startedAt: at(2), endedAt: at(3) }]),
  },
  { name: "steps-empty", trace: traceWith([]) },
];

for (const entry of stepCases)
  compare(entry.name, () => quietRunStepsMessage("t1", entry.trace, new Set(entry.excluded ?? [])));
for (const entry of cases)
  compare(`messages:${entry.name}`, () => {
    const settled = snapshot(entry.make());
    entry.run(settled);
    return settled.messages;
  });

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, settles: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} routine quiet case(s) differ. See ${join(outDir, "report.json")}`);
}
