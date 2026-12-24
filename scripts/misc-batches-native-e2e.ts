import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeAdapter, nativeDocument, nativeInlineAdapter } from "../src/backend/native-request";
import { toOutputNative, toRunNative } from "../src/backend/workflows/workflow-run-store-native";

const callNative = nativeAdapter("workflows/github-output");
const githubOutputOps = nativeInlineAdapter("workflows/github-output", "openbot_native_github_output_v1").required;

import type { NativeRecord } from "../src/backend/native-protocol-types";

function outputItemNative(
  fields: NativeRecord<"OutputItemInput">,
): { number: number; pullRequest: boolean | null } | null | undefined {
  return nativeDocument("json", callNative.select("text", { op: "outputItem", ...fields }));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-batches-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];
const START = "--- external event input ---";
const END = "--- end of external event input ---";

push(results, "without-events-plain", githubOutputOps.withoutEventsNative("hello world", START, END), "hello world");
push(
  results,
  "without-events-frame",
  githubOutputOps.withoutEventsNative(`before\n${START}\nsecret\n${END}\nafter`, START, END),
  "before\n\nafter",
);
push(
  results,
  "without-events-input-name",
  githubOutputOps.withoutEventsNative(
    `Input 1:\n\n--- external event input ---\nx\n--- end of external event input ---\nbody`,
    START,
    END,
  ),
  "\nbody",
);
push(
  results,
  "without-events-empty-input",
  githubOutputOps.withoutEventsNative(`Input 1:\nInput 2:\n\nbody`, START, END),
  "Input 1:\nInput 2:\n\nbody",
);

push(
  results,
  "output-repository-field",
  githubOutputOps.outputRepositoryNative({
    field: "octo/repo",
    fieldValid: true,
    repositories: [],
    eventRepository: null,
  }),
  "octo/repo",
);
push(
  results,
  "output-repository-invalid",
  githubOutputOps.outputRepositoryNative({
    field: "bad",
    fieldValid: false,
    repositories: ["a/b"],
    eventRepository: null,
  }),
  null,
);
push(
  results,
  "output-repository-trigger",
  githubOutputOps.outputRepositoryNative({
    field: "trigger",
    fieldValid: false,
    repositories: ["Octo/Repo", "other/one"],
    eventRepository: "octo/repo",
  }),
  "Octo/Repo",
);
push(
  results,
  "output-repository-first",
  githubOutputOps.outputRepositoryNative({
    field: null,
    fieldValid: false,
    repositories: ["first/one"],
    eventRepository: "missing/x",
  }),
  "first/one",
);

push(
  results,
  "output-item-input",
  outputItemNative({ itemField: "input", inputNumber: 42, repository: "a/b", runItem: null }),
  { number: 42, pullRequest: null },
);
push(
  results,
  "output-item-run",
  outputItemNative({
    itemField: "trigger",
    inputNumber: null,
    repository: "Octo/Repo",
    runItem: { repository: "octo/repo", number: 7, pullRequest: true },
  }),
  { number: 7, pullRequest: true },
);
push(
  results,
  "output-item-mismatch",
  outputItemNative({
    itemField: "trigger",
    inputNumber: null,
    repository: "a/b",
    runItem: { repository: "c/d", number: 7, pullRequest: false },
  }),
  null,
);

push(
  results,
  "to-run",
  toRunNative(
    {
      id: "run-1",
      workflowId: "wf-1",
      number: 3,
      triggerNodeId: "trig",
      fromNodeId: null,
      source: "manual",
      status: "done",
      error: null,
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: null,
      scheduledFor: null,
      payload: "{}",
    },
    { nodes: [], edges: [] },
  ),
  {
    id: "run-1",
    workflowId: "wf-1",
    number: 3,
    triggerNodeId: "trig",
    fromNodeId: null,
    source: "manual",
    status: "done",
    error: null,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
    scheduledFor: null,
    payload: "{}",
    graph: { nodes: [], edges: [] },
  },
);
push(
  results,
  "to-output",
  toOutputNative({
    stepId: "s1",
    connectionId: "c1",
    placeId: "p1",
    text: "hi",
    status: "sent",
    reason: null,
  }),
  { stepId: "s1", connectionId: "c1", placeId: "p1", text: "hi", status: "sent", reason: null },
);

push(
  results,
  "renamed-keys",
  parsed(mailboxStoreOps.withCurrentAgentKeysNative({ botId: "b-1", kind: "bot" }, { botId: "agentId" })),
  {
    agentId: "b-1",
    kind: "bot",
  },
);
push(
  results,
  "renamed-keys-kept",
  parsed(mailboxStoreOps.withCurrentAgentKeysNative({ botId: "b-1", agentId: "a-1" }, { botId: "agentId" })),
  { agentId: "a-1" },
);
push(
  results,
  "current-actor",
  parsed(mailboxStoreOps.toCurrentActorNative({ kind: "bot", botId: "b-1" }, { botId: "agentId" })),
  {
    kind: "agent",
    agentId: "b-1",
  },
);
push(results, "current-actor-null", mailboxStoreOps.toCurrentActorNative("raw", { botId: "agentId" }), "null");
push(
  results,
  "current-reaction",
  parsed(
    mailboxStoreOps.toCurrentReactionNative(
      { messageId: "m1", actor: { kind: "bot", botId: "b-2" } },
      { botId: "agentId" },
    ),
  ),
  { messageId: "m1", actor: { kind: "agent", agentId: "b-2" } },
);
push(
  results,
  "current-message",
  parsed(
    mailboxStoreOps.toCurrentMessageNative({
      value: {
        id: "m1",
        sender: { kind: "bot", botId: "b-1" },
        senderMember: { id: "mem-1" },
        replyToMessageId: "",
        text: "hi",
      },
      sender: { kind: "agent", agentId: "b-1" },
      hasSenderMember: true,
      senderMember: { id: "mem-1" },
      replyToEmpty: true,
    }),
  ),
  {
    id: "m1",
    sender: { kind: "agent", agentId: "b-1" },
    replyToMessageId: null,
    text: "hi",
    senderMember: { id: "mem-1" },
  },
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
  throw new Error(`${report.failed} misc batch case(s) differ. See ${join(outDir, "report.json")}`);
}
