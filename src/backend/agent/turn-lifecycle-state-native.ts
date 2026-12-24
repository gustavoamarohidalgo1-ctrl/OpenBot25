import { randomUUID } from "node:crypto";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { CodexSubagentParent } from "./attention-registry";
import type { DeliveryStart, TurnStateValue, TurnTiming } from "./turn-lifecycle-types";

const callNative = nativeInlineAdapter("agent/turn-lifecycle-state", "openbot_native_turn_lifecycle_state_v1");

type RuntimeAnswer = { id: string; author: string; status?: string; itemType?: string; hasText: boolean };
type RuntimeCommand = { action: string } & Partial<{
  event: object;
  client: string;
  threadId: string;
  turnId: string;
  agentId: string;
  child: string;
  id: string | null;
  kind: string | null;
  replacement: string;
  ids: readonly string[];
  children: string[];
  agents: string[];
  running: boolean | string[];
  live: string[];
  keep: string[];
  owned: boolean;
  user: boolean;
  atCapacity: boolean;
  threshold: number;
  limit: number;
  attempts: number;
  candidates: RuntimeAnswer[];
  start: DeliveryStart;
  timing: object;
  parent: CodexSubagentParent;
  updates: [string, boolean][];
}>;

export const turnStateDecision = <T = TurnStateValue>(field: string, input: DynamicRecord): T =>
  requireNative(callNative<{ value: T }>({ op: "turnLifecycleStateAll", field, input })).value;

const releaseTurnRuntime = new FinalizationRegistry<string>((scope) => {
  callNative({ op: "runtime", scope, action: "dispose" });
});

export class TurnRuntime {
  readonly #scope = randomUUID();

  constructor() {
    releaseTurnRuntime.register(this, this.#scope);
  }

  send<T = DynamicRecord>(command: RuntimeCommand): T {
    return requireNative(callNative<T>({ op: "runtime", scope: this.#scope, ...command }));
  }

  value<T = boolean>(command: RuntimeCommand): T {
    return this.send<{ value: T }>(command).value;
  }

  ids(command: RuntimeCommand): string[] {
    return this.send<{ ids: string[] }>(command).ids;
  }

  parent(child: string, running?: string[]): CodexSubagentParent | undefined {
    const action = running ? "finishChild" : "parent";
    return this.send<{ parent: CodexSubagentParent | null }>({ action, child, running }).parent ?? undefined;
  }

  activity = (parent: CodexSubagentParent, child: string, kind: string | null) =>
    this.send<{ parent: CodexSubagentParent; starts: boolean }>({ action: "activity", parent, child, kind });

  latest = (agents: ReadonlySet<string>) =>
    this.send<{ rows: { agentId: string; turnId: string }[] }>({ action: "subagents", agents: [...agents] }).rows;

  takeStart = (id: string) => this.value<DeliveryStart | null>({ action: "takeStart", id });

  takeTiming = (turnId: string) => this.value<TurnTiming | null>({ action: "takeTiming", turnId });

  recovery = (event: object) => this.value({ action: "recovery", event });

  finish = (event: object) =>
    this.send<{ freshAfterLoop: boolean; failingSession: boolean }>({ action: "recovery", event });

  progress = (turnId: string, event: object) =>
    this.value<{
      traceKind: "reasoning" | "message";
      markAgent: boolean;
      markAny: boolean;
      skipEmptySummaryPart: boolean;
    }>({ action: "progress", turnId, event });

  retry = (turnId: string, atCapacity: boolean, threshold: number) =>
    this.send<{ attempts: number; notice: boolean }>({ action: "retry", turnId, atCapacity, threshold });
}
