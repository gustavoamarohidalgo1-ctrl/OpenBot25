import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import * as n0 from "@openbot/contracts/ipc";
import { redactText } from "@openbot/logging";
import type { NativeRecord } from "../native-protocol-types";
import { nativeLibrary, requireNative } from "../native-request";
import type { ToolOutcome } from "./turn-traces-types";

export type { ToolOutcome } from "./turn-traces-types";

const NOT_ANSWERS = new Set<string | null | undefined>([
  "commentary",
  "question_prompt",
  n0.CONVERSATION_PLAN_ITEM_TYPE,
  n0.CONVERSATION_SUBAGENTS_ITEM_TYPE,
  n0.CONVERSATION_MEMORY_CHANGES_ITEM_TYPE,
]);
const callNative = nativeLibrary("agent/turn-traces");
const releaseTraces = new FinalizationRegistry<number>((instance) => {
  callNative({ op: "dropInstance", instance });
});

export class TurnTraces {
  readonly #instance = requireNative(callNative<{ instance: number }>({ op: "create" })).instance;

  constructor() {
    releaseTraces.register(this, this.#instance);
  }

  #call<T>(op: string, input: object = {}): T {
    return requireNative(callNative<T>({ op, instance: this.#instance, ...input }));
  }

  begin(turnId: string, startedAt: string): void {
    this.#call("begin", { turnId, startedAt });
  }

  observe(
    turnId: string,
    itemId: string,
    kind: n0.ConversationTraceStepKind,
    event: NativeRecord<"TurnTracesObserveEvent">,
  ): void {
    const command = kind === "tool" ? event.command?.trim() : "";
    this.#call("observe", {
      turnId,
      itemId,
      kind,
      event: { ...event, command: command ? redactText(command) : null },
      now: new Date().toISOString(),
      identifierLimit: INPUT_LIMITS.identifier,
      stepLimit: n0.CONVERSATION_TRACE_STEP_LIMIT,
      textLimit: n0.CONVERSATION_TRACE_TEXT_LIMIT,
    });
  }

  toolOutcomes(turnId: string): ReadonlyMap<string, ToolOutcome> {
    return new Map(this.#call<{ entries: [string, ToolOutcome][] }>("toolOutcomes", { turnId }).entries);
  }

  take(turnId: string, endedAt: string): n0.ConversationTurnTrace | null {
    const { trace } = this.#call<{ trace: n0.ConversationTurnTrace | null }>("take", { turnId, endedAt });
    if (trace) this.drop(turnId);
    return trace;
  }

  drop(turnId: string): void {
    this.#call("drop", { turnId });
  }

  clear(): void {
    this.#call("clear");
  }
}

export function traceMessage(messages: readonly n0.ConversationMessage[], turnId: string) {
  const replies = messages.filter((message) => message.author === "assistant" && message.turnId === turnId);
  return (
    replies.findLast(({ itemType, text }) => !NOT_ANSWERS.has(itemType) && text.trim()) ??
    replies.findLast(({ itemType }) => itemType === "commentary")
  );
}
