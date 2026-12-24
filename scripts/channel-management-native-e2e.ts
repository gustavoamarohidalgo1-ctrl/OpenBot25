import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { AgentSummary, Channel, ChannelTask } from "@openbot/contracts/ipc";
import { channelDraftChange, channelWorkOwners } from "../src/backend/channel-management";
import { operations as channelManagementOps } from "../src/backend/channel-management-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-management-native-e2e");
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

function taskOf(
  id: string,
  parentTaskId: string | null,
  ownerAgentId: string | null,
  rootTaskId?: string,
): ChannelTask {
  return {
    id,
    channelId: "channel-1",
    parentTaskId,
    rootTaskId: rootTaskId ?? id,
    ownerAgentId,
    requestMessageId: `request-${id}`,
    instruction: "",
    attachmentDraftIds: [],
    expectedResult: "",
    sourceMessageIds: [],
    dependencies: [],
    resources: [],
    state: "running",
    revision: 1,
    assignmentCount: 0,
    error: null,
  };
}

const ownerCases: Array<{
  name: string;
  task: ChannelTask;
  tasks: ChannelTask[];
  expected: string[];
  nativeExpected: boolean;
}> = [
  {
    name: "single",
    task: taskOf("only", null, "owner-1"),
    tasks: [taskOf("only", null, "owner-1")],
    expected: ["owner-1"],
    nativeExpected: true,
  },
  {
    name: "chain-dedup-order",
    task: taskOf("leaf", "mid", "owner-leaf"),
    tasks: [
      taskOf("root", null, "owner-root"),
      taskOf("mid", "root", "owner-mid"),
      taskOf("leaf", "mid", "owner-leaf"),
      taskOf("other", null, "owner-other"),
    ],
    expected: ["owner-leaf", "owner-mid", "owner-root"],
    nativeExpected: true,
  },
  {
    name: "cycle",
    task: taskOf("a", "b", "owner-a"),
    tasks: [taskOf("a", "b", "owner-a"), taskOf("b", "a", "owner-b")],
    expected: ["owner-a", "owner-b"],
    nativeExpected: true,
  },
  {
    name: "self-parent",
    task: taskOf("a", "a", "owner-a"),
    tasks: [taskOf("a", "a", "owner-a")],
    expected: ["owner-a"],
    nativeExpected: true,
  },
  {
    name: "missing-parent",
    task: taskOf("leaf", "missing", "owner-leaf"),
    tasks: [taskOf("leaf", "missing", "owner-leaf")],
    expected: ["owner-leaf"],
    nativeExpected: true,
  },
  {
    name: "task-not-in-list",
    task: taskOf("leaf", "mid", "owner-leaf"),
    tasks: [taskOf("mid", null, "owner-mid")],
    expected: ["owner-leaf", "owner-mid"],
    nativeExpected: true,
  },
  {
    name: "null-owner-mid-chain",
    task: taskOf("leaf", "mid", null),
    tasks: [taskOf("mid", "root", "owner-mid"), taskOf("root", null, "owner-root")],
    expected: ["owner-mid", "owner-root"],
    nativeExpected: true,
  },
  {
    name: "empty-owner-skipped",
    task: taskOf("leaf", "mid", ""),
    tasks: [taskOf("mid", null, "owner-mid")],
    expected: ["owner-mid"],
    nativeExpected: true,
  },
  {
    name: "duplicate-owner",
    task: taskOf("leaf", "mid", "same-owner"),
    tasks: [taskOf("mid", "root", "same-owner"), taskOf("root", null, "owner-root")],
    expected: ["same-owner", "owner-root"],
    nativeExpected: true,
  },
  {
    name: "duplicate-ids-first-wins",
    task: taskOf("leaf", "p", "owner-leaf"),
    tasks: [taskOf("p", null, "first-owner"), taskOf("p", "x", "second-owner"), taskOf("x", null, "owner-x")],
    expected: ["owner-leaf", "first-owner"],
    nativeExpected: true,
  },
  {
    name: "empty-parent-id",
    task: taskOf("leaf", "", "owner-leaf"),
    tasks: [taskOf("leaf", "", "owner-leaf")],
    expected: ["owner-leaf"],
    nativeExpected: true,
  },
  {
    name: "nonascii-fallback",
    task: taskOf("leaf", "mid", "owner-café"),
    tasks: [taskOf("mid", null, "owner-mid")],
    expected: ["owner-café", "owner-mid"],
    nativeExpected: false,
  },
];

for (const { name, task, tasks, expected } of ownerCases)
  record(`owners:${name}`, same([...channelWorkOwners(task, tasks)], expected), true);

const agentOf = (id: string, name: string): AgentSummary => ({
  id,
  name,
  title: "",
  description: "",
  notifications: false,
  provider: "codex",
  model: "gpt-5.5",
  reasoningEffort: "xhigh",
  threadId: null,
  workspacePath: "",
  preview: "",
  updatedAt: null,
  avatarSeed: id,
  avatarHue: null,
  avatarUrl: null,
});
const channelOf = (): Channel => ({
  id: "channel-1",
  name: "Release",
  title: "",
  instructions: "",
  members: [],
  leadAgentId: null,
  archived: false,
  revision: 1,
  createdAt: "2026-07-31T08:00:00.000Z",
});
const ada = { agentId: "agent-2" };
const lead = { agentId: "agent-1" };
const draftCases = [
  { name: "instructions", tool: "channel_set_instructions", input: { instructions: "Instrucciones con café 😀" } },
  {
    name: "instructions-too-long",
    tool: "channel_set_instructions",
    input: { instructions: "x".repeat(INPUT_LIMITS.agentDescription + 1) },
    error: `Provide instructions of at most ${INPUT_LIMITS.agentDescription} characters.`,
  },
  { name: "add", tool: "channel_add_member", input: ada, members: ["agent-1", "agent-2"] },
  {
    name: "add-existing",
    tool: "channel_add_member",
    input: lead,
    error: "Lead is already a member of this channel.",
  },
  {
    name: "add-without-access",
    tool: "channel_add_member",
    input: ada,
    level: "none" as const,
    error: "The person who asked cannot chat with Ada, so it stays out.",
  },
  { name: "remove", tool: "channel_remove_member", start: ["agent-1", "agent-2"], input: ada, members: ["agent-1"] },
  {
    name: "remove-self",
    tool: "channel_remove_member",
    input: lead,
    error: "You cannot remove yourself. Ask a person to do it.",
  },
];
for (const { name, tool, input, start = ["agent-1"], members = start, level = "manage" as const, error } of draftCases) {
  let answer: unknown;
  try {
    const { draft } = channelDraftChange(
      { ...channelOf(), members: start.map((agentId) => ({ agentId })) },
      tool,
      input,
      "agent-1",
      [agentOf("agent-1", "Lead"), agentOf("agent-2", "Ada")],
      { level: () => level },
      new Set(),
    );
    answer = [draft.members.map(({ agentId }) => agentId), draft.instructions];
  } catch (cause) {
    answer = cause instanceof Error ? cause.message : cause;
  }
  const expected = error ?? [members, "instructions" in input ? input.instructions : ""];
  record(`draft:${name}`, same(answer, expected), true);
}

results.push({
  name: "service-helpers",
  pass:
    channelManagementOps.handoffSenderNative("member", "agent:a42") === "a42" &&
    channelManagementOps.handoffSenderNative("member", "agent:") === null &&
    channelManagementOps.handoffSenderNative("person", "agent:a42") === null &&
    channelManagementOps.handoffTaskIdNative(true, "task-9") === "task-9" &&
    channelManagementOps.handoffTaskIdNative(true, "") === null &&
    channelManagementOps.leadFailureKeyNative("rate_limit") === "error.backend.channelLeadBusy" &&
    channelManagementOps.leadFailureKeyNative("timeout") === "error.backend.channelLeadTimedOut" &&
    channelManagementOps.leadFailureKeyNative("unknown_code") === null &&
    channelManagementOps.routingErrorMatchNative({ isError: true, message: "T", timeoutText: "T", toolUseText: "U" })
      ?.timedOut === true &&
    channelManagementOps.channelNoteEligibleNative({
      hasTurnId: true,
      authorAssistant: true,
      itemCommentary: true,
      narration: true,
    }) === true,
  nativeUsed: true,
});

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
  throw new Error(`${report.failed} channel management case(s) differ. See ${join(outDir, "report.json")}`);
}
