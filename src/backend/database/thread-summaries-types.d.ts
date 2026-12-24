import type { NativeRecord } from "../native-protocol-types";

export type StoredThreadSummary = NativeRecord<"StoredThreadSummary">;
export type PreparedSaveThreadSummary = NativeRecord<"PreparedSaveThreadSummary", [StoredThreadSummary]>;
