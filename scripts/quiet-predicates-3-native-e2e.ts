import type { NativeRecord } from "../src/backend/native-protocol-types";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/quiet-predicates", "openbot_native_quiet_predicates_v1");
const dropNoUpdateAnswersNative = (turnId: string, messages: readonly NativeRecord<"DropNoUpdateAnswersMessagesInputItem">[]): string | undefined => callNative.api.dropNoUpdate(turnId, messages.map((message) => ({ ...message })));
const settleQuietChannelTurnNative = (turnId: string, messages: readonly NativeRecord<"SettleQuietChannelTurnMessagesInputItem">[]): string | undefined => callNative.api.settleQuiet(turnId, messages.map((message) => ({ ...message })));

const quietPredicatesOps = nativeInlineAdapter("agent/quiet-predicates", "openbot_native_quiet_predicates_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-predicates-3-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => canonical(entry)).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}
function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({ name, pass: canonical(native) === canonical(expected), nativeUsed: native !== undefined });
}
check("work-note-commentary", quietPredicatesOps.isWorkNoteNative("commentary"), true);
check("work-note-plan", quietPredicatesOps.isWorkNoteNative("plan"), true);
check("work-note-answer", quietPredicatesOps.isWorkNoteNative("answer"), false);
check(
  "text-answer-plain",
  quietPredicatesOps.isTextAnswerNative({ itemType: "answer", attachmentsLength: 0, hasImage: false, hasVideo: false }),
  true,
);
check(
  "text-answer-commentary",
  quietPredicatesOps.isTextAnswerNative({
    itemType: "commentary",
    attachmentsLength: 0,
    hasImage: false,
    hasVideo: false,
  }),
  false,
);
check(
  "text-answer-attachment",
  quietPredicatesOps.isTextAnswerNative({ itemType: "answer", attachmentsLength: 2, hasImage: false, hasVideo: false }),
  false,
);
check(
  "carries-text",
  quietPredicatesOps.carriesContentNative({
    itemType: "answer",
    text: " hi ",
    attachmentsLength: 0,
    hasImage: false,
    hasVideo: false,
  }),
  true,
);
check(
  "carries-empty",
  quietPredicatesOps.carriesContentNative({
    itemType: "answer",
    text: "   ",
    attachmentsLength: 0,
    hasImage: false,
    hasVideo: false,
  }),
  false,
);
check(
  "carries-question",
  quietPredicatesOps.carriesContentNative({
    itemType: "question_prompt",
    text: "",
    attachmentsLength: 0,
    hasImage: false,
    hasVideo: false,
  }),
  true,
);
check(
  "marker-streaming",
  quietPredicatesOps.isNoUpdateMarkerNative({
    author: "assistant",
    isTextAnswer: true,
    status: "streaming",
    text: "[[no",
    mayBecome: true,
    isNoUpdate: false,
  }),
  true,
);
check(
  "marker-done",
  quietPredicatesOps.isNoUpdateMarkerNative({
    author: "assistant",
    isTextAnswer: true,
    status: "completed",
    text: "[[no-update]]",
    mayBecome: false,
    isNoUpdate: true,
  }),
  true,
);
check(
  "marker-user",
  quietPredicatesOps.isNoUpdateMarkerNative({
    author: "user",
    isTextAnswer: true,
    status: "completed",
    text: "[[no-update]]",
    mayBecome: false,
    isNoUpdate: true,
  }),
  false,
);
check(
  "quiet-steps-message",
  parseNative(
    quietPredicatesOps.quietRunStepsNative({
      turnId: "t1",
      steps: [{ kind: "tool", text: "ran", id: "s1" }],
      noUpdateSteps: [],
      startedAt: "2026-01-01T00:00:00Z",
      itemId: "routine-quiet-steps:t1",
    }),
  ),
  {
    id: "routine-quiet-steps:t1",
    turnId: "t1",
    author: "assistant",
    itemType: "commentary",
    text: "",
    createdAt: "2026-01-01T00:00:00Z",
    status: "completed",
  },
);
check(
  "quiet-steps-none",
  quietPredicatesOps.quietRunStepsNative({
    turnId: "t1",
    steps: [{ kind: "tool", text: "ran", id: "s1" }],
    noUpdateSteps: ["s1"],
    startedAt: "2026-01-01T00:00:00Z",
    itemId: "x",
  }),
  "",
);
check(
  "drop-no-update",
  parseNative(
    dropNoUpdateAnswersNative("t1", [
      {
        author: "assistant",
        turnId: "t1",
        isTextAnswer: true,
        isNoUpdate: true,
        isWorkNote: false,
        carriesContent: true,
      },
      {
        author: "assistant",
        turnId: "t1",
        isTextAnswer: false,
        isNoUpdate: false,
        isWorkNote: true,
        carriesContent: true,
      },
    ]),
  ),
  { removeIndexes: [0], result: true },
);
check(
  "settle-quiet-ok",
  parseNative(
    settleQuietChannelTurnNative("t1", [
      { author: "assistant", turnId: "t1", isWorkNote: false, isTextAnswer: true },
      { author: "assistant", turnId: "t1", isWorkNote: true, isTextAnswer: false },
    ]),
  ),
  { ok: true, indexes: [0] },
);
check(
  "settle-quiet-blocked",
  parseNative(
    settleQuietChannelTurnNative("t1", [{ author: "assistant", turnId: "t1", isWorkNote: false, isTextAnswer: false }]),
  ),
  { ok: false, indexes: [] },
);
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
  throw new Error(`${report.failed} quiet predicates 3 case(s) differ. See ${join(outDir, "report.json")}`);
}
