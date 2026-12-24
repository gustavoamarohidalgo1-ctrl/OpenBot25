import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { ChannelImages } from "../src/backend/channel-images";
import { ChannelRequestReturns } from "../src/backend/channel-request-returns";
import { ChannelService } from "../src/backend/channel-service";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { nativeInlineAdapter } from "../src/backend/native-request";

const channelRequestReturnsOps = nativeInlineAdapter("channel-request-returns", "openbot_native_channel_request_returns_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-request-returns-native-e2e");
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

function throws(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

function origin(): string {
  return "Channel: Team (chan-1). This answers your openbot.send_to_channel request.";
}

interface ReturnedCase {
  readonly name: string;
  readonly state: string;
  readonly parentTaskId: string | null;
  readonly expected: boolean;
}

const returnedCases: ReturnedCase[] = [
  { name: "completed-root", state: "completed", parentTaskId: null, expected: true },
  { name: "failed-root", state: "failed", parentTaskId: null, expected: true },
  { name: "cancelled-root", state: "cancelled", parentTaskId: null, expected: true },
  { name: "paused-root", state: "paused", parentTaskId: null, expected: true },
  { name: "queued-root", state: "queued", parentTaskId: null, expected: false },
  { name: "running-root", state: "running", parentTaskId: null, expected: false },
  { name: "completed-child", state: "completed", parentTaskId: "task-p", expected: false },
  { name: "unknown-state", state: "archived", parentTaskId: null, expected: false },
];

for (const entry of returnedCases) {
  const native = channelRequestReturnsOps.channelReturnReturnedNative(entry.state, entry.parentTaskId);
  record(`returned:${entry.name}`, native === entry.expected, native !== undefined);
}

interface MovedCase {
  readonly name: string;
  readonly state: string;
  readonly ownerAgentId: string | null;
  readonly requestTaskId: string | null;
  readonly expected: boolean;
}

const movedCases: MovedCase[] = [
  { name: "cancelled-rerouted", state: "cancelled", ownerAgentId: null, requestTaskId: "task-new", expected: true },
  { name: "cancelled-same-task", state: "cancelled", ownerAgentId: null, requestTaskId: "task-1", expected: false },
  { name: "cancelled-no-request-task", state: "cancelled", ownerAgentId: null, requestTaskId: null, expected: false },
  {
    name: "cancelled-with-owner",
    state: "cancelled",
    ownerAgentId: "agent-a",
    requestTaskId: "task-new",
    expected: false,
  },
  { name: "failed-rerouted", state: "failed", ownerAgentId: null, requestTaskId: "task-new", expected: false },
];

for (const entry of movedCases) {
  const native = channelRequestReturnsOps.channelReturnMovedNative(
    entry.state,
    entry.ownerAgentId,
    entry.requestTaskId,
    "task-1",
  );
  record(`moved:${entry.name}`, native === entry.expected, native !== undefined);
}

record(
  "key:basic",
  channelRequestReturnsOps.channelReturnKeyNative("task-1", 3, "completed") ===
    "channel-request-result:task-1:3:completed",
  true,
);
record(
  "key:zero-revision",
  channelRequestReturnsOps.channelReturnKeyNative("task-9", 0, "paused") === "channel-request-result:task-9:0:paused",
  true,
);
record(
  "key:fractional-refused",
  throws(() => channelRequestReturnsOps.channelReturnKeyNative("task-1", 1.5, "completed")),
  true,
);

interface TextCase {
  readonly name: string;
  readonly state: string;
  readonly answerText: string | null;
  readonly errorText: string | null;
  readonly expected: string;
}

const textCases: TextCase[] = [
  {
    name: "completed-with-answer",
    state: "completed",
    answerText: "  Done: the report is ready.  ",
    errorText: null,
    expected: `${origin()}\nDone: the report is ready.`,
  },
  {
    name: "completed-blank-answer",
    state: "completed",
    answerText: "   ",
    errorText: null,
    expected: `${origin()}\nThe member finished without a written result.`,
  },
  {
    name: "completed-no-answer",
    state: "completed",
    answerText: null,
    errorText: null,
    expected: `${origin()}\nThe member finished without a written result.`,
  },
  {
    name: "paused-with-reason",
    state: "paused",
    answerText: null,
    errorText: "  stopped by a person  ",
    expected: `${origin()}\nStatus: paused\nResult: OpenBot note, not written by this member: the channel task stopped before it finished. stopped by a person\nNext: Do not send the request again. A person can continue the task in the channel, and its result then comes back here.`,
  },
  {
    name: "paused-no-reason",
    state: "paused",
    answerText: null,
    errorText: null,
    expected: `${origin()}\nStatus: paused\nResult: OpenBot note, not written by this member: the channel task stopped before it finished.\nNext: Do not send the request again. A person can continue the task in the channel, and its result then comes back here.`,
  },
  {
    name: "failed-with-reason",
    state: "failed",
    answerText: null,
    errorText: "provider down",
    expected: `${origin()}\nStatus: blocked\nResult: OpenBot note, not written by this member: the channel task failed before it finished. provider down\nUnblock: Read the channel, then send the request again if you still need the result.`,
  },
  {
    name: "cancelled-with-reason",
    state: "cancelled",
    answerText: null,
    errorText: "user stopped it",
    expected: `${origin()}\nStatus: blocked\nResult: OpenBot note, not written by this member: the channel task was cancelled before it finished. user stopped it\nUnblock: Read the channel, then send the request again if you still need the result.`,
  },
  {
    name: "unknown-state-cancelled-branch",
    state: "waiting",
    answerText: null,
    errorText: null,
    expected: `${origin()}\nStatus: blocked\nResult: OpenBot note, not written by this member: the channel task was cancelled before it finished.\nUnblock: Read the channel, then send the request again if you still need the result.`,
  },
];

for (const entry of textCases) {
  const native = channelRequestReturnsOps.channelReturnTextNative({
    state: entry.state,
    channelId: "chan-1",
    channelName: "Team",
    answerText: entry.answerText,
    errorText: entry.errorText,
  });
  record(`text:${entry.name}`, native === entry.expected, native !== undefined);
}

{
  const longAnswer = "a".repeat(90_001);
  const native = channelRequestReturnsOps.channelReturnTextNative({
    state: "completed",
    channelId: "chan-1",
    channelName: "Team",
    answerText: longAnswer,
    errorText: null,
  });
  record("text:answer-sliced-at-limit", native === `${origin()}\n${"a".repeat(90_000)}`, native !== undefined);
  const longReason = "b".repeat(2_001);
  const failedText = channelRequestReturnsOps.channelReturnTextNative({
    state: "failed",
    channelId: "chan-1",
    channelName: "Team",
    answerText: null,
    errorText: longReason,
  });
  record(
    "text:reason-sliced-at-limit",
    failedText ===
      `${origin()}\nStatus: blocked\nResult: OpenBot note, not written by this member: the channel task failed before it finished. ${"b".repeat(2_000)}\nUnblock: Read the channel, then send the request again if you still need the result.`,
    failedText !== undefined,
  );
}

record(
  "text-spanish",
  channelRequestReturnsOps.channelReturnTextNative({
    state: "completed",
    channelId: "chan-1",
    channelName: "Team",
    answerText: "\u00a0El informe está “listo” 😀\u00a0",
    errorText: null,
  }) === `${origin()}\nEl informe está “listo” 😀`,
  true,
);

function makeAgent(id: string, name: string): AgentSummary {
  return {
    id,
    name,
    title: "",
    description: "",
    notifications: false,
    provider: "codex",
    model: "gpt-5.5",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/workspace",
    preview: "",
    updatedAt: null,
    avatarSeed: id,
    avatarHue: null,
    avatarUrl: null,
  };
}

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-channel-request-returns-"));
  const database = new OpenBotDatabase(directory);
  const mailbox = new MailboxStore(directory, join(directory, "shared"), database);
  const lead = makeAgent("agent-lead", "Lead");
  const writer = makeAgent("agent-writer", "Writer");
  const agents = [lead, writer];
  await Effect.runPromise(database.initialize());
  const service = new ChannelService(database, mailbox, new ChannelImages(join(directory, "channel-images")), {
    agents: () => agents,
    generate: () => Effect.die(new Error("No routing runs in this test.")),
    schedule: () => {},
    interrupt: () => Effect.void,
    busy: () => false,
    changed: () => {},
    error: (error) => {
      throw error;
    },
  });
  const returns = new ChannelRequestReturns(service, mailbox, {
    agentExists: (agentId) => agents.some((item) => item.id === agentId),
    taskOpen: () => false,
    delivered: () => Effect.void,
    error: (error) => {
      throw error;
    },
  });
  const channelId = randomUUID();
  await runCauseEffect(
    service.command(
      {
        type: "save",
        operationId: randomUUID(),
        channelId,
        draft: {
          name: "Team",
          title: "Return parity",
          instructions: "",
          members: agents.map((item) => ({ agentId: item.id })),
          leadAgentId: lead.id,
        },
      },
      { id: "member-e2e", name: "Owner" },
    ),
  );
  returns.restore();
  await runCauseEffect(
    service.handoff({
      operationId: randomUUID(),
      channelId,
      senderAgentId: lead.id,
      text: "E2E return request",
      recipientAgentIds: [writer.id],
      sourcePaths: [],
    }),
  );
  const task = service.store
    .tasks(channelId)
    .find((item) => item.parentTaskId === null && item.instruction === "E2E return request");
  const awaited = task ? returns.awaitsResult(lead.id, null) : false;
  if (task) {
    service.store.update(service.store.get(channelId), {
      tasks: [{ ...task, ownerAgentId: writer.id, state: "completed", revision: task.revision + 1, error: null }],
    });
  }
  await Effect.runPromise(returns.reconcile(channelId));
  await Effect.runPromise(returns.reconcile(channelId));
  const deliveries = mailbox
    .listQueue(lead.id)
    .deliveries.filter((delivery) => delivery.text.includes("This answers your openbot.send_to_channel request."));
  record(
    "wired:reconcile-sends-once",
    Boolean(task) &&
      awaited &&
      deliveries.length === 1 &&
      deliveries[0]?.text.includes("finished without a written result") === true,
    true,
  );
  database.close();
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
  throw new Error(`${report.failed} channel request returns case(s) differ. See ${join(outDir, "report.json")}`);
}
