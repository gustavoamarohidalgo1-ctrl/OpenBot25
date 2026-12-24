import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { AGENT_TASK_QUEUED_PREVIEW, type AgentTurnCompletedEvent, isAgentTask } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { ConversationRuntime } from "../src/backend/agent/conversation-runtime";
import { AgentStore } from "../src/backend/agent-store";
import { AgentTasks, MESSAGE_TASK_TOOL, START_TASK_TOOL } from "../src/backend/agent-tasks/agent-tasks";
import { AgentThreadStore } from "../src/backend/agent-threads/agent-thread-store";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-task-dispatch-e2e");
await mkdir(out, { recursive: true });
const root = await mkdtemp(join(out, "state-"));
const state = join(root, "state");
const database = new OpenBotDatabase(state);
const store = new AgentStore(state, join(root, "home"), database);
const mailbox = new MailboxStore(state, store.sharedRoot, database);
const conversation = new ConversationRuntime(
  store,
  () => {},
  () => store.list(),
);
const threads = new AgentThreadStore(database);
const archived: string[] = [];
const reported: Effect.Effect<void>[] = [];
const announced: string[] = [];
const tasks = new AgentTasks({
  store: threads,
  mailbox,
  conversation,
  hooks: {
    agent: (id) => store.get(id),
    defaultTaskLimit: () => 4,
    hold: () => "endpoint-reload",
    queued: () => {},
    turnActive: () => false,
    turnAnswer: () => "Result",
    closeTask: () => Effect.void,
    fork: (work) => reported.push(work),
    emit: (event) => {
      if (event.type === "thread-turn-completed") announced.push(event.turn.turnId);
    },
    archived: (_, items) =>
      Effect.sync(() => {
        archived.push(...items.map((item) => item.taskId));
      }),
  },
});
try {
  await runCauseEffect(store.initialize());
  await runCauseEffect(mailbox.initialize());
  const agent = await runCauseEffect(
    store.createAgent({
      name: "Builder",
      description: "Checks queued tasks",
      avatarSeed: "task-dispatch",
      avatarHue: null,
    }),
  );
  const agentId = agent.id;
  const send = async (callId: string, args: { title: string; brief: string } | { taskId: string; text: string }) => {
    const response = await runCauseEffect(
      tasks.handleTool(
        {
          threadId: agent.threadId ?? "",
          turnId: "main",
          callId,
          namespace: "openbot",
          tool: "brief" in args ? START_TASK_TOOL : MESSAGE_TASK_TOOL,
          arguments: args,
        },
        { agentId, inExecutionThread: false, requesterIds: [] },
      ),
    );
    const first = response?.contentItems[0];
    assert.ok(response && first?.type === "inputText");
    const result = JSON.parse(first.text);
    assert.ok(isDynamicRecord(result));
    return { success: response.success, result };
  };
  const initial = { title: "Build", brief: "a".repeat(AGENT_TASK_QUEUED_PREVIEW + 20) };
  const start = await send("start", initial);
  assert.ok(start.success && typeof start.result.taskId === "string");
  const taskId = start.result.taskId;
  assert.deepEqual(await send("start", initial), start);
  const task = tasks.require(agentId, taskId);
  const read = () => tasks.publicTask(tasks.require(agentId, taskId));
  const queued = read();
  assert.ok(isAgentTask(queued));
  assert.equal(queued.state, "queued");
  assert.equal(queued.hold, "agent-restarting");
  assert.equal(queued.queuedMessages.length, 1);
  assert.equal(queued.queuedMessages[0]?.text.length, AGENT_TASK_QUEUED_PREVIEW);
  const delivery = queued.queuedMessages[0]?.deliveryId;
  assert.ok(delivery);
  await runCauseEffect(mailbox.markStarting(delivery));
  await runCauseEffect(mailbox.markRunning(delivery, "build"));
  const turn = { agentId, threadId: task.threadId, turnId: "build" };
  assert.ok(tasks.event({ type: "turn-started", ...turn }));
  const live = conversation.ensureSnapshot(agentId, task.threadId);
  live.activeTurnId = turn.turnId;
  assert.ok(tasks.event({ type: "turn-progress", ...turn, detail: "Loading" }));
  const running = read();
  assert.equal(running.state, "running");
  assert.equal(running.hold, null);
  assert.equal(running.progress, "Loading");
  live.activeTurnId = null;
  await runCauseEffect(mailbox.markTerminal(delivery, "completed"));
  const finish = (event: Partial<AgentTurnCompletedEvent>) =>
    tasks.event({
      type: "turn-completed",
      ...turn,
      status: "completed",
      origin: "agent",
      ...event,
    });
  assert.ok(finish({ quiet: true }));
  assert.ok(finish({ turnId: "continued", continues: true }));
  assert.deepEqual(announced, []);
  finish({ turnId: "user", origin: "user" });
  tasks.markStopped(taskId, "automatic", false);
  finish({ turnId: "automatic", status: "interrupted" });
  assert.equal(reported.length, 0);
  tasks.markStopped(taskId, "manual", true);
  finish({ turnId: "manual", status: "interrupted" });
  assert.equal(tasks.taskReport(taskId)?.outcome, "stopped");
  assert.deepEqual(announced, ["user", "automatic", "manual"]);
  assert.equal(reported.length, 1);
  const report = reported[0];
  assert.ok(report && tasks.reporting(taskId));
  await runCauseEffect(report);
  assert.ok(!tasks.reporting(taskId));
  assert.ok(mailbox.deliveryForKey("task-report:manual"));
  tasks.close(task);
  assert.equal(read().state, "closed");
  assert.ok(tasks.archivedPage(agentId, null).tasks.some((item) => item.id === taskId));
  const message = { taskId, text: "Resume" };
  assert.ok((await send("again", message)).success);
  assert.ok((await send("again", message)).success);
  assert.equal(read().state, "queued");
  assert.equal(read().queuedMessages.length, 1);
  for (let n = 1; n < 8; n++) assert.ok((await send(`next-${n}`, { title: `Build ${n}`, brief: "Check" })).success);
  assert.equal((await send("overflow", { title: "Overflow", brief: "Check" })).success, false);
  assert.ok((await send("follow", { taskId, text: "Another pass" })).success);
  assert.equal(read().queuedMessages.length, 2);
  const active = tasks.taskReport(taskId)?.stillRunning.length;
  assert.equal(active, 7);
  for (const item of tasks.snapshot(agentId).tasks) {
    for (const queuedMessage of item.queuedMessages) {
      await runCauseEffect(mailbox.markStarting(queuedMessage.deliveryId));
      await runCauseEffect(mailbox.markTerminal(queuedMessage.deliveryId, "completed"));
    }
  }
  for (let n = threads.openTaskIds(agentId).length; n < INPUT_LIMITS.agentTasks - 1; n++)
    tasks.create(agentId, "User task", "user");
  assert.ok((await send("archive", { title: "Archive", brief: "Check" })).success);
  assert.equal(archived.length, 1);
  const snapshot = tasks.snapshot(agentId);
  assert.equal(snapshot.tasks.filter((item) => item.state !== "closed").length, INPUT_LIMITS.agentTasks - 1);
  assert.ok(snapshot.tasks.every(isAgentTask));
  assert.ok(snapshot.tasks.filter((item) => item.origin === "user").every((item) => item.state === "idle"));
  await writeFile(
    join(out, "report.json"),
    `${JSON.stringify(
      {
        passed: true,
        preview: queued.queuedMessages[0]?.text.length,
        hold: queued.hold,
        progress: running.progress,
        announced,
        reports: reported.length,
        otherTasks: active,
        archived: archived.length,
        protectedUserTasks: snapshot.tasks.filter((item) => item.origin === "user").length,
      },
      null,
      2,
    )}\n`,
  );
} finally {
  tasks.dispose();
  conversation.dispose();
  database.close();
  await rm(root, { recursive: true, force: true });
}
