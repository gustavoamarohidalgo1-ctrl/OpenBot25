import type { NativeRecord } from "../native-protocol-types";
import { databaseRequest } from "../native-process-reply";
import type { ProviderHistoryNativeSource } from "./provider-history-native-types";
import {
  type ProviderHistoryStagedItem,
  type ProviderHistoryStagedTurnPage,
  type ProviderHistoryTurnCursor,
  providerHistoryStagedLimit,
} from "./provider-history-store";

const read = <R, T>(
  source: ProviderHistoryNativeSource,
  request: { limit?: number; [field: string]: unknown },
  decode: (result: R) => T,
) =>
  databaseRequest(
    source,
    "provider history read",
    { ...request, project: true, limit: providerHistoryStagedLimit(request.limit) },
    decode,
    64,
  );

export const readProviderHistoryStagedTurnPageInNativeProcess = (
  source: ProviderHistoryNativeSource,
  sessionId: string,
  { after, limit }: { after?: ProviderHistoryTurnCursor; limit?: number } = {},
) =>
  read(
    source,
    {
      operation: "turns",
      sessionId,
      after: after !== undefined,
      afterStartedAt: after?.startedAt,
      afterTurnId: after?.turnId,
      limit,
    },
    (page: ProviderHistoryStagedTurnPage) => page,
  );

export const readProviderHistoryStagedItemsInNativeProcess = (
  source: ProviderHistoryNativeSource,
  query: NativeRecord<"StagedProviderHistoryQuery">,
) =>
  read(source, { operation: "items", ...query }, ({ items }: { items: ProviderHistoryStagedItem[] }) => items);
