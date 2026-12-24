import type { ConversationMessage } from "@openbot/contracts/ipc";
import type { DeliveryContext, UsageLimitContinuation } from "../mailbox-store";
import { hasLoneSurrogate } from "../native-guards";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { RunningTurn } from "./turn-lifecycle-types";

export const callNative = nativeInlineAdapter("agent/turn-lifecycle", "openbot_native_turn_lifecycle_v1");
export const operations = callNative.required;

const workText = (_key: string, value: unknown) =>
  typeof value === "string" && hasLoneSurrogate(value)
    ? Array.from({ length: value.length }, (_, index) => value.charCodeAt(index))
    : value;

function recovery<T>(op: string, request: object): T {
  const input = JSON.parse(JSON.stringify({ op, ...request }, workText));
  return JSON.parse(requireNative(callNative<{ json: string }>(input)).json);
}

export const recoveryReportsNative = (
  messages: readonly Pick<ConversationMessage, "id" | "subagents">[],
  running: Pick<RunningTurn, "reports" | "continues" | "taskReports">,
) =>
  recovery<{ reports: { origin: string; lines: string[] }[] }>("recoveryReports", {
    messages: messages.map(({ id, subagents }) => ({ id, subagents })),
    reports: [...running.reports],
    continues: running.continues,
    taskReports: [...running.taskReports],
  }).reports;

export function backgroundRecoveryNative(
  turnId: string,
  groups: readonly {
    origin: string;
    lines: readonly string[];
    turns: readonly string[];
    requests: readonly DeliveryContext[];
  }[],
) {
  const contexts = groups.flatMap(({ requests }) => requests);
  const { entries } = recovery<{ entries: (UsageLimitContinuation & { index: number })[] }>("backgroundRecovery", {
    turnId,
    groups: groups.map((group) => ({
      ...group,
      requests: group.requests.map(({ delivery, channelId }) => ({
        id: delivery.id,
        turnId: delivery.turnId,
        senderKind: delivery.sender.kind,
        channel: channelId !== undefined,
      })),
    })),
  });
  const resumed = entries.map(({ index, ...continuation }) => ({
    context: requireNative(contexts[index]),
    continuation,
  }));
  if (resumed.length === 0) return null;
  return {
    deliveries: resumed.map(({ context }) => context),
    continuations: new Map(resumed.map(({ context, continuation }) => [context.delivery.id, continuation])),
  };
}

export function requeueRecoveryNative(
  turnId: string,
  messages: readonly ConversationMessage[],
  deliveries: readonly DeliveryContext[],
  resume?: UsageLimitContinuation,
  failureReports: ReadonlySet<string> = new Set(),
  finished?: ReadonlyMap<string, UsageLimitContinuation>,
  appendSteps = "",
) {
  const { remove, entries } = recovery<{
    remove: number[];
    entries: { deliveryId: string; continuation: UsageLimitContinuation | null; finished: boolean }[];
  }>("requeueRecovery", {
    turnId,
    resume,
    failureReports: [...failureReports],
    appendSteps,
    deliveries: deliveries.map(({ delivery, resumeAfterUsageLimit }) => ({
      deliveryId: delivery.id,
      previous: resumeAfterUsageLimit,
      finished: finished?.get(delivery.id),
    })),
    messages: resume
      ? []
      : messages.map(({ id, turnId, author, itemType, text, attachments, imageGeneration, videoGeneration }) => ({
          id,
          turnId,
          author,
          itemType,
          text: text.replace(/[\ud800-\udfff]/gu, "\ufffd"),
          hasAttachments: (attachments?.length ?? 0) > 0,
          hasImage: imageGeneration !== undefined,
          hasVideo: videoGeneration !== undefined,
        })),
  });
  return { remove, entries: entries.map((entry) => ({ ...entry, continuation: entry.continuation ?? undefined })) };
}
