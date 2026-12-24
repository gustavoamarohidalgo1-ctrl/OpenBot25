import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentRuntimePrompt } from "@openbot/contracts/ipc";
import { buildAttentionQueue } from "../src/backend/agent/attention-queue";
import type { AttentionQueueSources } from "../src/backend/agent/attention-queue-types";
import { createNativeRequest } from "../src/backend/native-request";

const clip = createNativeRequest("openbot_attention_clip", "utf8_growing");
const clipTextNative = (text: string, limit: number) => clip.select("text", { op: "clipText", text, limit }, "text");

const outDir = join(import.meta.dir, "..", ".openbot-build", "attention-clip-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function errorOf(run: () => unknown): string | null {
  try {
    run();
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

const directCases: Array<{
  name: string;
  text: string;
  limit: number;
  expected: string | undefined;
}> = [
  { name: "short", text: "hello", limit: 200, expected: "hello" },
  { name: "padded", text: "  hello  ", limit: 200, expected: "hello" },
  { name: "exact-limit", text: "x".repeat(200), limit: 200, expected: "x".repeat(200) },
  { name: "over-by-one", text: "x".repeat(201), limit: 200, expected: `${"x".repeat(199)}…` },
  { name: "limit-one", text: "hello", limit: 1, expected: "…" },
  { name: "limit-zero", text: "hello", limit: 0, expected: "…" },
  { name: "limit-two", text: "hello", limit: 2, expected: "h…" },
  { name: "empty", text: "", limit: 200, expected: "" },
  { name: "whitespace-only", text: "   ", limit: 200, expected: "" },
  { name: "internal-spaces", text: "a b c", limit: 200, expected: "a b c" },
  { name: "trim-controls", text: "\t\n hello \r\n", limit: 200, expected: "hello" },
  { name: "words-over-limit", text: "aa bb cc dd ee", limit: 10, expected: "aa bb cc …" },
  { name: "accent-cut", text: "café", limit: 3, expected: "ca…" },
  { name: "accent", text: "café", limit: 200, expected: "café" },
  { name: "astral", text: "😀😀", limit: 200, expected: "😀😀" },
  { name: "astral-exact-limit", text: "😀😀", limit: 4, expected: "😀😀" },
  { name: "astral-on-the-cut", text: "ab😀cd", limit: 4, expected: "ab…" },
  { name: "combined-cut", text: "e\u0301e\u0301e\u0301", limit: 5, expected: "e\u0301e\u0301…" },
  { name: "quotes", text: "“¿Continúo?”", limit: 200, expected: "“¿Continúo?”" },
  { name: "nbsp-trim", text: "\u00a0\ufeff ¿Sí? \u2028\u00a0", limit: 200, expected: "¿Sí?" },
  { name: "nel-kept", text: "\u0085a\u0085", limit: 200, expected: "\u0085a\u0085" },
  { name: "negative-limit", text: "hello", limit: -1, expected: undefined },
  { name: "fractional-limit", text: "hello", limit: 2.5, expected: undefined },
];

for (const entry of directCases) {
  const native = clipTextNative(entry.text, entry.limit);
  record(`direct:${entry.name}`, native === entry.expected, native !== undefined);
}

function promptOf(header: string, question: string, detail?: string): AgentRuntimePrompt {
  return {
    requestId: "r1",
    agentId: "a1",
    threadId: "t1",
    turnId: "turn-1",
    questions: [{ id: "q1", header, question, detail, isSecret: false, options: null }],
  };
}

function sourcesOf(prompts: AgentRuntimePrompt[]): AttentionQueueSources {
  return {
    agents: [{ id: "a1", threadId: "t1" }],
    tasks: () => [],
    pending: { prompts, approvals: [], takeovers: [] },
    unread: () => false,
    latestReply: () => null,
    turnAttachments: () => [],
  };
}

const wiredCases: Array<{
  name: string;
  prompts: AgentRuntimePrompt[];
  expectedTitle: string;
  expectedSummary: string;
}> = [
  {
    name: "header-and-question-clipped",
    prompts: [promptOf("H".repeat(250), "Q".repeat(600))],
    expectedTitle: `${"H".repeat(199)}…`,
    expectedSummary: `${"Q".repeat(499)}…`,
  },
  {
    name: "blank-header-uses-question",
    prompts: [promptOf("   ", "Q".repeat(250), "D".repeat(600))],
    expectedTitle: `${"Q".repeat(199)}…`,
    expectedSummary: `${"D".repeat(499)}…`,
  },
  {
    name: "short-fields",
    prompts: [promptOf("Short header", "Short question", "Short detail")],
    expectedTitle: "Short header",
    expectedSummary: "Short question",
  },
  {
    name: "spanish-fields",
    prompts: [promptOf("\u00a0", "¿Continúo con la canción? 😀", "Año “nuevo”")],
    expectedTitle: "¿Continúo con la canción? 😀",
    expectedSummary: "Año “nuevo”",
  },
];

for (const entry of wiredCases) {
  const actual = buildAttentionQueue(sourcesOf(entry.prompts));
  const item = actual[0];
  record(
    `wired:${entry.name}`,
    actual.length === 1 &&
      item?.title === entry.expectedTitle &&
      item?.summary === entry.expectedSummary,
    true,
  );
}

const numbered = [7, 8].map((requestId) => ({ ...promptOf("H", "Q"), requestId }));
record(
  "wired:number-request-ids",
  buildAttentionQueue(sourcesOf(numbered)).map((item) => item.id).join() === "prompt:a1:7,prompt:a1:8",
  true,
);

process.env.OPENBOT_ATTENTION_CLIP_DISABLED = "1";
const disabledError = errorOf(() => buildAttentionQueue(sourcesOf([promptOf("H".repeat(250), "Q")])));
const disabledNative = clipTextNative("hello", 200);
delete process.env.OPENBOT_ATTENTION_CLIP_DISABLED;
record(
  "disabled:facade-refuses",
  disabledError === "Native operation is unavailable." && disabledNative === undefined,
  false,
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
  throw new Error(`${report.failed} attention clip case(s) differ. See ${join(outDir, "report.json")}`);
}
