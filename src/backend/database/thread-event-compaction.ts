import type { DatabaseSync } from "node:sqlite";
import type { NativeRecord } from "../native-protocol-types";
import { databaseMethods } from "../rust-stores";

export type ThreadEventCompactionBatch = NativeRecord<"ThreadEventCompactionBatch">;

interface CompactionRows {
  compactThreadEvents(run: number | null): { run: number; batch: ThreadEventCompactionBatch };
  endThreadEventCompaction(run: number): void;
}

export class ThreadEventCompaction {
  readonly #rows: CompactionRows;
  #run: number | null = null;

  constructor(owner: { readonly connection: DatabaseSync }) {
    this.#rows = databaseMethods("history", owner);
  }

  compactNext(): ThreadEventCompactionBatch {
    const { run, batch } = this.#rows.compactThreadEvents(this.#run);
    this.#run = run;
    return batch;
  }

  end(): void {
    if (this.#run !== null) this.#rows.endThreadEventCompaction(this.#run);
    this.#run = null;
  }
}
