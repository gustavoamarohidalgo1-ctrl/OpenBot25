import { nativeLibrary } from "../src/backend/native-request";
import * as n0 from "@openbot/contracts/ipc";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { TurnTraces, traceMessage } from "../src/backend/agent/turn-traces";

type TraceMessageDecision = {kind : "none"} |{kind : "found"|"thinking";index : number } ;
const EXCLUDED_ITEM_TYPES: readonly string[] = ["question_prompt", n0.CONVERSATION_PLAN_ITEM_TYPE, n0.CONVERSATION_SUBAGENTS_ITEM_TYPE, n0.CONVERSATION_MEMORY_CHANGES_ITEM_TYPE];
const callNative = nativeLibrary("agent/turn-traces");
function traceMessageNative(messages: readonly n0.ConversationMessage[], turnId: string): TraceMessageDecision | undefined { const result = callNative.decode("traceMessageNative", { op: "traceMessage", turnId, commentaryType: "commentary", excludedItemTypes: EXCLUDED_ITEM_TYPES, messages: messages.map(message => ({ author: message.author, turnId: message.turnId ?? null, itemType: message.itemType ?? null, text: message.text })) }); return result && result.kind !== "none" && result.index >= messages.length ? undefined : result; }

const outDir = join(import.meta.dir, "..", ".openbot-build", "turn-traces-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

let counter = 0;
function msg(
  author: ConversationMessage["author"],
  text: string,
  extra: Partial<ConversationMessage> = {},
): ConversationMessage {
  counter += 1;
  return {
    id: `m${counter}`,
    author,
    text,
    createdAt: "2026-12-01T00:00:00.000Z",
    status: "completed",
    ...extra,
  };
}

interface TraceCase {
  readonly name: string;
  readonly messages: ConversationMessage[];
  readonly turnId: string;
  readonly nativeExpected: boolean;
}

const cases: TraceCase[] = [
  {
    name: "latest-visible",
    turnId: "t1",
    messages: [msg("assistant", "first", { turnId: "t1" }), msg("assistant", "second", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "other-turn-skipped",
    turnId: "t1",
    messages: [msg("assistant", "mine", { turnId: "t1" }), msg("assistant", "other", { turnId: "t2" })],
    nativeExpected: true,
  },
  {
    name: "user-author-skipped",
    turnId: "t1",
    messages: [msg("assistant", "mine", { turnId: "t1" }), msg("user", "user text", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "commentary-fallback-latest",
    turnId: "t1",
    messages: [
      msg("assistant", "early thinking", { turnId: "t1", itemType: "commentary" }),
      msg("assistant", "late thinking", { turnId: "t1", itemType: "commentary" }),
    ],
    nativeExpected: true,
  },
  {
    name: "visible-beats-later-commentary",
    turnId: "t1",
    messages: [
      msg("assistant", "visible", { turnId: "t1" }),
      msg("assistant", "later thinking", { turnId: "t1", itemType: "commentary" }),
    ],
    nativeExpected: true,
  },
  {
    name: "excluded-item-types",
    turnId: "t1",
    messages: [
      msg("assistant", "visible", { turnId: "t1" }),
      msg("assistant", "plan text", { turnId: "t1", itemType: "plan" }),
      msg("assistant", "question text", { turnId: "t1", itemType: "question_prompt" }),
      msg("assistant", "subagents text", { turnId: "t1", itemType: "subagents" }),
      msg("assistant", "memory text", { turnId: "t1", itemType: "memory-changes" }),
    ],
    nativeExpected: true,
  },
  {
    name: "blank-text-skipped",
    turnId: "t1",
    messages: [msg("assistant", "visible", { turnId: "t1" }), msg("assistant", "   ", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "missing-turn-id-skipped",
    turnId: "t1",
    messages: [msg("assistant", "visible", { turnId: "t1" }), msg("assistant", "no turn")],
    nativeExpected: true,
  },
  { name: "empty-list", turnId: "t1", messages: [], nativeExpected: true },
  {
    name: "no-match",
    turnId: "t9",
    messages: [msg("assistant", "other turn", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "commentary-blank-text-returns",
    turnId: "t1",
    messages: [msg("assistant", "   ", { turnId: "t1", itemType: "commentary" })],
    nativeExpected: true,
  },
  {
    name: "spanish-reply",
    turnId: "t1",
    messages: [msg("assistant", "Canción 😀 “hola”", { turnId: "t1" }), msg("user", "¿Y qué?", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "unicode-blank-skipped",
    turnId: "t1",
    messages: [msg("assistant", "café", { turnId: "t1" }), msg("assistant", "\u00a0\ufeff\u3000", { turnId: "t1" })],
    nativeExpected: true,
  },
  {
    name: "next-line-control-is-text",
    turnId: "t1",
    messages: [msg("assistant", "café", { turnId: "t1" }), msg("assistant", "\u0085", { turnId: "t1" })],
    nativeExpected: true,
  },
];

for (const entry of cases) {
  process.env.OPENBOT_TURN_TRACES_DISABLED = "1";
  const expected = traceMessage(entry.messages, entry.turnId);
  delete process.env.OPENBOT_TURN_TRACES_DISABLED;
  const native = traceMessageNative(entry.messages, entry.turnId);
  const expectedIndex = expected === undefined ? -1 : entry.messages.indexOf(expected);
  const decisionOk = entry.nativeExpected
    ? native !== undefined &&
      ((expected === undefined && native.kind === "none") || (native.kind !== "none" && native.index === expectedIndex))
    : native === undefined;
  record(entry.name, traceMessage(entry.messages, entry.turnId) === expected && decisionOk, native !== undefined);
}

const traces = new TurnTraces();
const step = (text: string) => ({ completed: true, failed: false, text, command: text, result: text, tool: "bash" });
traces.begin("cut", "2026-12-01T00:00:00.000Z");
traces.observe("cut", "s1", "tool", step(`${"ñ".repeat(499)}😀`));
record("steps:emoji-kept-whole", traces.take("cut", "2026-12-01T00:00:01.000Z")?.steps[0]?.text === "ñ".repeat(499), true);
record("steps:taken-once", traces.take("cut", "2026-12-01T00:00:01.000Z") === null, true);
traces.begin("long", "2026-12-01T00:00:00.000Z");
for (let index = 0; index < 500; index += 1) traces.observe("long", `s${index}`, "tool", step("ñ".repeat(500)));
record("steps:long-turn-outcomes", traces.toolOutcomes("long").size === 500, true);
record("steps:long-turn-taken", traces.take("long", "2026-12-01T00:00:01.000Z")?.steps.length === 500, true);
record("steps:long-turn-taken-once", traces.take("long", "2026-12-01T00:00:01.000Z") === null, true);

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
  throw new Error(`${report.failed} turn trace case(s) differ. See ${join(outDir, "report.json")}`);
}
