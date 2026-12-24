import { databaseMethods, type StoreOwner } from "../rust-stores";
import type { PreparedSaveThreadSummary, StoredThreadSummary } from "./thread-summaries-types";

export type { StoredThreadSummary } from "./thread-summaries-types";

export interface ThreadSummaries {
  prepare(
    threadId: string,
    throughMessageId: string | null,
    text: string,
    estimatedTokens: number,
  ): PreparedSaveThreadSummary;
  save(prepared: PreparedSaveThreadSummary): StoredThreadSummary;
  latest(threadId: string): StoredThreadSummary | null;
}

export const threadSummaries = (owner: StoreOwner): ThreadSummaries => databaseMethods("reading.summaries", owner);
