import type { NativeRecord } from "../native-protocol-types";
import { nativeCall } from "../native-request";
import type { RoundReads, TurnSlotsOptions } from "./turn-slots-types";

const decide = nativeCall("openbot_native_turn_slots_v1");

export class TurnSlots {
  readonly #options: TurnSlotsOptions;
  #round: RoundReads | null | undefined;

  constructor(options: TurnSlotsOptions) {
    this.#options = options;
  }

  round<T>(run: () => T): T {
    if (this.#round !== undefined) return run();
    this.#round = null;
    try {
      return run();
    } finally {
      this.#round = undefined;
    }
  }

  #readLanes(): RoundReads {
    const lanes = this.#options.lanes();
    const idle = lanes.filter((lane) => !this.#options.isRunning(lane));
    return { idle, running: lanes.length - idle.length, heads: new Map() };
  }

  #head(reads: RoundReads, lane: string): NativeRecord<"TurnSlotHeadSummary"> | null {
    const saved = reads.heads.get(lane);
    if (saved !== undefined) return saved;
    const next = this.#options.head(lane);
    const head = next ? { person: next.sender.kind === "user", createdAt: next.createdAt } : null;
    reads.heads.set(lane, head);
    return head;
  }

  mayStart(lane: string): boolean {
    const limit = this.#options.limit();
    if (limit === null) return true;
    const reads = this.#round ?? this.#readLanes();
    if (this.#round === null) this.#round = reads;
    const free = limit - reads.running;
    if (free <= 0) return false;
    const head = this.#head(reads, lane);
    if (!head) return true;
    reads.waiting ??= reads.idle.flatMap((key) => {
      if ((!this.#round && key === lane) || !this.#options.isWaiting(key)) return [];
      const other = this.#head(reads, key);
      return other ? [{ lane: key, head: other }] : [];
    });
    if (this.#round) {
      reads.minimum ??= new Map(
        decide<number[]>({ op: "minimumSlots", running: reads.running, waiting: reads.waiting }).map(
          (required, index) => [reads.waiting?.[index]?.lane, required],
        ),
      );
      const required = reads.minimum.get(lane);
      if (required !== undefined) return limit >= required;
    }
    const others = reads.waiting.filter((other) => !this.#round || other.lane !== lane);
    return decide<{ mayStart: boolean }>({ op: "mayStart", free, lane, head, others }).mayStart;
  }
}
