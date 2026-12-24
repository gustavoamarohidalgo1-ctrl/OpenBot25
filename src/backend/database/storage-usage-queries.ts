import type { DatabaseSync } from "node:sqlite";
import { nativeCall } from "../native-request";
import { invalidColumn, requiredNumberColumn, requiredStringColumn } from "./database-rows";
import { readQuery } from "./read-query";
import type {
  StoragePlacementPage,
  StoragePlacementRow,
  StorageThread,
  StorageThreadSize,
} from "./storage-usage-queries-types";
export type * from "./storage-usage-queries-types";

const request = nativeCall("openbot_native_database_usage_helpers_v1");

export const STORAGE_PLACEMENT_PAGE = 500;

export function storageThreads(db: DatabaseSync, agentId?: string): StorageThread[] {
  const query = readQuery(
    db,
    "storageUsageQueries.storageThreads",
    agentId === undefined ? "" : "AND agent_id = ?",
  );
  const rows = agentId === undefined ? query.rows() : query.rows(agentId);
  return rows.map((row) => ({
    threadId: requiredStringColumn(row, "thread_id"),
    agentId: requiredStringColumn(row, "agent_id"),
    title: requiredStringColumn(row, "title"),
  }));
}

export function storageThreadSize(db: DatabaseSync, threadId: string): StorageThreadSize {
  const row = readQuery(db, "storageUsageQueries.storageThreadSize").row(threadId);
  if (!row) return { messageCount: 0, bytes: 0 };
  return { messageCount: requiredNumberColumn(row, "message_count"), bytes: requiredNumberColumn(row, "bytes") };
}

export function placementPage(rows: readonly StoragePlacementRow[], limit: number): StoragePlacementPage {
  const page = request<StoragePlacementPage | { column: string }>({
    op: "placementPage",
    rows: rows.map((row) => ({ attachmentId: row.attachment_id, ownerId: row.owner_id, createdAt: row.created_at })),
    limit,
  });
  if ("column" in page) return invalidColumn(page.column);
  return { placements: page.placements, nextId: page.nextId };
}

export const storagePlacementPage = (db: DatabaseSync, afterId: string, limit = STORAGE_PLACEMENT_PAGE) =>
  placementPage(readQuery(db, "storageUsageQueries.storagePlacementPage").rows(afterId, limit), limit);
