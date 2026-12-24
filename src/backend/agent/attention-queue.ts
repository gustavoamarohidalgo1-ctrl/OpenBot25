import type * as n0 from "@openbot/contracts/ipc";
import { markdownPreviewText } from "@openbot/contracts/markdown-preview-text";
import * as n1 from "@openbot/contracts/team-protocol/attention-queue-v1";
import { createNativeRequest } from "../native-request";
import type { AttentionQueueSources } from "./attention-queue-types";

export const AGENT_ATTACHMENT_ITEM_TYPE = "agent_attachment";
const ATTACHMENT_MESSAGE_LIMIT = 8;
const native = createNativeRequest("openbot_attention_clip", "utf8_growing").operations("agent/attention-queue", true);

export function replyPictures(
  sources: AttentionQueueSources,
  agentId: string,
  threadId: string,
  reply: n0.ConversationMessage,
): n1.AttentionQueuePicture[] {
  const messages = reply.turnId
    ? sources.turnAttachments(agentId, threadId, reply.turnId, ATTACHMENT_MESSAGE_LIMIT)
    : [];
  return native.replyPicturesNative.document<n1.AttentionQueuePicture[]>("array", {
    own: reply.attachments ?? [],
    generated: messages.flatMap(({ attachments }) => attachments ?? []),
    limit: n1.ATTENTION_QUEUE_PICTURE_LIMIT,
  });
}

function queuedTask(sources: AttentionQueueSources, task: n0.AgentTask) {
  const reply = sources.latestReply(task.agentId, task.threadId);
  return {
    ...task,
    _unread: sources.unread(task),
    _replyId: reply?.id ?? null,
    _replyText: markdownPreviewText(reply?.text ?? ""),
    _pictures: reply ? replyPictures(sources, task.agentId, task.threadId, reply) : [],
  };
}

export const buildAttentionQueue = (sources: AttentionQueueSources): n1.AttentionQueueItem[] =>
  native.buildAttentionQueueNative.document<n1.AttentionQueueItem[]>("json", {
    ...sources.pending,
    agents: sources.agents.map(({ id, threadId }) => ({
      id,
      mainThreadId: threadId,
      tasks: sources.tasks(id).map((task) => queuedTask(sources, task)),
    })),
    titleLimit: n1.ATTENTION_QUEUE_TITLE_LIMIT,
    summaryLimit: n1.ATTENTION_QUEUE_SUMMARY_LIMIT,
    itemLimit: n1.ATTENTION_QUEUE_ITEM_LIMIT,
  });
