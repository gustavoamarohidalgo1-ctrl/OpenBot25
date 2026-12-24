import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { setImmediate } from "node:timers/promises";
import type { AgentSummary, ChannelTask } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { ChannelImages } from "../src/backend/channel-images";
import { ChannelService } from "../src/backend/channel-service";
import type { ChannelAssignment } from "../src/backend/channel-store";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = resolve(import.meta.dirname, "../.openbot-build/channel-scheduling-e2e");
await mkdir(out, { recursive: true });
const directory = await mkdtemp(join(out, "session-"));
const database = new OpenBotDatabase(directory);
const agents = ["lead", "first", "second", "free"].map(
  (id): AgentSummary => ({
    id,
    name: id,
    title: "",
    description: "",
    notifications: false,
    provider: "codex",
    model: "gpt-5.5",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: directory,
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
  }),
);
const task = (channelId: string, id: string, ownerAgentId: string, resources: string[]): ChannelTask => ({
  id,
  channelId,
  parentTaskId: null,
  rootTaskId: id,
  ownerAgentId,
  requestMessageId: `request-${id}`,
  instruction: `Prepare ${id}`,
  attachmentDraftIds: [],
  expectedResult: "",
  sourceMessageIds: [],
  dependencies: [],
  resources,
  state: "queued",
  revision: 1,
  assignmentCount: 0,
  error: null,
});
const changed = new Set<string>();
const scheduled: string[] = [];
let limit = 1;
let service: ChannelService | undefined;
const report: { passed: boolean; stages: string[] } = { passed: false, stages: [] };

try {
  await Effect.runPromise(database.initialize());
  const channels = new ChannelService(
    database,
    new MailboxStore(directory, join(directory, "shared"), database),
    new ChannelImages(join(directory, "channel-images")),
    {
      agents: () => agents,
      generate: () => Effect.die(new Error("Unexpected channel routing.")),
      busy: () => false,
      schedule: (id) => scheduled.push(id),
      channelTurnLimit: () => limit,
      changed: (id) => changed.add(id),
      interrupt: () => Effect.void,
      error: (error) => {
        throw error;
      },
    },
  );
  service = channels;
  const { store } = channels;
  const create = (name: string, tasks: ChannelTask[], assignments: ChannelAssignment[] = []) =>
    store.update(
      store.create(name, {
        name,
        title: "",
        instructions: "",
        members: agents.map(({ id }) => ({ agentId: id })),
        leadAgentId: "lead",
      }),
      { tasks, assignments },
    );
  const folder = join(directory, "équipe");
  const workspace = (path: string) => `workspace:${path}`;
  const running: ChannelTask = {
    ...task("source", "running", "lead", [workspace(folder), "browser"]),
    state: "running",
  };
  const assignment: ChannelAssignment = {
    id: "active",
    channelId: "source",
    taskId: running.id,
    agentId: "lead",
    taskRevision: 1,
    requestMessageId: running.requestMessageId,
    resources: running.resources,
    deliveryId: null,
    turnId: null,
    state: "running",
    throughSequence: 0,
    summaryVersion: 0,
    awaitedTaskIds: [],
    pendingRevision: null,
    pendingOutcome: null,
  };
  create("source", [running], [assignment]);
  const first = task("queue", "older", "first", [workspace(folder)]);
  const second = task("queue", "newer", "second", [workspace(join(folder, "子"))]);
  const free = task("queue", "independent", "free", [workspace(`${folder}-other`)]);
  create("queue", [first, second, free]);
  create("agent", [task("agent", "other", "lead", [])]);
  create("separate", [task("separate", "separate-task", "second", [workspace(`${folder}-other`)])]);
  const publish = () => runCauseEffect(channels.setFolders("source", [folder]));
  await publish();
  assert.deepEqual([...changed].sort(), ["agent", "queue", "source"]);
  const folderWait = { taskId: "newer", agentId: "second", reason: "resource", resource: "folder", folderName: "子" };
  assert.deepEqual(channels.page("queue").waits, [
    {
      taskId: "older",
      agentId: "first",
      reason: "resource",
      resource: "folder",
      folderName: "équipe",
      holderAgentId: "lead",
    },
    { ...folderWait, holderAgentId: "lead" },
  ]);
  assert.deepEqual(channels.page("agent").waits, [
    { taskId: "other", agentId: "lead", reason: "agent-busy", channelId: "source", channelName: "source" },
  ]);
  limit = 2;
  assert.deepEqual(channels.taskWaits("agent", [task("agent", "browser", "lead", ["browser"])]), [
    { taskId: "browser", agentId: "lead", reason: "resource", resource: "browser" },
  ]);
  limit = 1;
  report.stages.push("folder and browser holds", "distinct channel limits", "affected channels");

  const pump = async (agentId: string, channelId = "queue") => {
    await runCauseEffect(channels.wake(channelId));
    const until = Date.now() + 5_000;
    while (!scheduled.includes(agentId)) {
      if (Date.now() > until) throw new Error(`No delivery for ${agentId}.`);
      await setImmediate();
    }
  };
  await pump("free");
  assert.deepEqual(scheduled, ["free"]);
  store.update(store.get("source"), {
    tasks: [{ ...running, state: "completed" }],
    assignments: [{ ...assignment, state: "completed" }],
  });
  changed.clear();
  await publish();
  assert.deepEqual([...changed].sort(), ["agent", "queue", "source"]);
  assert.deepEqual(channels.page("queue").waits, [{ ...folderWait, holderAgentId: "first" }]);
  report.stages.push("independent delivery", "released resources", "FIFO after release");
  await pump("first");
  assert.deepEqual(scheduled, ["free", "first"]);
  assert.deepEqual(channels.page("queue").waits, [
    { taskId: "newer", agentId: "second", reason: "channel-full", workingAgentIds: ["free", "first"] },
  ]);
  report.stages.push("parallel limit");
  const blocked = { ...task("dependencies", "blocked", "lead", []), dependencies: ["ordinary"] };
  const ready = { ...task("dependencies", "ready", "second", []), dependencies: ["done", "reply"] };
  const ordinary: ChannelTask = {
    ...task("dependencies", "ordinary", "first", []),
    parentTaskId: blocked.id,
    rootTaskId: blocked.id,
    state: "failed",
  };
  const done: ChannelTask = {
    ...task("dependencies", "done", "first", []),
    parentTaskId: ready.id,
    rootTaskId: ready.id,
    state: "completed",
  };
  const reply: ChannelTask = {
    ...task("dependencies", "reply", "free", []),
    parentTaskId: ready.id,
    rootTaskId: ready.id,
    state: "failed",
    requestMessageId: "channel-reply-synthetic",
    sourceMessageIds: ["channel-reply-synthetic"],
  };
  create("dependencies", [blocked, ready, ordinary, done, reply]);
  const assigned = () =>
    store.assignments("dependencies").map(({ taskId, awaitedTaskIds }) => ({ taskId, awaitedTaskIds }));
  await pump("second", "dependencies");
  assert.deepEqual(assigned(), [{ taskId: ready.id, awaitedTaskIds: ready.dependencies }]);
  assert.equal(store.task("dependencies", blocked.id)?.state, "queued");
  report.stages.push("completed child and failed reply release the parent", "failed ordinary child holds the parent");
  store.update(store.get("dependencies"), { tasks: [{ ...ordinary, state: "completed" }] });
  await pump("lead", "dependencies");
  assert.deepEqual(assigned(), [
    { taskId: ready.id, awaitedTaskIds: ready.dependencies },
    { taskId: blocked.id, awaitedTaskIds: blocked.dependencies },
  ]);
  report.stages.push("completed retry releases the parent");
  report.passed = true;
} finally {
  if (service) await Effect.runPromise(service.stop());
  database.close();
  await rm(directory, { recursive: true, force: true });
  await writeFile(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
}
