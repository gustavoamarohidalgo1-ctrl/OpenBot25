import type { NativeRecord } from "../src/backend/native-protocol-types";
import { CHAT_VISUAL_ITEM_TYPE_PREFIX } from "@openbot/contracts/chat-visual";
import * as n0 from "@openbot/contracts/ipc";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSummary, AskSideQuestionInput, ConversationMessage } from "@openbot/contracts/ipc";
import { chatTranscript, sideQuestionPrompt } from "../src/backend/agent/side-question";
import { nativeAdapter } from "../src/backend/native-request";

type ChatTranscriptEntry = NativeRecord <"ChatTranscriptEntry">;
const EXCLUDED_ITEM_TYPES: readonly string[] = ["commentary", "question_prompt", "agent_attachment", n0.AGENT_WELCOME_ITEM_TYPE, n0.CHANNEL_RESUME_ITEM_TYPE, n0.CONVERSATION_PLAN_ITEM_TYPE, n0.CONVERSATION_SUBAGENTS_ITEM_TYPE, n0.ROUTINE_QUIET_ANSWER_ITEM_TYPE,];
const chatTranscriptNative = (agentName: string, messages: readonly n0.ConversationMessage[], budget: number, messageCharacters: number): ChatTranscriptEntry[] | undefined => callNative.decode("chatTranscriptNative", { op: "chatTranscript", agentName, budget, messageCharacters, visualPrefix: CHAT_VISUAL_ITEM_TYPE_PREFIX, exclusions: EXCLUDED_ITEM_TYPES, messages: messages.map((message) => ({ author: message.author, text: message.text, itemType: message.itemType ?? null, senderMemberName: message.senderMember?.name ?? null, senderAgentId: message.senderAgentId ?? null, })), });

const callNative = nativeAdapter("agent/side-question");
function earlierTurnsNative(
  earlier: AskSideQuestionInput["earlier"],
  messageCharacters: number,
  earlierCharacters: number,
): AskSideQuestionInput["earlier"] | undefined {
  return callNative.api.earlierTurns(
    messageCharacters,
    earlierCharacters,
    earlier.map((turn) => ({ question: turn.question, answer: turn.answer })),
  );
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "side-question-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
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

const agent = { name: "Ada" };

interface ChatCase {
  readonly name: string;
  readonly messages: ConversationMessage[];
  readonly budget?: number;
}

const chatCases: ChatCase[] = [
  {
    name: "sender-naming",
    messages: [
      msg("user", "hello"),
      msg("assistant", "hi there"),
      msg("assistant", "from other", { senderAgentId: "agent-2" }),
      msg("agent", "own reply"),
    ],
  },
  {
    name: "member-names",
    messages: [
      msg("user", "from member", { senderMember: { id: "m1", name: "Bea" } }),
      msg("user", "empty name", { senderMember: { id: "m2", name: "" } }),
      msg("user", "no member"),
    ],
  },
  {
    name: "filtering",
    messages: [
      msg("system", "system text"),
      msg("assistant", "commentary text", { itemType: "commentary" }),
      msg("assistant", "question text", { itemType: "question_prompt" }),
      msg("assistant", "welcome text", { itemType: "agent_welcome" }),
      msg("assistant", "plan text", { itemType: "plan" }),
      msg("assistant", "visual text", { itemType: "visual-reply:1" }),
      msg("assistant", "   "),
      msg("assistant", "kept text"),
    ],
  },
  {
    name: "slice-long-text",
    messages: [msg("user", "x".repeat(5000))],
  },
  {
    name: "budget-break",
    budget: 12,
    messages: [msg("user", "12345"), msg("assistant", "abcde"), msg("agent", "vwxyz")],
  },
  {
    name: "budget-exact-fit",
    budget: 15,
    messages: [msg("user", "12345"), msg("assistant", "abcde"), msg("agent", "vwxyz")],
  },
  {
    name: "budget-zero",
    budget: 0,
    messages: [msg("user", "hello")],
  },
  { name: "empty-messages", messages: [] },
  {
    name: "unicode-text",
    messages: [
      msg("user", "¿Año “nuevo”? 😀 e\u0301", { senderMember: { id: "m1", name: "José" } }),
      msg("assistant", "\u00a0\ufeff"),
      msg("assistant", "\u0085"),
    ],
  },
  {
    name: "unicode-budget",
    budget: 8,
    messages: [msg("user", "a"), msg("user", "ñ😀"), msg("assistant", "😀e\u0301é")],
  },
  {
    name: "unicode-half-emoji",
    messages: [msg("user", `${"ñ".repeat(3999)}😀`)],
  },
];

const HIDDEN_ITEM_TYPES = new Set(["commentary", "question_prompt", "agent_welcome", "plan"]);

function cutText(text: string, limit: number): string {
  return text.slice(0, limit).replace(/[\ud800-\udbff](?![\udc00-\udfff])/u, "");
}

function expectedChat(messages: ConversationMessage[], budget: number): Array<{ from: string; text: string }> {
  const kept: Array<{ from: string; text: string }> = [];
  let characters = 0;
  for (const message of [...messages].reverse()) {
    if (message.author === "system" || !message.text.trim()) continue;
    if (HIDDEN_ITEM_TYPES.has(message.itemType ?? "") || message.itemType?.startsWith("visual-reply:")) continue;
    const text = cutText(message.text, 4000);
    if (characters + text.length > budget) break;
    characters += text.length;
    const other = message.senderAgentId ? "Another agent" : agent.name;
    const from = message.author === "user" ? (message.senderMember?.name ?? "User") : other;
    kept.push({ from, text });
  }
  return kept.reverse();
}

for (const entry of chatCases) {
  const budget = entry.budget ?? 60_000;
  const expected = expectedChat(entry.messages, budget);
  const native = chatTranscriptNative(agent.name, entry.messages, budget, 4000);
  const wired = chatTranscript(agent, entry.messages, budget);
  record(`chat:${entry.name}`, same(wired, expected) && same(native, expected), native !== undefined);
}

function fullAgent(): AgentSummary {
  return {
    id: "agent-1",
    name: "Ada",
    title: "Writer",
    description: "Writes short notes.",
    notifications: false,
    provider: "claude",
    model: "claude-sonnet",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/workspace",
    preview: "",
    updatedAt: null,
    avatarSeed: "agent-1",
    avatarHue: null,
    avatarUrl: null,
  };
}

function expectedEarlier(turns: AskSideQuestionInput["earlier"]): AskSideQuestionInput["earlier"] {
  const kept: Array<{ question: string; answer: string }> = [];
  let characters = 0;
  for (const turn of [...turns].reverse()) {
    const question = cutText(turn.question, 4000);
    const answer = cutText(turn.answer, 4000);
    if (characters + question.length + answer.length > 60_000) break;
    characters += question.length + answer.length;
    kept.push({ question, answer });
  }
  return kept.reverse();
}

interface EarlierCase {
  readonly name: string;
  readonly earlier: AskSideQuestionInput["earlier"];
}

const manyTurns: AskSideQuestionInput["earlier"] = [];
for (let index = 0; index < 10; index += 1) {
  manyTurns.push({ question: "q".repeat(4000), answer: "a".repeat(4000) });
}

const earlierCases: EarlierCase[] = [
  {
    name: "two-turns",
    earlier: [
      { question: "first q", answer: "first a" },
      { question: "second q", answer: "second a" },
    ],
  },
  { name: "empty-earlier", earlier: [] },
  { name: "budget-walk", earlier: manyTurns },
  {
    name: "slice-long-fields",
    earlier: [{ question: "q".repeat(5000), answer: "a".repeat(5000) }],
  },
  {
    name: "unicode-turn",
    earlier: [{ question: "¿Año “nuevo”? 😀 e\u0301", answer: `${"ñ".repeat(3999)}😀` }],
  },
];

for (const entry of earlierCases) {
  const native = earlierTurnsNative(entry.earlier, 4000, 60_000);
  const expected = expectedEarlier(entry.earlier);
  const input: AskSideQuestionInput = { agentId: "agent-1", question: "current", earlier: entry.earlier };
  const prompt = sideQuestionPrompt(fullAgent(), [], input);
  record(
    `earlier:${entry.name}`,
    same(native, expected) && expected.every((turn) => prompt.includes(JSON.stringify(turn.question))),
    native !== undefined,
  );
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
  throw new Error(`${report.failed} side question case(s) differ. See ${join(outDir, "report.json")}`);
}
