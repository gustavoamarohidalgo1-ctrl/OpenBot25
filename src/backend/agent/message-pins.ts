import {
  type ConversationMessage,
  MESSAGE_PINS_LIMIT,
  MESSAGE_PINS_LIST_LIMIT,
  type MessagePinner,
  type PinnedMessage,
  type PinnedMessagesSnapshot,
  type SetMessagePinnedInput,
} from "@openbot/contracts/ipc";
import { Effect } from "effect";
import type { AgentStore } from "../agent-store";
import type { AgentTasks } from "../agent-tasks/agent-tasks";
import { MessagePinRefused } from "../message-pins";
import { nativeInlineAdapter, requireNative } from "../native-request";
import { type StoredStateFailure, storedSync } from "../stored-state-effects";
import type { AgentPinRefusal, MessagePinsOptions } from "./message-pins-types";

const QUOTE_MATCHES = 20;
const native = nativeInlineAdapter("agent/message-pins", "openbot_native_message_pins_v1");
const canPin = ({ author, status }: ConversationMessage): boolean => requireNative(native.api.canPinNative(author, status));

interface PinTarget {
  agentId: string;
  threadId: string;
  messageId: string;
  pinned: boolean;
}

export class MessagePins {
  readonly #store: AgentStore;
  readonly #tasks: AgentTasks;
  readonly #changed: (agentId: string) => void;

  constructor({ store, tasks, changed }: MessagePinsOptions) {
    this.#store = store;
    this.#tasks = tasks;
    this.#changed = changed;
  }

  list(agentId: string): PinnedMessagesSnapshot {
    const agent = this.#agent(agentId);
    if (!agent) return { agentId, pins: [] };
    const threadIds = [...(agent.threadId ? [agent.threadId] : []), ...this.#tasks.threadIdsForAgent(agentId)];
    const pins = this.#store.database
      .pinnedThreadMessages(threadIds, MESSAGE_PINS_LIST_LIMIT)
      .map((pin) => ({ ...pin, thread: pin.threadId === agent.threadId ? null : this.#thread(agentId, pin.threadId) }));
    return { agentId, pins: native.read<PinnedMessage[]>("records", { op: "listPins", pins }) };
  }

  readonly set = Effect.fn("MessagePins.set")(function* (
    this: MessagePins,
    { agentId, taskId, messageId, pinned }: SetMessagePinnedInput,
    pinner: Extract<MessagePinner, { kind: "person" }>,
  ): Effect.fn.Return<PinnedMessagesSnapshot, MessagePinRefused | StoredStateFailure> {
    const reason = yield* storedSync(() => {
      const threadId = this.#threadId(agentId, taskId);
      return threadId ? this.#write({ agentId, threadId, messageId, pinned }, pinner) : "not-found";
    });
    if (reason) return yield* new MessagePinRefused({ reason: reason === "limit" ? reason : "not-found" });
    return yield* storedSync(() => this.list(agentId));
  }, Effect.uninterruptible);

  findByQuote(
    agentId: string,
    threadId: string,
    quote: string,
    { exclude, pinned }: { exclude: ReadonlySet<string>; pinned: boolean },
  ): ConversationMessage | null {
    if (!this.#owns(agentId, threadId)) return null;
    const { database } = this.#store;
    const isMatch = (message: ConversationMessage) =>
      canPin(message) &&
      !exclude.has(message.id) &&
      (pinned || database.threadMessagePinner(threadId, message.id) !== null);
    return database.threadMessagesContaining(threadId, quote, QUOTE_MATCHES).find(isMatch) ?? null;
  }

  readonly setByAgent = Effect.fn("MessagePins.setByAgent")(function* (
    this: MessagePins,
    target: PinTarget,
  ): Effect.fn.Return<
    { refused: AgentPinRefusal } | { refused: null; snapshot: PinnedMessagesSnapshot },
    StoredStateFailure
  > {
    const { agentId, threadId } = target;
    const refused = yield* storedSync(() =>
      this.#owns(agentId, threadId) ? this.#write(target, { kind: "agent", agentId }) : "not-pinnable-chat",
    );
    if (refused) return { refused };
    return { refused, snapshot: yield* storedSync(() => this.list(agentId)) };
  }, Effect.uninterruptible);

  messagesDeleted(agentId: string): void {
    this.#changed(agentId);
  }

  #write({ agentId, threadId, messageId, pinned }: PinTarget, pinner: MessagePinner): AgentPinRefusal | null {
    const { database } = this.#store;
    const current = database.threadMessagePinner(threadId, messageId);
    const [message] = pinned ? database.readConversationMessages(agentId, threadId, [messageId]) : [];
    const allowed = message !== undefined && canPin(message);
    const { action, refusal } = native.read<{ action: string; refusal: AgentPinRefusal | null }>(
      "envelope",
      {
        op: "writeDecision",
        pinned,
        currentKind: current?.kind ?? "none",
        pinnerKind: pinner.kind,
        canPin: allowed,
        atLimit: allowed && !current && database.pinnedThreadMessageCount(threadId) >= MESSAGE_PINS_LIMIT,
      },
      "",
    );
    if (action === "pin") database.pinThreadMessage(threadId, messageId, new Date().toISOString(), pinner);
    else if (action === "unpin") database.unpinThreadMessage(threadId, messageId);
    else return refusal;
    this.#changed(agentId);
    return null;
  }

  #agent(agentId: string) {
    return this.#store.list().find(({ id }) => id === agentId);
  }

  #thread(agentId: string, threadId: string) {
    const taskId = this.#tasks.taskForThread(threadId);
    return taskId && this.#tasks.has(agentId, taskId)
      ? { taskId, title: this.#tasks.require(agentId, taskId).title }
      : null;
  }

  #threadId(agentId: string, taskId: string | undefined): string | null {
    const agent = this.#agent(agentId);
    if (!agent) return null;
    if (taskId === undefined) return agent.threadId ?? null;
    return this.#tasks.has(agentId, taskId) ? this.#tasks.require(agentId, taskId).threadId : null;
  }

  #owns(agentId: string, threadId: string): boolean {
    const agent = this.#agent(agentId);
    return !!agent && (agent.threadId === threadId || !!this.#thread(agentId, threadId));
  }
}
