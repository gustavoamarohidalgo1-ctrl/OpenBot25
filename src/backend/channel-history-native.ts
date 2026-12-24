import type { Channel, ChannelMessage, ChannelTask } from "@openbot/contracts/ipc";
import { wellFormed } from "./native-guards";
import { nativeAdapter } from "./native-request";
import type { NativeRecord } from "./native-protocol-types";

const { request, required } = nativeAdapter("channel-history");
export const operations = required;

type PacketParts = Readonly<
  Record<
    | "assignmentCharacters"
    | "memoryCharacters"
    | "summaryCharacters"
    | "referencedCharacters"
    | "transcriptCharacters"
    | "transcriptMessages"
    | "omittedMessages"
    | "otherCharacters",
    number
  >
>;
type Messages = readonly ChannelMessage[];
type Tasks = readonly ChannelTask[];

const pick = <T extends object>(rows: readonly T[], indices: readonly number[]) =>
  indices.flatMap((index) => rows[index] ?? []);

export const preparePackets = (input: {
  channel: Channel;
  agent: { id: string; provider: string };
  task: ChannelTask;
  sourceMessages: Messages;
  recent: Messages;
  references: Messages;
  dependencyTasks: Tasks;
  stoppedTasks: Tasks;
  [rule: string]: unknown;
}) =>
  request<{
    text: string;
    delta: string | null;
    packetParts: PacketParts;
    deltaParts: PacketParts | null;
    channelFacts: string;
    channelMemories: string;
  }>("preparePackets", input);

export function taskSources(task: ChannelTask, messages: Messages) {
  const found = request<{ request: number | null; origin: number | null; order: number[] }>("taskSources", {
    requestId: task.requestMessageId,
    originId: task.sourceMessageIds[0] ?? null,
    rows: messages.map(({ id, sequence }) => ({ id, sequence })),
  });
  return {
    request: messages[found.request ?? -1],
    origin: messages[found.origin ?? -1],
    sourceMessages: pick(messages, found.order),
  };
}

export function conversationRows(
  candidates: Messages,
  reset: number,
  settingIds: readonly string[],
  prefix: string,
  answerFor?: string,
) {
  const input = { candidates, reset, settingIds, prefix, answerFor };
  const { visible, turns } = request<{ visible: number[]; turns: string[] }>("conversationRows", input);
  return { visible: pick(candidates, visible), turns };
}

export function resolveCommentary(visible: Messages, mentions: Messages, prefix: string) {
  const messages = visible.map(({ message: { itemType, turnId } }) => ({ itemType, turnId }));
  return pick(visible, request<{ visible: number[] }>("resolveCommentary", { messages, mentions, prefix }).visible);
}

export function summaryBatch(recent: Messages, limit: number, budget: number) {
  const input = { recent, limit, budget };
  const { count, ...batch } = request<{ needed: boolean; oversized: boolean; count: number }>("summaryBatch", input);
  return { ...batch, messages: recent.slice(0, count) };
}

export function taskGroup(task: ChannelTask, tasks: Tasks) {
  const group = request<{ siblings: number[]; dependencies: number[] }>("taskGroup", {
    task,
    tasks: tasks.map(({ id, parentTaskId, sourceMessageIds }) => ({ id, parentTaskId, sourceMessageIds })),
  });
  return { siblings: pick(tasks, group.siblings), dependencies: pick(tasks, group.dependencies) };
}

export function contextWindow(input: {
  recent: Messages;
  sourceMessages: Messages;
  sources: ReadonlySet<string>;
  siblings: Tasks;
  tasks: Tasks;
  originSequence: number;
  previousSequence: number;
}) {
  const { throughSequence, visible, references, stopped } = request<{
    throughSequence: number;
    visible: number[];
    references: number[];
    stopped: number[];
  }>("contextWindow", {
    ...input,
    sources: [...input.sources],
    siblings: input.siblings.map((task) => task.id),
    tasks: input.tasks.map(({ id, rootTaskId, state }) => ({ id, rootTaskId, state })),
  });
  return {
    throughSequence,
    recent: pick(input.recent, visible),
    references: pick(input.sourceMessages, references),
    stopped: pick(input.tasks, stopped),
  };
}

export const isTaskAnswer = ({ id, author, taskId, message }: ChannelMessage, wantedTaskId: string) =>
  request<{ answer: boolean }>("taskAnswer", {
    authorKind: author.kind,
    taskId,
    wantedTaskId,
    text: wellFormed(message.text),
    id,
    status: message.status,
    itemType: message.itemType,
  }).answer;

export const historyMessagePart = (message: ChannelMessage, offset: number, limit = 16_000) => ({
  messageId: message.id,
  sequence: message.sequence,
  author: message.author,
  offset,
  ...request<{ nextOffset: number | null; totalCharacters: number; text: string }>("messagePart", {
    text: wellFormed(message.message.text),
    offset,
    limit,
  }),
});

export const assignmentText = (
  task: ChannelTask,
  asked: ChannelMessage | null | undefined,
  origin: ChannelMessage | null | undefined,
  isReply: boolean,
) =>
  request<NativeRecord<"AssignmentTextNative">>("assignmentText", {
    instruction: wellFormed(task.instruction),
    taskId: task.id,
    parentTaskId: task.parentTaskId,
    requestMessageId: task.requestMessageId,
    sourceIds: task.sourceMessageIds,
    isReply,
    origin: origin?.author,
    requestAuthor: asked?.author,
    requestId: asked?.id,
    requestTaskId: asked?.taskId,
    requestText: asked && wellFormed(asked.message.text),
  });
