import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { piMessageItems } from "../src/backend/pi-messages";

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-messages-native-e2e");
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

interface TextCase {
  readonly name: string;
  readonly content: unknown;
}

const textCases: TextCase[] = [
  { name: "string-content", content: "hello" },
  {
    name: "text-blocks",
    content: [
      { type: "text", text: "one" },
      { type: "image", text: "skip" },
      { type: "text", text: "two" },
      "junk",
      { type: "text", text: 5 },
    ],
  },
  { name: "empty-array", content: [] },
  { name: "number-content", content: 42 },
  { name: "null-content", content: null },
  { name: "object-content", content: { type: "text", text: "x" } },
  { name: "accents", content: "café" },
];

interface ShellCase {
  readonly name: string;
  readonly tool: string | null;
  readonly args: unknown;
}

const shellCases: ShellCase[] = [
  { name: "bash-command", tool: "bash", args: { command: "ls -la" } },
  { name: "powershell-command", tool: "powershell", args: { command: "Get-ChildItem" } },
  { name: "other-tool", tool: "read", args: { command: "ls" } },
  { name: "null-tool", tool: null, args: { command: "ls" } },
  { name: "missing-command", tool: "bash", args: {} },
  { name: "empty-command", tool: "bash", args: { command: "" } },
  {
    name: "long-command-sliced",
    tool: "bash",
    args: { command: "c".repeat(INPUT_LIMITS.messageText + 100) },
  },
  { name: "accents", tool: "bash", args: { command: "echo café" } },
];

interface ItemsCase {
  readonly name: string;
  readonly message: unknown;
}

const itemsCases: ItemsCase[] = [
  {
    name: "user-plain",
    message: { role: "user", content: "hello there" },
  },
  {
    name: "user-turn-context-stripped",
    message: { role: "user", content: "<openbot_turn_style>\nstyle\n</openbot_turn_style>\nreal question" },
  },
  {
    name: "tool-result-ok",
    message: {
      role: "toolResult",
      toolCallId: "call-1",
      toolName: "read",
      content: [{ type: "text", text: "file body" }],
    },
  },
  {
    name: "tool-result-error",
    message: { role: "toolResult", toolName: "bash", isError: true, content: "boom" },
  },
  {
    name: "assistant-final-text",
    message: { role: "assistant", stopReason: "stop", content: [{ type: "text", text: "answer" }] },
  },
  {
    name: "assistant-tooluse-commentary",
    message: {
      role: "assistant",
      stopReason: "toolUse",
      content: [
        { type: "text", text: "checking" },
        { type: "thinking", thinking: "hmm" },
      ],
    },
  },
  {
    name: "assistant-tool-call-block",
    message: {
      role: "assistant",
      content: [
        { type: "toolCall", id: "tc1", name: "bash", arguments: { command: "ls -la" } },
        { type: "toolCall", name: "read", arguments: { path: "/x" } },
        "junk",
        { type: "thinking", thinking: 5 },
      ],
    },
  },
  { name: "unknown-role", message: { role: "system", content: "x" } },
  { name: "null-message", message: null },
  { name: "missing-role", message: { content: "x" } },
  {
    name: "accents",
    message: { role: "user", content: "café question" },
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "text:string-content": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "hello" }] }],
  "text:text-blocks": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "one\ntwo" }] }],
  "text:empty-array": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "" }] }],
  "text:number-content": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "" }] }],
  "text:null-content": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "" }] }],
  "text:object-content": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "" }] }],
  "text:accents": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "café" }] }],
  "shell:bash-command": [
    {
      id: "tc1",
      type: "dynamicToolCall",
      tool: "bash",
      arguments: { command: "ls -la" },
      command: "ls -la",
      status: "inProgress",
    },
  ],
  "shell:powershell-command": [
    {
      id: "tc1",
      type: "dynamicToolCall",
      tool: "powershell",
      arguments: { command: "Get-ChildItem" },
      command: "Get-ChildItem",
      status: "inProgress",
    },
  ],
  "shell:other-tool": [
    { id: "tc1", type: "dynamicToolCall", tool: "read", arguments: { command: "ls" }, status: "inProgress" },
  ],
  "shell:null-tool": [
    { id: "tc1", type: "dynamicToolCall", tool: null, arguments: { command: "ls" }, status: "inProgress" },
  ],
  "shell:missing-command": [{ id: "tc1", type: "dynamicToolCall", tool: "bash", arguments: {}, status: "inProgress" }],
  "shell:empty-command": [
    { id: "tc1", type: "dynamicToolCall", tool: "bash", arguments: { command: "" }, status: "inProgress" },
  ],
  "shell:long-command-sliced": [
    {
      id: "tc1",
      type: "dynamicToolCall",
      tool: "bash",
      arguments: { command: "c".repeat(INPUT_LIMITS.messageText + 100) },
      command: "c".repeat(INPUT_LIMITS.messageText),
      status: "inProgress",
    },
  ],
  "shell:accents": [
    {
      id: "tc1",
      type: "dynamicToolCall",
      tool: "bash",
      arguments: { command: "echo café" },
      command: "echo café",
      status: "inProgress",
    },
  ],
  "user-plain": [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "hello there" }] }],
  "user-turn-context-stripped": [
    { id: "msg-1", type: "userMessage", content: [{ type: "text", text: "real question" }] },
  ],
  "tool-result-ok": [
    {
      id: "call-1",
      type: "dynamicToolCall",
      tool: "read",
      status: "completed",
      contentItems: [{ type: "inputText", text: "file body" }],
    },
  ],
  "tool-result-error": [
    {
      id: "msg-1",
      type: "dynamicToolCall",
      tool: "bash",
      status: "failed",
      contentItems: [{ type: "inputText", text: "boom" }],
    },
  ],
  "assistant-final-text": [{ id: "msg-1:text:0", type: "agentMessage", text: "answer", phase: "final_answer" }],
  "assistant-tooluse-commentary": [
    { id: "msg-1:text:0", type: "agentMessage", text: "checking", phase: "commentary" },
    { id: "msg-1:thinking:1", type: "reasoning", text: "hmm", summary: ["hmm"] },
  ],
  "assistant-tool-call-block": [
    {
      id: "tc1",
      type: "dynamicToolCall",
      tool: "bash",
      arguments: { command: "ls -la" },
      command: "ls -la",
      status: "inProgress",
    },
    { id: "msg-1:tool:1", type: "dynamicToolCall", tool: "read", arguments: { path: "/x" }, status: "inProgress" },
  ],
  "unknown-role": [],
  "null-message": [],
  "missing-role": [],
  accents: [{ id: "msg-1", type: "userMessage", content: [{ type: "text", text: "café question" }] }],
};

const messages = [
  ...textCases.map(({ name, content }) => ({ name: `text:${name}`, message: { role: "user", content } })),
  ...shellCases.map(({ name, tool, args }) => ({
    name: `shell:${name}`,
    message: { role: "assistant", content: [{ type: "toolCall", id: "tc1", name: tool, arguments: args }] },
  })),
  ...itemsCases,
];
for (const { name, message } of messages) {
  record(name, isDeepStrictEqual(piMessageItems(message, "msg-1"), EXPECTED[name]), true);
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
  throw new Error(`${report.failed} pi message case(s) differ. See ${join(outDir, "report.json")}`);
}
