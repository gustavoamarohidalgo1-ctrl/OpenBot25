import type { DatabaseSync } from "node:sqlite";
import type { NativeRecord } from "../native-protocol-types";
import { databaseMethods } from "../rust-stores";

export type RetentionPruneResult = NativeRecord<"RetentionPruneResult">;
export type RetentionPruneCursor = NativeRecord<"RetentionPruneCursor">;

export interface RetentionPruneBatch extends RetentionPruneResult {
  next: RetentionPruneCursor | null;
}

export interface RetentionPruner {
  pruneRetention(): RetentionPruneResult;
  pruneRetentionBatch(cursor: RetentionPruneCursor): RetentionPruneBatch;
}

export const FIRST_RETENTION_PRUNE_CURSOR: RetentionPruneCursor = { scope: "thread", afterOwnerId: null };

export const retentionPruner = (owner: { readonly connection: DatabaseSync }): RetentionPruner =>
  databaseMethods("history", owner);
