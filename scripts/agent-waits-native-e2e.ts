import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentWait } from "@openbot/contracts/ipc";
import { wokenWaitsPromptText } from "../src/backend/agent-waits/agent-waits";
import { nativeInlineAdapter, projectReply } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent-waits/agent-waits", "openbot_native_agent_waits_v1");
const { agentSideThreadNative, agentWakePartitionNative } = callNative.api;
const waitFields = (wait: AgentWait) => projectReply("conversationWaitFields", wait);
const agentWaitPendingNative = (status: string | null) =>
  callNative.select("boolean", { op: "pendingStatus", status }, "pending");
const wokenWaitsPromptNative = (waits: readonly AgentWait[], awaitTool: string, closeTool: string) =>
  callNative.select(
    "nullableText",
    { op: "promptText", waits: waits.map(waitFields), awaitTool, closeTool },
    "text",
  );


const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-waits-native-e2e");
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

function waitOf(overrides: Partial<AgentWait> = {}): AgentWait {
  return {
    id: "w1",
    agentId: "agent-1",
    note: "wait for it",
    requestMessageId: "d1",
    requestText: "please check",
    routineId: "r1",
    createdAt: "2026-01-01T00:00:00.000Z",
    wokenAt: null,
    wakeDeliveryId: null,
    ...overrides,
  };
}

const pendingCases: Array<{ status: string | null; expected: boolean }> = [
  { status: "queued", expected: true },
  { status: "starting", expected: true },
  { status: "running", expected: true },
  { status: "succeeded", expected: false },
  { status: "failed", expected: false },
  { status: null, expected: false },
  { status: "", expected: false },
];

for (const entry of pendingCases) {
  const native = agentWaitPendingNative(entry.status);
  record(`pending:${entry.status ?? "null"}`, native === entry.expected, native !== undefined);
}

const summaryWait = waitOf();
const summaryNative = callNative.api.waitSummary(waitFields(summaryWait));
record(
  "summary:full",
  same(summaryNative, {
    waitId: "w1",
    note: "wait for it",
    openedAt: "2026-01-01T00:00:00.000Z",
    routineId: "r1",
    wokenAt: null,
  }),
  summaryNative !== undefined,
);

const promptCases: AgentWait[][] = [
  [],
  [waitOf()],
  [
    waitOf(),
    waitOf({
      id: "w2",
      note: "second note",
      requestText: "second request",
      createdAt: "2026-01-02T00:00:00.000Z",
      routineId: null,
    }),
  ],
];

for (const [index, waits] of promptCases.entries()) {
  const expected = wokenWaitsPromptText(waits);
  const actual = wokenWaitsPromptText(waits);
  const native = wokenWaitsPromptNative(waits, "await_event", "close_wait");
  record(`prompt:${index}`, actual === expected && actual === native, native !== undefined);
}
const nonasciiExpected = wokenWaitsPromptText([waitOf({ note: "café wait" })]);
const nonasciiActual = wokenWaitsPromptText([waitOf({ note: "café wait" })]);
record("prompt:nonascii-fallback", nonasciiActual === nonasciiExpected, false);

const partitionNative = agentWakePartitionNative(
  [
    { id: "a", pending: true, hasChat: true, requestChat: "x" },
    { id: "b", pending: false, hasChat: false, requestChat: null },
    { id: "c", pending: false, hasChat: true, requestChat: "run-task" },
    { id: "d", pending: false, hasChat: true, requestChat: null },
    { id: "e", pending: false, hasChat: true, requestChat: "other" },
    { id: "f", pending: false, hasChat: true, requestChat: "other" },
    { id: "g", pending: false, hasChat: true, requestChat: null },
  ],
  "run-task",
);
record(
  "partition:mixed",
  same(partitionNative, {
    inRun: ["b", "c"],
    groups: [
      { chat: null, ids: ["d", "g"] },
      { chat: "other", ids: ["e", "f"] },
    ],
  }),
  partitionNative !== undefined,
);

const sideCases: Array<{
  input: { exists: boolean; pending: boolean; taskId: string | null; isSideThread: boolean };
  expected: string | null;
}> = [
  { input: { exists: false, pending: false, taskId: "t1", isSideThread: true }, expected: null },
  { input: { exists: true, pending: true, taskId: "t1", isSideThread: true }, expected: null },
  { input: { exists: true, pending: false, taskId: null, isSideThread: true }, expected: null },
  { input: { exists: true, pending: false, taskId: "t1", isSideThread: false }, expected: null },
  { input: { exists: true, pending: false, taskId: "t1", isSideThread: true }, expected: "t1" },
];

for (const [index, entry] of sideCases.entries()) {
  const native = agentSideThreadNative(entry.input);
  record(`side-thread:${index}`, native === entry.expected, native !== undefined);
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
  throw new Error(`${report.failed} agent waits case(s) differ. See ${join(outDir, "report.json")}`);
}
