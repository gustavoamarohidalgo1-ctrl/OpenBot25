import type { NativeRecord } from "../native-protocol-types";

export type StorageThread = NativeRecord<"StorageThread">;
export type StorageThreadSize = NativeRecord<"StorageThreadSize">;
export type StoragePlacement = NativeRecord<"StoragePlacement">;
export interface StoragePlacementPage {
  placements: StoragePlacement[];
  nextId: string | null;
}
export interface StoragePlacementRow {
  attachment_id?: unknown;
  owner_id?: unknown;
  created_at?: unknown;
}
