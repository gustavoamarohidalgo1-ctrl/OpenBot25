import { sortConversationMessages } from "@openbot/contracts/conversation-order";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { redactSecrets, redactText } from "@openbot/logging";
import { nativeAdapter, nativeInlineAdapter, requireNative } from "../native-request";
import type { OpenBotDatabase } from "../openbot-database";
import { agentPromptLines } from "./agent-catalog";
import { HANDOFF_END, HANDOFF_START, renderHandoffMessage } from "./delivery-content";
import type { HistoryRow } from "./handoff-history-types";

type AgentNames = ReadonlyMap<string, string>;
type HandoffHistory = ReturnType<typeof readHandoffHistory>;

const RECENT_CHARS = 24_000;
const HISTORY_CHARS = RECENT_CHARS + 4_000;
const BRANCH_NOTE =
  "This conversation is a branch: a copy of an earlier conversation up to one message. Workspace files were not rolled back, so they can include changes from after that message.";
const NEW_CHAT_NOTE =
  "A new chat started. Messages from before it are not in your context. Do not bring them up yourself. When the user refers to earlier work, find it with openbot.history_search.";
const NEW_CHAT_ONLY = `${HANDOFF_START}\n\n${NEW_CHAT_NOTE}`;
const DIGEST_CHARS = 1_500;
const constants = {
  start: HANDOFF_START,
  end: HANDOFF_END,
  packetEnd: `\n${HANDOFF_END}`,
  marker: "\n\n--- routine run in its own session (also in the conversation history) ---\n",
};

const native = nativeInlineAdapter("agent/handoff-history", "openbot_native_handoff_history_v1");

const renderMessage = (message: ConversationMessage, names: AgentNames): string =>
  redactSecrets(`[messageId: ${message.id}]\n${renderHandoffMessage(message, names)}`);
const orderedIds = (rows: HistoryRow[]) => sortConversationMessages(rows.map((row) => row.message)).map(({ id }) => id);
const renderRows = (rows: HistoryRow[], names: AgentNames) =>
  rows.map(({ message }) => ({ id: message.id, rendered: renderMessage(message, names) }));

export function readHandoffHistory(database: OpenBotDatabase, agentId: string, threadId: string, names: AgentNames) {
  const recent: HistoryRow[] = [];
  const newest = (["user", "assistant"] as const).map((author) =>
    database.readAgentHistory(agentId, threadId, { author, limit: 1 }),
  );
  let before: string | undefined;
  let size = 0;
  let hasOlder = false;
  while (size < HISTORY_CHARS && !hasOlder) {
    const { messages } = database.readAgentHistory(agentId, threadId, { ...(before ? { before } : {}), limit: 20 });
    if (!messages.length) break;
    const lengths = messages.map(({ message }) => renderMessage(message, names).length);
    const step = nativeAdapter("agent/handoff-page-step").required.handoffPageStepNative(size, lengths, HISTORY_CHARS, RECENT_CHARS / 2);
    recent.push(...messages.slice(0, step.consumed));
    before = recent.at(-1)?.message.id;
    size = step.sizeAfter;
    hasOlder = step.reached;
    if (messages.length < 20) break;
  }
  const latest = newest.flatMap((page) => page.messages);
  return { recent, latest, hasOlder, resetMessageId: newest[0]?.resetMessageId ?? null };
}

export const hasEarlierChat = (
  database: OpenBotDatabase,
  agentId: string,
  threadId: string,
  before: string | null,
): boolean =>
  before !== null &&
  database.readAgentHistory(agentId, threadId, { acrossResets: true, before, limit: 1 }).messages.length > 0;

export function renderProviderHandoff(
  { recent, latest, hasOlder }: HandoffHistory,
  names: AgentNames,
  capturedTexts: ReadonlyMap<string, string>,
  { branch, earlierChat }: { branch?: boolean; earlierChat?: boolean } = {},
): string | null {
  if (!recent.length) return earlierChat ? `${NEW_CHAT_ONLY}\n\n${HANDOFF_END}` : null;
  const recentIds = new Set(recent.map(({ message }) => message.id));
  const rows = [...recent, ...latest.filter(({ message }) => !recentIds.has(message.id))];
  const packet = native.read<string>("text", {
    op: "renderHandoff",
    header: agentPromptLines("providerHistory", {
      handoffStart: HANDOFF_START,
      branch: branch ? [BRANCH_NOTE] : [],
      earlierChat: earlierChat ? [NEW_CHAT_NOTE] : [],
    }).join("\n"),
    handoffEnd: HANDOFF_END,
    hasOlder,
    recentRows: renderRows(recent, names).map((row) => {
      const captured = capturedTexts.get(row.id);
      return { ...row, capturedText: captured ? redactText(`[messageId: ${row.id}]\n${captured}`) : null };
    }),
    latestRows: renderRows(latest, names),
    orderedIds: orderedIds(rows.toReversed()),
  });
  if (packet === "\u0001budget") throw new Error("The history handoff exceeds its character budget.");
  return packet;
}

export function renderRoutineHandoff(
  history: HandoffHistory,
  names: AgentNames,
  runs?: HandoffHistory,
): string | null {
  const source = ({ recent }: HandoffHistory) => ({ rows: renderRows(recent, names), orderedIds: orderedIds(recent) });
  return native.read("nullableText", {
    op: "routineHandoff",
    header: agentPromptLines("historyIntro", { handoffStart: HANDOFF_START }).join("\n"),
    handoffEnd: HANDOFF_END,
    runs: runs && source(runs),
    recent: source(history),
  });
}

export function appendRoutineDigest(handoff: string | undefined, name: string, text: string): string {
  const excerpt = native.required.historyExcerptNative(`[routine: ${name}]\n${text.trim()}`, DIGEST_CHARS);
  const newDigest = redactSecrets(excerpt);
  return native.read("text", { op: "appendRoutineDigest", ...constants, handoff: handoff ?? null, newDigest });
}

export const unsentHandoff = (current: string, sent: string | undefined): string | undefined =>
  native.read<string | null>("nullableText", { op: "unsentHandoff", current, sent: sent ?? null, constants }, "result") ??
  undefined;

export const handoffHasHistory = (handoff: string): boolean =>
  requireNative(native.api.handoffHasHistory(handoff, NEW_CHAT_ONLY, constants));
