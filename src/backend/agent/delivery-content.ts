import { sep } from "node:path";
import type { ChatTagReference } from "@openbot/contracts/chat-tag-references";
import type { AgentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import { ROUTINE_MISSED_COUNT_LIMIT } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { redactSecrets, redactText } from "@openbot/logging";
import { wokenWaitsPromptText } from "../agent-waits/agent-waits";
import { homeSkillRoot } from "../home-skills";
import type { DeliveryContext } from "../mailbox-store";
import { attemptNative, nativeAdapter, requireNative } from "../native-request";
import type { DeliveryInputItem, DeliveryPromptSources, TagReferenceSource } from "./delivery-content-types";
import { pendingSkillSuggestionNote } from "./skill-suggestion";

export type * from "./delivery-content-types";

type Names = ReadonlyMap<string, string>;
type MessageText = Pick<ConversationMessage, "text"> &
  Partial<Pick<ConversationMessage, "createdAt" | "author" | "senderAgentId">> & {
    attachments?: Array<{ id: string; name: string }> | undefined;
  };

export const HANDOFF_START = "Continue this OpenBot conversation.";
export const HANDOFF_END = "--- end previous transcript ---";
export const CURRENT_MESSAGE_SEPARATOR = "\n\n--- current message ---\n";
export const TASK_REPORT_CUT_MARK = "[…]";

const native = nativeAdapter("agent/delivery-prompts");
const rust = native.required;
export const { visualReplyFileNameNative: visualReplyFileName, teammatePromptsNative: teammatePrompts } = rust;

const messageId = (prefix: string) => (threadId: string, turnId: string, callId: string) =>
  rust.messageIdNative(prefix, threadId, turnId, callId);
export const responseAttachmentMessageId = messageId("agent-attachments:");
export const visualReplyMessageId = messageId("visual-reply:");
export const backdropMessageId = messageId("window-backdrop:");

export const conversationContentSignature = (
  { agentId, threadId, activeTurnId, messages }: ConversationSnapshot,
  sign = (message: ConversationMessage): string => rust.sha256HexNative(JSON.stringify(message)),
): string =>
  rust.contentSignatureNative(
    JSON.stringify([agentId, threadId, activeTurnId, messages.length]),
    messages.map((message) => sign(message)),
  );

export const failedRunReason = (error: string | null, current: { status: string; error: string | null }) =>
  rust.failedRunReason(error, current.status, current.error, sourceText("error.backend.routineRunFailedNoReason"));

export const agentNamesById = (agents: AgentSummary[]): Names => new Map(agents.map(({ id, name }) => [id, name]));

const inputItems = (request: object): DeliveryInputItem[] => requireNative(native.decode("deliveryInputItems", request));

export const restartedResultInput = (
  items: readonly DeliveryInputItem[],
  restarted: { routine: boolean; result: boolean; emptyAnswer?: boolean },
) => inputItems({ op: "restartedResult", items, ...restarted });

export const restatedContinuationInput = (items: readonly DeliveryInputItem[], note: string) =>
  inputItems({ op: "restatedContinuation", items, note });

export function combinedPromptInput(
  inputs: readonly DeliveryInputItem[][],
  unanswered: readonly string[],
  agentNames: Names,
  stillWorking: readonly string[],
): DeliveryInputItem[] {
  const named = (ids: readonly string[]) => ids.map((id) => agentNames.get(id) ?? id);
  return inputItems({
    op: "combinedPrompt",
    inputs,
    unansweredNames: named(unanswered),
    stillWorkingNames: named(stillWorking),
  });
}

export function routineLocalTime(scheduledFor: string, timeZone: string | undefined): string[] {
  const parts = attemptNative(() =>
    new Intl.DateTimeFormat("en-US", {
      timeZone,
      weekday: "long",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
      timeZoneName: "longOffset",
    }).formatToParts(new Date(scheduledFor)),
  );
  if (!timeZone || !parts) return [];
  const clock = Object.fromEntries(parts.map(({ type, value }) => [type, value]));
  return requireNative(native.select("strings", { op: "routineLocalTime", ...clock, timeZone }, "lines"));
}

function messageText(
  op: "displayReferences" | "referencedText" | "renderHandoff",
  { text, attachments, createdAt, author, senderAgentId }: MessageText,
  agentNames: Names,
  tags?: TagReferenceSource,
  fileHeadings = true,
): string {
  const resolves = fileHeadings && op !== "renderHandoff";
  const references = native.read<ChatTagReference[]>("records", {
    op: "tagPositions",
    recipient: null,
    text: resolves ? text : "",
  });
  const tagged = references.map(({ kind, id, name }) => {
    const target = kind === "tab" ? tags?.tab(id) : tags?.thread(id);
    const fields = Object.entries(target ?? {}).map(([key, value]) => [key, value && redactText(value)]);
    return { kind, id, name: redactText(name), target: target && Object.fromEntries(fields) };
  });
  return native.read("text", {
    op,
    text,
    attachments,
    createdAt,
    author,
    senderAgentId,
    agentNames: [...agentNames],
    fileHeadings,
    tagged,
    hasSource: tags !== undefined,
    skillRoot: homeSkillRoot(),
    skillSeparator: sep,
  });
}

export const displayMessageReferences = (
  text: string,
  attachments: Array<{ id: string; name: string }>,
  agentNames: Names,
  options: { fileHeadings: boolean; tags?: TagReferenceSource | undefined } = { fileHeadings: true },
) => messageText("displayReferences", { text, attachments }, agentNames, options.tags, options.fileHeadings);

export const renderHandoffMessage = (message: ConversationMessage, agentNames: Names) =>
  messageText("renderHandoff", message, agentNames);

export function deliveryPromptInput(context: DeliveryContext, sources: DeliveryPromptSources): DeliveryInputItem[] {
  const { delivery, resumeAfterUsageLimit: resume } = context;
  const { agentNames, snapshot, tags, ...options } = sources;
  const { sender, replyToMessageId, recipientAgentId } = delivery;
  const fromTeammate = sender.kind === "agent" && sender.agentId !== recipientAgentId;
  const referenced =
    sender.kind === "user" && replyToMessageId
      ? snapshot.messages.find((message) => message.id === replyToMessageId)
      : undefined;
  const interrupted = snapshot.messages.filter(
    ({ turnId, author, itemType }) =>
      turnId !== undefined &&
      resume?.previousTurnIds.includes(turnId) &&
      author === "assistant" &&
      itemType !== "commentary",
  );
  return inputItems({
    ...options,
    ...context,
    op: "deliveryPrompt",
    agentNames: [...agentNames],
    missedCountLimit: ROUTINE_MISSED_COUNT_LIMIT,
    displayText: messageText("displayReferences", delivery, agentNames, fromTeammate ? undefined : tags),
    referencedText: referenced && messageText("referencedText", referenced, agentNames, tags),
    answeredRoutineTask:
      options.answeredRoutine && messageText("displayReferences", { text: options.answeredRoutine.task }, agentNames),
    localTimeLines: sender.kind === "routine" && routineLocalTime(sender.scheduledFor, options.routineTimezone),
    waitsText: wokenWaitsPromptText(options.wokenWaits ?? []),
    skillSuggestion: pendingSkillSuggestionNote(
      delivery,
      snapshot.messages,
      agentNames.get(recipientAgentId) ?? "Agent",
    ),
    resume: resume && {
      progress: redactSecrets(interrupted.map((message) => renderHandoffMessage(message, agentNames)).join("\n\n")),
      workSteps: redactText(resume.workSteps),
    },
  });
}
