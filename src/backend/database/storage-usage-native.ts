import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { databaseRequest } from "../native-process-reply";
import { readColumns, requiredStringColumn } from "./database-rows";
import type { StorageUsageNativeSource } from "./storage-usage-native-types";
import { placementPage, STORAGE_PLACEMENT_PAGE, type StoragePlacementRow } from "./storage-usage-queries";
export type { StorageUsageNativeSource } from "./storage-usage-native-types";

const OPERATION = "storage usage";
const OUTPUT_LIMIT_MIB = 64;

export const readStorageThreadsInNativeProcess = (source: StorageUsageNativeSource, agentId?: string) =>
  databaseRequest(
    source,
    OPERATION,
    { operation: "threads", agentId },
    ({ threads, sizes }: Record<"threads" | "sizes", DynamicRecord[]>) => ({
      threads: threads.map((row) => readColumns(row, "columns.threads")),
      sizes: new Map(sizes.map((row) => [requiredStringColumn(row, "thread_id"), readColumns(row, "columns.sizes")])),
    }),
    OUTPUT_LIMIT_MIB,
  );

export const readStoragePlacementPageInNativeProcess = (
  source: StorageUsageNativeSource,
  afterId: string,
  limit = STORAGE_PLACEMENT_PAGE,
) =>
  databaseRequest(
    source,
    OPERATION,
    { operation: "placementPage", afterId, limit },
    ({ rows }: { rows: StoragePlacementRow[] }) => placementPage(rows, limit),
    OUTPUT_LIMIT_MIB,
  );
