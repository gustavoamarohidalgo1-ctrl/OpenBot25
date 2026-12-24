import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/channel-graph-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}

const passed: string[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  assert.deepStrictEqual(actual, expected, name);
  passed.push(name);
}

interface TaskRow extends DynamicRecord {
  readonly id: string;
}
const task = (id: string, parentTaskId: string | null, state: string, ownerAgentId = "a1"): TaskRow => ({
  id,
  parentTaskId,
  state,
  ownerAgentId,
  dependencies: [],
  revision: 1,
  assignmentCount: 1,
  error: null,
});
const tasks = [
  task("a", null, "running"),
  task("b", "a", "running", "a2"),
  task("c", "b", "completed"),
  task("e", "c", "queued"),
  task("d", null, "running"),
];
const names = (rows: TaskRow[]) => rows.map((row) => row.id);
const transition = (mode: string, rows: TaskRow[], recipientAgentId: string | null = null) =>
  call<{ readonly updated: TaskRow[] }>("channelFlow.taskTransition", {
    mode,
    tasks: rows,
    selectedId: "a",
    recipientAgentId,
    stoppedText: "Stopped.",
  }).updated.map((row) => [row.id, row.state, row.ownerAgentId, row.revision, row.error]);
check("stop-pauses-open-descendants", transition("stop", tasks), [
  ["a", "paused", "a1", 2, "Stopped."],
  ["b", "paused", "a2", 2, "Stopped."],
  ["e", "paused", "a1", 2, "Stopped."],
]);
check(
  "reassign-moves-only-the-selected-task",
  transition("reassign", [task("a", null, "paused"), task("b", "a", "failed", "a2"), task("c", "a", "running")], "a3"),
  [
    ["a", "queued", "a3", 2, null],
    ["b", "queued", "a2", 2, null],
  ],
);
const removed = call<{ readonly tasks: TaskRow[]; readonly removed: TaskRow[] }>("channelLogic.saveTasks", {
  tasks,
  draft: { members: [{ agentId: "a1" }], leadAgentId: "a1" },
  existingLeadAgentId: "a1",
  existingArchived: false,
  leadRequiredText: "Choose a lead.",
  assigneeRemovedText: "Removed.",
});
check("removed-member-pauses-descendants", names(removed.removed), ["b", "e"]);
check(
  "removed-member-task-text",
  removed.tasks.map((row) => [row.id, row.state, row.revision, row.error]),
  [
    ["b", "paused", 2, "Removed."],
    ["e", "paused", 2, "Removed."],
  ],
);

const assignment = (taskId: string, channelId: string, agentId: string, resources: string[] = []) => ({
  taskId,
  channelId,
  agentId,
  resources,
});
const holds = (resources: string[], assignments: DynamicRecord[], queue: DynamicRecord[] = []) =>
  call("channelLogic.resourceHolds", {
    taskId: "own",
    resources,
    assignments,
    tasks: queue,
    queueIds: queue.map((row) => row.id),
    sep: "/",
    page: false,
  });
const holder = (resource: string) => [{ agentId: "a2", resource }];
const heldBy = (resource: string) => [assignment("other", "ch-1", "a2", [resource])];
check("child-folder-conflict", holds(["browser", "workspace:/tmp/a"], heldBy("workspace:/tmp/a/sub")), [
  { agentId: "a2", resource: "workspace:/tmp/a" },
]);
check(
  "parent-folder-conflict",
  holds(["workspace:/tmp/a/sub"], heldBy("workspace:/tmp/a")),
  holder("workspace:/tmp/a/sub"),
);
check("same-prefix-is-not-a-conflict", holds(["workspace:/tmp/a"], heldBy("workspace:/tmp/ab")), []);
check("browser-conflict", holds(["browser"], heldBy("browser")), holder("browser"));
check("host-is-not-reserved", holds(["host"], heldBy("host")), []);
check(
  "earlier-queue-task-holds",
  holds(
    ["browser"],
    [],
    [
      { id: "first", state: "queued", resources: ["browser"] },
      { id: "old", state: "completed", resources: ["browser"] },
      { id: "own", state: "queued", resources: ["browser"] },
      { id: "later", state: "queued", resources: ["browser"] },
    ],
  ),
  [{ taskId: "first", resource: "browser" }, { stale: "old" }],
);

interface Work {
  readonly root?: string;
  readonly dependencies?: readonly string[];
  readonly assignments?: readonly DynamicRecord[];
}
const blocked = ({ root = "running", dependencies = ["done"], assignments = [] }: Work) =>
  call<boolean>("channelLogic.workBlocked", {
    task: { id: "own", channelId: "ch-1", rootTaskId: "root", dependencies },
    tasks: [
      { id: "root", state: root },
      { id: "done", state: "completed" },
      { id: "open", state: "running" },
    ],
    owner: "a1",
    assignments,
    parallelLimit: 2,
    turnLimit: 2,
  });
check("free-task-runs", blocked({}), false);
check("open-dependency-blocks", blocked({ dependencies: ["done", "open"] }), true);
check("absent-dependency-blocks", blocked({ dependencies: ["absent"] }), true);
check("paused-root-blocks", ["paused", "failed", "cancelled"].map((root) => blocked({ root })), [true, true, true]);
check("one-task-per-agent-and-channel", blocked({ assignments: [assignment("x", "ch-1", "a1")] }), true);
check("one-other-channel-is-permitted", blocked({ assignments: [assignment("x", "ch-2", "a1")] }), false);
check(
  "agent-turn-limit",
  blocked({ assignments: [assignment("x", "ch-2", "a1"), assignment("y", "ch-3", "a1")] }),
  true,
);
check(
  "channel-parallel-limit",
  blocked({ assignments: [assignment("x", "ch-1", "a2"), assignment("y", "ch-1", "a3")] }),
  true,
);

const channels = [
  { id: "ch-1", name: "team", title: "Team", instructions: "help", leadAgentId: "a1", members: ["a1", "ghost", "a2"] },
  { id: "ch-old", name: "old", title: "Old", instructions: "", leadAgentId: null, members: [] },
];
const targets = (archivedOnly: boolean) =>
  call("channelLogic.handoffTargets", {
    archivedOnly,
    archivedIds: ["ch-old"],
    channels,
    agentNames: [
      ["a1", "Ada"],
      ["a2", "Ben"],
    ],
  });
check("handoff-targets", targets(false), [
  {
    ...channels[0],
    members: [
      { agentId: "a1", name: "Ada" },
      { agentId: "a2", name: "Ben" },
    ],
  },
]);
check("archived-handoff-targets", targets(true), [channels[1]]);
check(
  "eligible-members",
  call("channelLogic.eligibleMembers", {
    channel: { members: [{ agentId: "a1" }, { agentId: "ghost" }, { agentId: "a2" }] },
    agents: [{ id: "a2" }, { id: "a1" }],
  }),
  ["a1", "a2"],
);
const team = { archived: false, title: "Team", instructions: "help", members: [{ agentId: "a1" }], leadAgentId: "a1" };
const openTask = { id: "t1", revision: 2, ownerAgentId: "a1", state: "running" };
const openAssignment = { id: "as1", agentId: "a1", taskRevision: 2, pendingRevision: 3, state: "running" };
check(
  "routing-state-ignores-other-fields",
  call<string>("channelLogic.routingState", {
    channel: { ...team, updatedAt: "now" },
    tasks: [{ ...openTask, extra: "drop" }],
    assignments: [{ ...openAssignment, extra: 1 }],
  }),
  JSON.stringify({ ...team, tasks: [openTask], assignments: [openAssignment] }),
);
const createdAt = "2026-01-01T00:00:00.000Z";
const message = (author: DynamicRecord, itemType: string | null) =>
  call("channelLogic.channelMessage", {
    id: "msg-9",
    channelId: "ch-1",
    taskId: "task-1",
    author,
    text: "hello",
    createdAt,
    itemType,
  });
const envelope = { id: "msg-9", channelId: "ch-1", taskId: "task-1", sequence: 0, superseded: false };
const content = { id: "msg-9", text: "hello", createdAt, status: "completed" };
const member = { kind: "member", id: "mem-1", name: "Jo" };
check("member-message", message(member, null), {
  ...envelope,
  author: member,
  message: { ...content, author: "user" },
});
check("system-message", message({ kind: "system" }, "note"), {
  ...envelope,
  author: { kind: "system" },
  message: { ...content, author: "system", itemType: "note" },
});

const requester = (
  kind: string,
  id: string,
  rootRequestMessage: object | null = { author: { kind, id, name: "Ana" } },
): unknown =>
  call<unknown>("channelLogic.requester", { task: { id: "task-1", parentTaskId: null }, rootRequestMessage });
check("requester-member", requester("member", "user-1"), { id: "user-1", name: "Ana" });
check("requester-routine-word", requester("member", "routine"), { id: "routine", name: "Ana" });
check("requester-routine", requester("member", "routine:abc"), null);
check("requester-agent-member", requester("member", "agent:xyz"), null);
check("requester-agent", requester("agent", "user-1"), null);
check("requester-coordinator", requester("coordinator", "user-1"), null);
check("requester-no-message", requester("member", "user-1", null), null);

const routingPrompt = (instruction: string) => {
  const reply = call<{ prompt: string; tooLong: boolean }>("channelFlow.service.routingPrompt", {
    routingDescription: "SCHEMA",
    channel: { id: "ch-1", title: "Launch", members: [{ agentId: "a1" }, { agentId: "a2" }] },
    lead: { id: "a1", name: "Ada" },
    agents: [{ id: "a2", name: "Bo", description: "Design" }],
    task: { id: "task-1", instruction },
    summaryText: "",
    reset: 0,
    summaryThroughSequence: 0,
    recentMessages: [],
    channelTasks: [],
    maxPromptCharacters: 120_000,
  });
  const payload: DynamicRecord = JSON.parse(reply.prompt.slice(reply.prompt.indexOf("\n") + 1));
  return { tooLong: reply.tooLong, task: payload.task, schema: reply.prompt.includes("matching this schema: SCHEMA.") };
};
check("routing-short", routingPrompt("hello routing"), {
  tooLong: false,
  task: { id: "task-1", instruction: "hello routing" },
  schema: true,
});
check("routing-truncated", routingPrompt("x".repeat(25_000)), {
  tooLong: false,
  task: { id: "task-1", instruction: `${"x".repeat(20_000)}\n\n[truncated]` },
  schema: true,
});

const report = { ok: true, total: passed.length, passed };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length })}\n`);
