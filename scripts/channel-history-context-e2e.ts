import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AgentSummary, Channel, ChannelMessage, ChannelTask } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { ChannelHistory } from "../src/backend/channel-history";
import {
  conversationRows,
  operations,
  summaryBatch,
  taskGroup,
  taskSources,
} from "../src/backend/channel-history-native";
import { channelMemoryStore } from "../src/backend/channel-memory-store";
import { CHANNEL_REPLY_ID_PREFIX } from "../src/backend/channel-replies";
import { ChannelStore } from "../src/backend/channel-store";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = resolve(import.meta.dirname, "../.openbot-build/channel-history-context-e2e");
const at = "2026-12-01T00:00:00.000Z";
const agent: AgentSummary = {
  id: "writer",
  name: "Writer",
  title: "",
  description: "",
  notifications: false,
  provider: "codex",
  model: "gpt-5.5",
  reasoningEffort: "xhigh",
  threadId: null,
  workspacePath: out,
  preview: "",
  updatedAt: null,
  avatarSeed: "writer",
  avatarHue: null,
  avatarUrl: null,
};
const channel: Channel = {
  id: "history",
  name: "History",
  title: "",
  instructions: "",
  members: [{ agentId: agent.id }, { agentId: "peer" }],
  leadAgentId: agent.id,
  archived: false,
  revision: 1,
  createdAt: at,
};

const render = (messages: ChannelMessage[]): string => operations.renderChannelMessagesNative(messages);

function task(id: string, overrides: Partial<ChannelTask> = {}): ChannelTask {
  return {
    id,
    channelId: channel.id,
    parentTaskId: null,
    rootTaskId: id,
    ownerAgentId: agent.id,
    requestMessageId: "request",
    instruction: "Check the dates.",
    attachmentDraftIds: [],
    expectedResult: "A date",
    sourceMessageIds: ["request"],
    dependencies: [],
    resources: [],
    state: "running",
    revision: 1,
    assignmentCount: 1,
    error: null,
    ...overrides,
  };
}

function message(sequence: number, id: string, taskId: string | null, authorId = "peer"): ChannelMessage {
  return {
    id,
    channelId: channel.id,
    sequence,
    author: { kind: authorId === "reader" ? "member" : "agent", id: authorId, name: authorId },
    taskId,
    superseded: false,
    message: {
      id,
      author: authorId === "reader" ? "user" : "assistant",
      text: `café 🌎 ${id}`,
      createdAt: at,
      status: "completed",
    },
  };
}

const current = task("current", { sourceMessageIds: ["request", "hidden"], dependencies: ["dependency"] });
const sibling = task("parallel", { ownerAgentId: "peer" });
const paused = task("paused", { sourceMessageIds: [], state: "paused" });
const child = task("child", { rootTaskId: paused.id, parentTaskId: paused.id });
const dependency = task("dependency", { state: "completed", sourceMessageIds: [] });
const tasks = [
  current,
  sibling,
  child,
  dependency,
  paused,
  task("unrelated", { sourceMessageIds: [], state: "cancelled" }),
];
const earlier = message(1, "earlier", sibling.id);
earlier.superseded = true;
const request = message(2, "request", current.id, "reader");
request.message.replyToMessageId = earlier.id;
const hidden = message(3, "hidden", sibling.id);
const own = message(4, "own", null, agent.id);
const other = message(5, "other", child.id);
const streaming = message(6, "streaming", null);
streaming.message.status = "streaming";
const rows = [earlier, request, hidden, own, other, streaming];

function selectionCases() {
  assert.deepEqual(taskGroup(current, tasks), { siblings: [sibling], dependencies: [dependency] });
  assert.deepEqual(taskGroup(child, tasks)?.siblings, []);
  const recent = [request, own, other, streaming];

  const length = render(recent).length;
  assert.deepEqual(summaryBatch(recent, length, length * 2), { needed: false, messages: [], oversized: false });
  assert.equal(summaryBatch(recent, length - 1, length * 2).needed, true);
  assert.deepEqual(summaryBatch(recent, 1, 4), { needed: true, messages: [request], oversized: true });
  assert.deepEqual(summaryBatch([streaming, request], 1, 4), { needed: true, messages: [], oversized: false });
  assert.deepEqual(summaryBatch([request, streaming, other], 1, length * 2).messages, [request]);
  assert.deepEqual(summaryBatch([other], 1, 4), { needed: false, messages: [], oversized: false });
  const missingOrigin = task("follow-up", { sourceMessageIds: ["unavailable"] });
  assert.deepEqual(taskSources(missingOrigin, [request, earlier]), {
    request,
    origin: request,
    sourceMessages: [earlier, request],
  });
  const closed = message(9, "closed", null);
  closed.message.turnId = "answered";
  const progress = message(8, "progress", null);
  progress.message.itemType = "commentary";
  progress.message.turnId = closed.message.turnId;
  const pending = message(10, "checking", null);
  pending.message.itemType = "commentary";
  pending.message.turnId = "pendiente-🌎";
  const repeated = { ...pending, id: "also-checking", sequence: 11 };
  assert.deepEqual(conversationRows([repeated, closed, progress, pending, request], 2, [], CHANNEL_REPLY_ID_PREFIX), {
    visible: [closed, pending, repeated],
    turns: [pending.message.turnId],
  });
}

async function historyCases(database: OpenBotDatabase) {
  const db = database.connection;
  const addChannel = db.prepare("INSERT INTO projection_channels (channel_id, channel_json) VALUES (?, ?)");
  const addMessage = db.prepare(
    "INSERT INTO projection_channel_messages (channel_id, message_id, sequence, message_json) VALUES (?, ?, ?, ?)",
  );
  const addTask = db.prepare("INSERT INTO projection_channel_tasks (task_id, channel_id, task_json) VALUES (?, ?, ?)");
  const insert = (row: ChannelMessage) => addMessage.run(row.channelId, row.id, row.sequence, JSON.stringify(row));
  addChannel.run(channel.id, JSON.stringify(channel));
  for (const item of tasks) addTask.run(item.id, channel.id, JSON.stringify(item));
  for (const row of rows) insert(row);
  const store = new ChannelStore(database);
  const prompts: string[] = [];
  const history = new ChannelHistory(
    store,
    (_lead, prompt) => {
      prompts.push(prompt);
      return Effect.succeed("Summary of the earlier message.");
    },
    channelMemoryStore(database),
  );
  const before = await runCauseEffect(history.prepare(current, agent, undefined, null, []));
  assert.equal(before.throughSequence, 2);
  assert.equal(before.delta, null);
  const quoted = { ...earlier, superseded: false };
  assert.ok(before.text.includes(render([quoted, request, own, other, streaming])));
  assert.ok(!before.text.includes(hidden.message.text));
  assert.ok(before.text.includes('"dependencyTasks":[{"id":"dependency"'));
  assert.ok(before.text.includes('"stoppedTasks":[{"id":"paused"'));
  assert.ok(!before.text.includes("unrelated"));
  const update = await runCauseEffect(history.prepare(current, agent, undefined, before, []));
  assert.equal(update.text, before.text);
  assert.ok(update.delta);
  assert.ok(update.delta.includes(render([quoted, request])));
  assert.ok(update.delta.includes(render([other, streaming])));
  assert.ok(!update.delta.includes(own.message.text));
  assert.ok(!update.delta.includes(hidden.message.text));
  const answer = message(7, "answer", current.id, agent.id);
  insert(answer);
  const after = await runCauseEffect(history.prepare(current, agent, undefined, before, []));
  assert.equal(after.throughSequence, 5);
  assert.ok(after.delta?.includes(render([hidden, other, streaming])));
  assert.ok(!after.delta?.includes(answer.message.text));
  assert.equal(prompts.length, 0);
  const reply = message(8, "channel-reply-previous", null);
  reply.message.turnId = "previous-turn";
  const resolved = message(9, "resolved-commentary", null);
  resolved.message.itemType = "commentary";
  resolved.message.turnId = reply.message.turnId;
  const pending = message(10, "pending-commentary", null);
  pending.message.itemType = "commentary";
  pending.message.turnId = "open-turn";
  const unrelated = message(11, "unrelated-answer", null);
  unrelated.message.turnId = "other-turn";
  unrelated.message.text = "I mentioned open-turn in a different reply.";
  for (const row of [reply, resolved, pending, unrelated]) insert(row);
  store.saveSummary(channel.id, { throughSequence: 8, version: 1, text: "Previous replies." });
  const resumed = await runCauseEffect(history.prepare(current, agent, undefined, null, []));
  assert.equal(resumed.throughSequence, 11);
  assert.ok(!resumed.text.includes(resolved.message.text));
  assert.ok(resumed.text.includes(pending.message.text));
  assert.ok(resumed.text.includes(unrelated.message.text));
  const halfEmoji = message(12, "half-emoji", null);
  halfEmoji.message.text = "ñ \ud83d";
  insert(halfEmoji);
  const halfTask = task("half-task", { instruction: "Check é \ud83d" });
  addTask.run(halfTask.id, channel.id, JSON.stringify(halfTask));
  const storedTask = store.task(channel.id, halfTask.id);
  assert.ok(storedTask);
  const repaired = await runCauseEffect(history.prepare(storedTask, agent, undefined, null, []));
  assert.ok(repaired.text.includes("ñ \ufffd"));
  assert.ok(repaired.text.includes("Check é \ufffd"));
  const summaryId = "summary";
  addChannel.run(summaryId, JSON.stringify({ ...channel, id: summaryId }));
  const first = { ...message(1, "old", null), channelId: summaryId };
  first.message.text = "x".repeat(23_000);
  const next = { ...message(2, "last", null), channelId: summaryId };
  insert(first);
  insert(next);
  assert.equal(history.needsSummary(summaryId, 90_000), true);
  await runCauseEffect(history.summarizeAhead(summaryId, agent, []));
  assert.equal(prompts.length, 1);
  assert.ok(prompts[0]?.endsWith(render([first])));
  assert.deepEqual(store.summary(summaryId), {
    version: 1,
    throughSequence: 1,
    text: "Summary of the earlier message.",
  });
  assert.equal(history.needsSummary(summaryId, 90_000), false);
  return {
    before: before.throughSequence,
    after: after.throughSequence,
    resumed: resumed.throughSequence,
    summaryThrough: store.summary(summaryId).throughSequence,
  };
}

await mkdir(out, { recursive: true });
const root = await mkdtemp(join(out, "fixture-"));
const database = new OpenBotDatabase(root);
try {
  selectionCases();
  await runCauseEffect(database.initialize());
  const result = await historyCases(database);
  await writeFile(join(out, "report.json"), `${JSON.stringify({ passed: true, ...result }, null, 2)}\n`);
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}
