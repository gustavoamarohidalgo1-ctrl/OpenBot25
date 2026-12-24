import type { DatabaseSync } from "node:sqlite";
import { databaseMethods } from "../rust-stores";
import type { StoragePlacementPage, StorageThread, StorageThreadSize } from "./storage-usage-queries-types";

export type * from "./storage-usage-queries-types";

export const STORAGE_PLACEMENT_PAGE = 500;

export interface StorageReads {
  threads(agentId?: string): StorageThread[];
  threadSize(threadId: string): StorageThreadSize;
  placementPage(afterId: string, limit: number): StoragePlacementPage;
}

export const storageReads = (connection: DatabaseSync): StorageReads =>
  databaseMethods("reading.storage", { connection });
