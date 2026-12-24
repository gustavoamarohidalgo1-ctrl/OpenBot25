import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { decodeCapturedSteps, renderStep } from "../src/backend/agent/handoff-tool-steps";

const outDir = join(import.meta.dir, "..", ".openbot-build", "handoff-tool-steps-native-e2e");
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

interface RenderCase {
  readonly name: string;
  readonly item: DynamicRecord;
  readonly expected: string | null;
}

const renderCases: RenderCase[] = [
  {
    name: "command-basic",
    item: {
      type: "commandExecution",
      status: "completed",
      command: "ls -la",
      exitCode: 0,
      aggregatedOutput: "file1\nfile2",
    },
    expected: "$ ls -la (exit 0)\nfile1\nfile2",
  },
  {
    name: "command-status-fallback",
    item: { type: "commandExecution", status: "failed", command: "make test" },
    expected: "$ make test (failed)",
  },
  { name: "command-missing", item: { type: "commandExecution", status: "completed" }, expected: null },
  {
    name: "command-empty",
    item: { type: "commandExecution", status: "completed", command: "" },
    expected: null,
  },
  {
    name: "command-output-tail",
    item: { type: "commandExecution", status: "completed", command: "big", aggregatedOutput: "o".repeat(700) },
    expected: `$ big (completed)\n…${"o".repeat(600)}`,
  },
  {
    name: "command-output-padded",
    item: { type: "commandExecution", status: "completed", command: "pad", aggregatedOutput: "  padded output  " },
    expected: "$ pad (completed)\npadded output",
  },
  {
    name: "command-long-clip",
    item: { type: "commandExecution", status: "completed", command: "c".repeat(500), exitCode: 2 },
    expected: `$ ${"c".repeat(399)}… (exit 2)`,
  },
  {
    name: "file-changes",
    item: {
      type: "fileChange",
      status: "completed",
      changes: [
        { path: "/a.ts", kind: { type: "add" } },
        { path: "/b.ts" },
        { kind: { type: "x" } },
        "junk",
        { path: "" },
      ],
    },
    expected: "files (completed): add /a.ts, change /b.ts",
  },
  { name: "file-changes-empty", item: { type: "fileChange", status: "completed", changes: [] }, expected: null },
  {
    name: "mcp-tool-server",
    item: { type: "mcpToolCall", status: "completed", server: "docs", tool: "search" },
    expected: "tool docs/search (completed)",
  },
  {
    name: "mcp-tool-no-server",
    item: { type: "mcpToolCall", status: "failed", tool: "fetch" },
    expected: "tool mcp/fetch (failed)",
  },
  {
    name: "mcp-tool-empty-server",
    item: { type: "mcpToolCall", status: "completed", server: "", tool: "fetch" },
    expected: "tool /fetch (completed)",
  },
  {
    name: "dynamic-tool-namespace",
    item: { type: "dynamicToolCall", status: "completed", namespace: "ns", tool: "run" },
    expected: "tool ns/run (completed)",
  },
  {
    name: "dynamic-tool-no-namespace",
    item: { type: "dynamicToolCall", status: "completed", tool: "run" },
    expected: "tool run (completed)",
  },
  {
    name: "tool-call-long-name",
    item: { type: "toolCall", status: "completed", name: "n".repeat(1200) },
    expected: `tool ${"n".repeat(999)}… (completed)`,
  },
  { name: "web-search", item: { type: "webSearch", query: "rust macros" }, expected: "searched: rust macros" },
  {
    name: "agent-note",
    item: { type: "agentMessage", id: "msg-1", phase: "commentary", text: "  Working on it  " },
    expected: "note: Working on it",
  },
  {
    name: "agent-final-phase",
    item: { type: "agentMessage", id: "msg-1", phase: "final", text: "Done" },
    expected: null,
  },
  {
    name: "agent-reasoning-id",
    item: { type: "agentMessage", id: "turn-1:reasoning", phase: "commentary", text: "thinking" },
    expected: null,
  },
  {
    name: "agent-thought-id",
    item: { type: "agentMessage", id: "turn-1:thought", phase: "commentary", text: "thinking" },
    expected: null,
  },
  {
    name: "agent-thought-numbered-id",
    item: { type: "agentMessage", id: "turn-1:thought:12", phase: "commentary", text: "thinking" },
    expected: null,
  },
  {
    name: "agent-thought-suffix-kept",
    item: { type: "agentMessage", id: "turn-1:thought:12x", phase: "commentary", text: "kept note" },
    expected: "note: kept note",
  },
  { name: "unknown-type", item: { type: "somethingElse", status: "completed" }, expected: null },
  { name: "missing-type", item: { status: "completed" }, expected: null },
  {
    name: "unicode",
    item: { type: "commandExecution", status: "completed", command: "echo café 😀", aggregatedOutput: "é".repeat(700) },
    expected: "$ echo café 😀 (completed)\n…" + "é".repeat(600),
  },
];

for (const entry of renderCases) record(`render:${entry.name}`, renderStep(entry.item) === entry.expected, true);

function commandStep(command: string, aggregatedOutput?: string): string | null {
  return renderStep({ type: "commandExecution", status: "completed", command, aggregatedOutput });
}

const unicodeSteps: Array<readonly [string, string | null, string | null]> = [
  ["command", commandStep("echo “¿Año?” 😀 e\u0301"), "$ echo “¿Año?” 😀 e\u0301 (completed)"],
  ["command-limit", commandStep("ñ".repeat(400)), `$ ${"ñ".repeat(400)} (completed)`],
  ["command-half-emoji", commandStep(`${"ñ".repeat(398)}😀ñ`), `$ ${"ñ".repeat(398)}… (completed)`],
  ["output-trim", commandStep("ls", "\u00a0\ufeffcanción\u0085\u00a0"), "$ ls (completed)\ncanción\u0085"],
  ["output-half-emoji", commandStep("ls", `a😀${"ñ".repeat(599)}`), `$ ls (completed)\n…${"ñ".repeat(599)}`],
  [
    "note",
    renderStep({ type: "agentMessage", id: "m1", phase: "commentary", text: "\u00a0Trabajo en la canción…" }),
    "note: Trabajo en la canción…",
  ],
];
for (const [name, actual, expected] of unicodeSteps) record(`unicode:${name}`, actual === expected, true);

interface DecodeCase {
  readonly name: string;
  readonly text: string;
  readonly expected: Array<[string, string]> | null;
}

const decodeCases: DecodeCase[] = [
  { name: "valid-entries", text: '{"t1":"steps one","t2":"steps two"}', expected: [["t1", "steps one"], ["t2", "steps two"]] },
  { name: "filtered-entries", text: '{"t1":"ok","n":42,"b":true,"z":null,"arr":[],"o":{}}', expected: [["t1", "ok"]] },
  { name: "empty-object", text: "{}", expected: [] },
  { name: "array-top", text: "[1,2]", expected: null },
  { name: "number-top", text: "5", expected: null },
  { name: "string-top", text: '"text"', expected: null },
  { name: "null-top", text: "null", expected: null },
  { name: "invalid-json", text: "{no-json", expected: null },
  { name: "unicode-values", text: '{"año":"“canción” 😀 e\\u0301"}', expected: [["año", "“canción” 😀 e\u0301"]] },
];

function decoded(text: string): Array<[string, string]> | null {
  try {
    return [...decodeCapturedSteps(text)];
  } catch (error) {
    if (error instanceof Error && error.message === "Invalid captured work steps.") return null;
    throw error;
  }
}

for (const entry of decodeCases) record(`decode:${entry.name}`, same(decoded(entry.text), entry.expected), true);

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
  throw new Error(`${report.failed} handoff steps case(s) differ. See ${join(outDir, "report.json")}`);
}
