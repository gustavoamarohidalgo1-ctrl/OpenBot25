import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../native-request";
import type { ProviderHistoryFragment } from "../provider-history";
import type {
  ProviderHistoryImportState,
  ProviderHistoryStagedItem,
  ProviderHistoryStagedTurnPage,
  ProviderHistoryTurnCursor,
} from "./provider-history-store-types";

type HistoryFragment = Pick<ProviderHistoryFragment, "turnId" | "status" | "startedAt" | "complete" | "itemOffset"> & {
  items: { id?: string; kind: string; json: string }[];
};
type FragmentContext = Pick<ProviderHistoryImportState, "state"> & {
  prior: DynamicRecord | null;
  maxIndex: number | null;
  compacted: boolean;
  hasCursor: boolean;
};
type FragmentPlan = Record<"changed" | "turnImported" | "rewroteItems", boolean> & {
  state: "active" | "complete" | null;
  writes: { key: string; index: number; position: number; deferredMerge: boolean; merged: string | null }[];
};
type StagingQuery =
  | { op: "turnQuery"; after: ProviderHistoryTurnCursor | undefined }
  | { op: "itemQuery"; pendingOnly: boolean | undefined; afterIndex: number | undefined };

export const callNative = nativeAdapter("database/provider-history-store");
export const operations = callNative.api;

const document = <T,>(request: object): T => JSON.parse(callNative.read<{ json: string }>(request).json);

export const historyFragment = (fragment: ProviderHistoryFragment) =>
  document<HistoryFragment>({ op: "historyFragment", fragment });
export const planFragmentNative = (
  fragment: HistoryFragment,
  context: FragmentContext,
  previous: readonly (DynamicRecord | null)[],
) => document<FragmentPlan>({ op: "planFragmentDocument", fragment, context, previous });
export const mergeFragmentItemNative = (previous: string, incoming: string) =>
  callNative.read<{ value: string }>({ op: "mergeFragmentItemDocument", previous, incoming }).value;
export const stagingQueryNative = (query: StagingQuery) =>
  document<{ predicate: string; params: (string | number)[] }>(query);
export const turnPageNative = (rows: readonly DynamicRecord[], limit?: number) =>
  callNative.read<ProviderHistoryStagedTurnPage>({ op: "turnPage", rows, limit: limit ?? null });
export const stagedItemsNative = (rows: readonly DynamicRecord[]): ProviderHistoryStagedItem[] | undefined =>
  callNative.decode("stagedItemsNative", { op: "stagedItems", rows });
