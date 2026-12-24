import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  CONVERSATION_SUBAGENT_STATUSES,
  type ConversationSubagent,
  type ConversationSubagentStatus,
} from "@openbot/contracts/ipc";
import {
  endCodexChild,
  foldCodexChildItem,
  foldCodexSubagentItem,
  stopRunningSubagents,
} from "../src/backend/agent/subagent-updates";
import { nativeAdapter, nativeInlineAdapter, nativeStringFilter } from "../src/backend/native-request";

const subagentUpdatesOps = nativeInlineAdapter("agent/subagent-updates", "openbot_native_subagent_updates_v1").required;
const callNative = nativeAdapter("agent/subagent-updates");

function isNullableString(value: unknown): value is string | null {
  return value === null || value === undefined || typeof value === "string";
}

function isStatus(value: unknown): value is ConversationSubagentStatus {
  return typeof value === "string" && STATUSES.has(value);
}
const STATUSES = new Set<string>(CONVERSATION_SUBAGENT_STATUSES);

function subagentEndDecisionNative(
  currentStatus: string,
  newStatus: string,
  error: string | null,
): { readonly apply: boolean; readonly setError: boolean } | undefined {
  if (!isStatus(currentStatus) || !isStatus(newStatus) || newStatus === "running") return undefined;
  if (!isNullableString(error)) return undefined;
  return callNative.api.endDecision(currentStatus, newStatus, error ?? null);
}

function subagentReportSkipNative(
  last: { readonly id: string; readonly kind: string; readonly text: string } | null,
  subagentId: string,
  trimmedText: string,
): boolean | undefined {
  if (
    last !== null &&
    (typeof last.id !== "string" || typeof last.kind !== "string" || typeof last.text !== "string")
  ) {
    return undefined;
  }
  if (typeof subagentId !== "string" || typeof trimmedText !== "string") return undefined;
  return callNative.select(
    "boolean",
    {
      op: "reportSkip",
      lastId: last?.id ?? null,
      lastKind: last?.kind ?? null,
      lastText: last?.text ?? null,
      subagentId,
      trimmedText,
    },
    "skip",
  );
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "subagent-updates-native-e2e");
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

record(
  "reportSkip:same-text",
  subagentReportSkipNative({ id: "s1", kind: "text", text: "done" }, "sub", "done") === true,
  true,
);
record(
  "reportSkip:result-step-not-skipped",
  subagentReportSkipNative({ id: "sub:result", kind: "text", text: "done" }, "sub", "done") === false,
  true,
);
record(
  "reportSkip:tool-kind",
  subagentReportSkipNative({ id: "s1", kind: "tool", text: "done" }, "sub", "done") === false,
  true,
);
record(
  "reportSkip:different-text",
  subagentReportSkipNative({ id: "s1", kind: "text", text: "other" }, "sub", "done") === false,
  true,
);
record("reportSkip:no-last", subagentReportSkipNative(null, "sub", "done") === false, true);

record(
  "end:running-with-error",
  JSON.stringify(subagentEndDecisionNative("running", "failed", "boom")) === '{"apply":true,"setError":true}',
  true,
);
record(
  "end:running-empty-error",
  JSON.stringify(subagentEndDecisionNative("running", "completed", "")) === '{"apply":true,"setError":false}',
  true,
);
record(
  "end:running-null-error",
  JSON.stringify(subagentEndDecisionNative("running", "completed", null)) === '{"apply":true,"setError":false}',
  true,
);
record(
  "end:already-ended",
  JSON.stringify(subagentEndDecisionNative("completed", "failed", "boom")) === '{"apply":false,"setError":false}',
  true,
);
record("end:running-status-rejected", subagentEndDecisionNative("running", "running", null) === undefined, false);

record("resultJoin:with-empty", subagentUpdatesOps.subagentResultJoinNative(["a", "", "b"]) === "a\n\nb", true);
record("resultJoin:empty", subagentUpdatesOps.subagentResultJoinNative([]) === "", true);

{
  const rows: Array<[boolean, boolean, boolean, boolean]> = [
    [true, true, false, true],
    [true, false, false, false],
    [false, false, false, true],
    [false, true, true, false],
    [true, true, true, false],
    [false, false, true, false],
    [true, false, true, false],
    [false, true, false, true],
  ];
  for (const [background, keepBackground, isKept, expected] of rows) {
    record(
      `stopVerdict:${background}-${keepBackground}-${isKept}`,
      subagentUpdatesOps.subagentStopVerdictNative(background, keepBackground, isKept) === expected,
      true,
    );
  }
}

function makeSubagent(over: Partial<ConversationSubagent>): ConversationSubagent {
  return {
    id: "sub",
    title: "Title",
    agentType: null,
    prompt: null,
    status: "running",
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
    steps: [],
    error: null,
    ...over,
  };
}

const now = "2026-01-01T01:00:00.000Z";

{
  const push = (subagents: readonly ConversationSubagent[], id: string, text: string) =>
    foldCodexChildItem(subagents, "sub", { id, type: "agentMessage", text });
  const first = push([makeSubagent({})], "s1", "  hello  ") ?? [];
  record("wired:push-trims", first[0]?.steps[0]?.text === "hello", true);
  const second = push(first, "s1", "again") ?? [];
  record("wired:push-replaces", second[0]?.steps.length === 1 && second[0].steps[0]?.text === "again", true);
  record("wired:push-blank-rejected", push(second, "s2", "   ") === null && second[0]?.steps.length === 1, true);
  record("nonascii:wired-push-keeps", push(second, "s1", "café")?.[0]?.steps[0]?.text === "café", true);
  let capped: readonly ConversationSubagent[] = [makeSubagent({})];
  for (let index = 0; index <= 40; index += 1) capped = push(capped, `s${index}`, `t${index}`) ?? [];
  record("wired:push-limit", capped[0]?.steps.length === 40 && capped[0].steps[0]?.id === "s1", true);
}

{
  const settle = (subagent: ConversationSubagent, status: string, message: string) =>
    foldCodexSubagentItem([subagent], { tool: "wait", agentsStates: { sub: { status, message } } }, now);
  const done = makeSubagent({ steps: [{ id: "x", kind: "text", text: "done" }] });
  record("wired:report-skip", settle(done, "completed", " done ")?.[0]?.steps.length === 1, true);
  const appended = settle(done, "completed", "other")?.[0];
  record(
    "wired:report-append",
    appended?.steps.length === 2 && appended.steps[1]?.id === "sub:result" && appended.steps[1]?.text === "other",
    true,
  );
  const again = settle(makeSubagent({ steps: appended?.steps ?? [] }), "completed", "other")?.[0];
  record("wired:report-replace-result", again?.steps.length === 2, true);

  const ended = settle(makeSubagent({}), "completed", "")?.[0];
  record(
    "wired:end-applies",
    ended?.status === "completed" && ended.endedAt === now && ended.error === null && ended.steps.length === 0,
    true,
  );
  record(
    "wired:end-again-false",
    ended !== undefined && settle(ended, "failed", "boom") === null && endCodexChild([ended], "sub", "failed", now) === null,
    true,
  );
  const broken = settle(makeSubagent({}), "failed", "boom")?.[0];
  record("wired:end-sets-error", broken?.status === "failed" && broken.error === "boom", true);
}

{
  const normal = makeSubagent({ id: "n1" });
  const backgrounded = makeSubagent({ id: "b1", background: true });
  const kept = makeSubagent({ id: "k1" });
  const group = [normal, backgrounded, kept];
  const changed = stopRunningSubagents(group, now, {
    background: false,
    keep: new Set(["k1"]),
  });
  record(
    "wired:stop-running-selection",
    changed === true &&
      group.find((entry) => entry.id === "n1")?.status === "stopped" &&
      group.find((entry) => entry.id === "b1")?.status === "running" &&
      group.find((entry) => entry.id === "k1")?.status === "running",
    true,
  );
  const backgroundGroup = [backgrounded];
  const changedBackground = stopRunningSubagents(backgroundGroup, now, { background: true });
  record(
    "wired:stop-background-when-allowed",
    changedBackground === true && backgroundGroup.find((entry) => entry.id === "b1")?.status === "stopped",
    true,
  );
}

{
  const foldSubagent = nativeStringFilter("openbot_native_subagent_updates_v1");
  const toolCases: readonly { tool: string; input: object; kind: string; text: string }[] = [
    { tool: "Read", input: { file_path: "/a.ts" }, kind: "read", text: "/a.ts" },
    { tool: "NotebookRead", input: { notebook_path: "/nb.ipynb" }, kind: "read", text: "/nb.ipynb" },
    { tool: "Grep", input: { pattern: "TODO" }, kind: "search", text: "TODO" },
    { tool: "Glob", input: { pattern: "*.ts" }, kind: "search", text: "*.ts" },
    { tool: "Edit", input: { file_path: "/e.ts" }, kind: "edit", text: "/e.ts" },
    { tool: "MultiEdit", input: { notebook_path: "/m.ipynb" }, kind: "edit", text: "/m.ipynb" },
    { tool: "Write", input: { file_path: "/w.ts" }, kind: "edit", text: "/w.ts" },
    { tool: "NotebookEdit", input: { notebook_path: "/ne.ipynb" }, kind: "edit", text: "/ne.ipynb" },
    { tool: "Bash", input: { command: "ls -la" }, kind: "command", text: "ls -la" },
    { tool: "WebSearch", input: { query: "news" }, kind: "web", text: "news" },
    { tool: "WebFetch", input: { url: "https://example.test" }, kind: "web", text: "https://example.test" },
    { tool: "CustomTool", input: {}, kind: "tool", text: "CustomTool" },
  ];
  for (const { tool, input, kind, text } of toolCases) {
    const reply = foldSubagent(
      JSON.stringify({
        op: "foldClaudeMessage",
        now,
        stepLimit: 40,
        state: {
          turns: [["turn-1", { subagents: [makeSubagent({ id: "call-1", steps: [] })] }]],
          turnOf: [["call-1", "turn-1"]],
          aliases: [],
          streams: [],
        },
        parentToolUseId: "call-1",
        messageId: "message-1",
        message: { content: [{ type: "tool_use", id: "step-1", name: tool, input }] },
      }),
    );
    const change = JSON.parse(JSON.parse(reply ?? "{}").result?.change ?? "null");
    record(
      `claude-step:${tool}`,
      JSON.stringify(change?.subagents?.[0]?.steps) === JSON.stringify([{ id: "step-1", kind, text }]),
      true,
    );
  }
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
  throw new Error(`${report.failed} subagent updates case(s) differ. See ${join(outDir, "report.json")}`);
}
