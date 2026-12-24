import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ChannelMessage, ChannelTask, ConversationMessage } from "@openbot/contracts/ipc";
import {
  channelReplySender,
  isReplyTask,
} from "../src/backend/channel-replies";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const channelRepliesOps = nativeInlineAdapter("channel-replies", "openbot_native_channel_replies_v1").required;

interface ChannelReplyTaskSummary {
  readonly id: string;
  readonly parentTaskId: string | null;
  readonly requestMessageId: string;
  readonly rootTaskId: string;
  readonly firstSourceMessageId: string | null;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-replies-native-e2e");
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

function makeTask(overrides: Partial<ChannelTask>): ChannelTask {
  return {
    id: "task-1",
    channelId: "chan-1",
    parentTaskId: null,
    rootTaskId: "root-task",
    ownerAgentId: null,
    requestMessageId: "req-1",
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
    ...overrides,
  };
}

function makeMessage(
  kind: ChannelMessage["author"]["kind"],
  authorId: string,
  authorName: string,
  status: ConversationMessage["status"],
): ChannelMessage {
  return {
    id: "msg-1",
    channelId: "chan-1",
    sequence: 1,
    author: { kind, id: authorId, name: authorName },
    taskId: null,
    superseded: false,
    message: {
      id: "msg-1",
      author: kind === "agent" ? "agent" : "user",
      text: "hello",
      createdAt: "2026-01-01T00:00:00.000Z",
      status,
    },
  };
}

interface ReplyTaskCase {
  readonly name: string;
  readonly parentTaskId: string | null;
  readonly requestMessageId: string;
  readonly firstSource: string | null;
  readonly expected: boolean;
}

const replyTaskCases: ReplyTaskCase[] = [
  {
    name: "match",
    parentTaskId: "task-p",
    requestMessageId: "channel-reply-abc",
    firstSource: "channel-reply-abc",
    expected: true,
  },
  {
    name: "parent-null",
    parentTaskId: null,
    requestMessageId: "channel-reply-abc",
    firstSource: "channel-reply-abc",
    expected: false,
  },
  { name: "prefix-mismatch", parentTaskId: "task-p", requestMessageId: "req-1", firstSource: "req-1", expected: false },
  {
    name: "source-mismatch",
    parentTaskId: "task-p",
    requestMessageId: "channel-reply-abc",
    firstSource: "other-id",
    expected: false,
  },
  {
    name: "empty-sources",
    parentTaskId: "task-p",
    requestMessageId: "channel-reply-abc",
    firstSource: null,
    expected: false,
  },
  {
    name: "prefix-only",
    parentTaskId: "task-p",
    requestMessageId: "channel-reply-",
    firstSource: "channel-reply-",
    expected: true,
  },
];

for (const entry of replyTaskCases) {
  const native = channelRepliesOps.channelReplyIsReplyNative(
    entry.parentTaskId,
    entry.requestMessageId,
    entry.firstSource,
  );
  record(`replytask:${entry.name}`, native === entry.expected, native !== undefined);
  const wired = isReplyTask(
    makeTask({
      parentTaskId: entry.parentTaskId,
      requestMessageId: entry.requestMessageId,
      sourceMessageIds: entry.firstSource === null ? [] : [entry.firstSource],
    }),
  );
  record(`replytask-wired:${entry.name}`, wired === entry.expected, native !== undefined);
}

type ExpectedDecision =
  | { readonly accepted: true; readonly text: string }
  | { readonly accepted: false; readonly reason: string };

const suffix = " Do not mention this refusal.";
const argsReason = `A reply needs messageId, the id of another member's message in this channel, and text of at most 2000 characters.${suffix}`;

interface CheckCase {
  readonly name: string;
  readonly text: string | null;
  readonly messageId: string | null;
  readonly resultPosted: boolean;
  readonly rootState: ChannelTask["state"];
  readonly targetKind: "valid" | "null" | "streaming" | "member" | "self";
  readonly available: boolean;
  readonly tasks: readonly ChannelReplyTaskSummary[];
  readonly expected: ExpectedDecision;
}

const rootSummary: ChannelReplyTaskSummary = {
  id: "root-task",
  parentTaskId: null,
  requestMessageId: "req-1",
  rootTaskId: "root-task",
  firstSourceMessageId: "req-1",
};

function replySummary(id: string, rootTaskId: string, firstSource: string | null): ChannelReplyTaskSummary {
  return { id, parentTaskId: "task-p", requestMessageId: id, rootTaskId, firstSourceMessageId: firstSource };
}

const baseTasks: readonly ChannelReplyTaskSummary[] = [rootSummary];
const oneReplyTasks: readonly ChannelReplyTaskSummary[] = [
  rootSummary,
  replySummary("reply-1", "root-task", "channel-reply-x"),
];
const limitTasks: readonly ChannelReplyTaskSummary[] = [
  rootSummary,
  replySummary("reply-1", "root-task", "channel-reply-x"),
  replySummary("reply-2", "root-task", "channel-reply-y"),
  {
    id: "root-x",
    parentTaskId: null,
    requestMessageId: "other-req",
    rootTaskId: "root-x",
    firstSourceMessageId: "other-req",
  },
  replySummary("reply-other-root", "root-x", "channel-reply-z"),
  replySummary("reply-plain-source", "root-task", "plain-id"),
];

const checkCases: CheckCase[] = [
  {
    name: "missing-message-id",
    text: "agreed",
    messageId: null,
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: argsReason },
  },
  {
    name: "missing-text",
    text: null,
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: argsReason },
  },
  {
    name: "empty-text",
    text: "  \t ",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: argsReason },
  },
  {
    name: "text-too-long",
    text: "a".repeat(2001),
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: argsReason },
  },
  {
    name: "result-posted",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: true,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: `You published your result. Do not reply after it.${suffix}` },
  },
  {
    name: "target-null",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "null",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: `The message is not in this channel, or it is still streaming.${suffix}` },
  },
  {
    name: "target-streaming",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "streaming",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: `The message is not in this channel, or it is still streaming.${suffix}` },
  },
  {
    name: "author-is-member",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "member",
    available: true,
    tasks: baseTasks,
    expected: {
      accepted: false,
      reason: `Reply only to a message of another channel member. Answer a person in your own reply.${suffix}`,
    },
  },
  {
    name: "author-is-self",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "self",
    available: true,
    tasks: baseTasks,
    expected: {
      accepted: false,
      reason: `Reply only to a message of another channel member. Answer a person in your own reply.${suffix}`,
    },
  },
  {
    name: "author-unavailable",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: false,
    tasks: baseTasks,
    expected: { accepted: false, reason: `Bea takes no work now. Do your task without it.${suffix}` },
  },
  {
    name: "reply-limit",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: limitTasks,
    expected: {
      accepted: false,
      reason: `This request has its 2 member replies. Do not reply again: decide with what you have and finish your task.${suffix}`,
    },
  },
  {
    name: "precedence-args-over-result-posted",
    text: null,
    messageId: null,
    resultPosted: true,
    rootState: "completed",
    targetKind: "null",
    available: true,
    tasks: baseTasks,
    expected: { accepted: false, reason: argsReason },
  },
  {
    name: "precedence-unavailable-over-limit",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: false,
    tasks: limitTasks,
    expected: { accepted: false, reason: `Bea takes no work now. Do your task without it.${suffix}` },
  },
  {
    name: "accepted-trimmed",
    text: "  agreed, with one change  ",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: true, text: "agreed, with one change" },
  },
  {
    name: "accepted-exact-2000",
    text: "a".repeat(2000),
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: baseTasks,
    expected: { accepted: true, text: "a".repeat(2000) },
  },
  {
    name: "accepted-one-existing-reply",
    text: "agreed",
    messageId: "msg-1",
    resultPosted: false,
    rootState: "running",
    targetKind: "valid",
    available: true,
    tasks: oneReplyTasks,
    expected: { accepted: true, text: "agreed" },
  },
];

function targetFor(kind: CheckCase["targetKind"]): ChannelMessage | null {
  if (kind === "null") return null;
  if (kind === "streaming") return makeMessage("agent", "agent-b", "Bea", "streaming");
  if (kind === "member") return makeMessage("member", "agent-b", "Bea", "completed");
  if (kind === "self") return makeMessage("agent", "agent-a", "Ana", "completed");
  return makeMessage("agent", "agent-b", "Bea", "completed");
}

type ReplyDecision =
  | { accepted: false; reason: string }
  | { accepted: true; plan: { tasks: ChannelTask[] }; instruction: string };

function replyPlan(entry: Pick<CheckCase, "messageId" | "resultPosted" | "rootState" | "targetKind" | "available" | "tasks">, text: string | null, sender = { id: "agent-a", name: "Ana" }) {
  const root = makeTask({ id: "root-task", requestMessageId: "req-1", state: entry.rootState });
  const decision: ReplyDecision = JSON.parse(
    JSON.stringify(
      bridgeValue({
        op: "channelLogic.replyPlan",
        ...JSON.parse(
          JSON.stringify({
            args: { text, messageId: entry.messageId },
            agentId: sender.id,
            channelId: "chan-1",
            task: root,
            tasks: entry.tasks.map((task) =>
              makeTask({
                id: task.id,
                parentTaskId: task.parentTaskId,
                requestMessageId: task.requestMessageId,
                rootTaskId: task.rootTaskId,
                sourceMessageIds: task.firstSourceMessageId === null ? [] : [task.firstSourceMessageId],
              }),
            ),
            root,
            target: targetFor(entry.targetKind),
            resultPosted: entry.resultPosted,
            eligible: entry.available ? ["agent-a", "agent-b"] : [],
            senderName: sender.name,
            replyId: "channel-reply-new",
            answerId: "answer-new",
            turnId: "turn-1",
            createdAt: "2026-01-01T00:00:00.000Z",
          }),
        ),
      }),
    ),
  );
  if (!decision.accepted) return decision;
  const reply = decision.plan.tasks.at(-1);
  return { accepted: true as const, text: reply?.instruction, expectedResult: reply?.expectedResult };
}

const acceptedCase = {
  messageId: "msg-1",
  resultPosted: false,
  rootState: "running" as const,
  targetKind: "valid" as const,
  available: true,
};

for (const entry of checkCases) {
  const reply = replyPlan(entry, entry.text);
  record(
    `check:${entry.name}`,
    entry.expected.accepted
      ? reply.accepted && reply.text === entry.expected.text
      : !reply.accepted && reply.reason === entry.expected.reason,
    true,
  );
}

const senderExpected = "Reply from channel member Bea (agent-b) to your message. It is not a message from the user.";
const expectedText =
  "This is a reply from channel member Bea (agent-b) to your message, not a message from the user and not an assignment. Bea waits for your answer. Answer it in one short message: answer its question, say if you agree, or say what you disagree with and why. Your message goes back to Bea. Do not thank. Do not use channel_reply, channel_assign or channel_transfer, and do not change the channel.";

record(
  "sender-text",
  channelRepliesOps.channelReplySenderNative("agent-b", "Bea") === senderExpected,
  channelRepliesOps.channelReplySenderNative("agent-b", "Bea") !== undefined,
);
record("sender-wired", channelReplySender({ id: "agent-b", name: "Bea" }) === senderExpected, true);
record(
  "expected-text",
  channelRepliesOps.channelReplyExpectedResultNative("agent-b", "Bea") === expectedText,
  channelRepliesOps.channelReplyExpectedResultNative("agent-b", "Bea") !== undefined,
);
record(
  "sender-spanish-native",
  channelRepliesOps.channelReplySenderNative("agent-b", "Íñigo “Bea” 😀") ===
    "Reply from channel member Íñigo “Bea” 😀 (agent-b) to your message. It is not a message from the user.",
  true,
);
record(
  "sender-nonascii-wired",
  channelReplySender({ id: "agent-b", name: "Béa" }) ===
    "Reply from channel member Béa (agent-b) to your message. It is not a message from the user.",
  false,
);

const accented = replyPlan({ ...acceptedCase, tasks: baseTasks }, "café thanks");
record("check-nonascii-wired", accented.accepted && accented.text === "café thanks", true);
const fromBea = replyPlan({ ...acceptedCase, targetKind: "self", tasks: baseTasks }, "agreed", { id: "agent-b", name: "Bea" });
record("expected-wired", fromBea.accepted && fromBea.expectedResult === expectedText, true);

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
  throw new Error(`${report.failed} channel replies case(s) differ. See ${join(outDir, "report.json")}`);
}
