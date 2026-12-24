import type { DatabaseSync } from "node:sqlite";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { databaseRequest } from "../native-process-reply";
import type { NativeRecord } from "../native-protocol-types";
import { nativeJson } from "../native-request";
import type { ThreadItem } from "../protocol";
import type { ProviderHistoryFragment } from "../provider-history";
import { databaseMethods } from "../rust-stores";

export type ProviderHistorySessionInput = NativeRecord<"ProviderHistorySessionInput">;

export interface ProviderHistoryImportState extends ProviderHistorySessionInput {
  cursor: unknown | null;
  state: "pending" | "active" | "complete" | "failed";
  createdAt: string;
  updatedAt: string;
}

export type ProviderHistoryCompactionBatch = NativeRecord<"ProviderHistoryCompactionBatch">;
export type ProviderHistoryTurnCursor = NativeRecord<"ProviderHistoryTurnCursor">;
export type ProviderHistoryStagedItem = NativeRecord<"ProviderHistoryStagedItem", [ThreadItem]>;
export type ProviderHistoryItemQuery = NativeRecord<"ProviderHistoryStoreReadStagedItemsInput">;

export interface ProviderHistoryStagedTurnPage {
  turns: NativeRecord<"ProviderHistoryStagedTurn">[];
  nextCursor: ProviderHistoryTurnCursor | null;
}

export interface ProviderHistoryTurnPageInput {
  after?: ProviderHistoryTurnCursor;
  limit?: number;
}

interface ProviderHistorySessionFragment {
  sessionId: string;
  fragment: ProviderHistoryFragment;
}

export interface ProviderHistoryStageInput extends ProviderHistorySessionFragment {
  cursor?: ProviderHistoryImportState["cursor"];
}

export type ProviderHistoryStaged = NativeRecord<"ProviderHistoryImportDatabaseStageProviderHistoryFragment">;

export interface ProviderHistoryStore {
  ensure(session: ProviderHistorySessionInput): ProviderHistoryImportState;
  read(sessionId: string): ProviderHistoryImportState | null;
  stage(input: ProviderHistoryStageInput): ProviderHistoryImportState & ProviderHistoryStaged;
  markState(
    sessionId: string,
    state: ProviderHistoryImportState["state"],
    ...cursor: [ProviderHistoryImportState["cursor"]?]
  ): void;
  stagedTurns(sessionId: string, page: ProviderHistoryTurnPageInput): ProviderHistoryStagedTurnPage;
  stagedItems(query: ProviderHistoryItemQuery): ProviderHistoryStagedItem[];
  markItemsThrough(sessionId: string, turnId: string, itemIndex: number): void;
  markTurn(sessionId: string, turnId: string): void;
  compactTurn(sessionId: string, turnId: string): void;
  compact(afterRowId: number): ProviderHistoryCompactionBatch;
  dropCompacted(sessionId: string, turnId: string): void;
  session(provider: string, externalSessionId: string): { sessionId: string; state: string } | null;
  appendSession(provider: string, externalSessionId: string): string;
  resumeKey(sessionId: string, state: string, createdAt: string): string | null;
  liveTurn(provider: string, threadId: string, turnId: string, liveTurnId: string | undefined): string;
  hasStoredReport(threadId: string, turnIds: readonly string[]): boolean;
  storedTurnMessages(threadId: string, turnId: string, importedIds: readonly string[]): ConversationMessage[];
}

interface ProviderHistoryRows extends Omit<ProviderHistoryStore, "stage"> {
  stage(staged: string, ...cursor: [ProviderHistoryImportState["cursor"]?]): ReturnType<ProviderHistoryStore["stage"]>;
}

export const stagedText = (staged: ProviderHistorySessionFragment): string => nativeJson(staged);

export function providerHistoryStore(owner: { readonly connection: DatabaseSync }): ProviderHistoryStore {
  const rows = databaseMethods<ProviderHistoryRows>("history.imports", owner);
  return Object.assign(Object.create(rows), {
    stage: ({ cursor, ...staged }: ProviderHistoryStageInput) =>
      rows.stage(stagedText(staged), ...(cursor === undefined ? [] : [cursor])),
  });
}

type NativeSource = NativeRecord<"ProviderHistoryNativeSource">;

const read = <Result>(source: NativeSource, request: object) =>
  databaseRequest(source, "provider history read", request, (result: Result) => result, 64);

export const readStagedTurnsInNativeProcess = (
  source: NativeSource,
  sessionId: string,
  page: ProviderHistoryTurnPageInput = {},
) => read<ProviderHistoryStagedTurnPage>(source, { operation: "turns", sessionId, page });

export const readStagedItemsInNativeProcess = (source: NativeSource, query: ProviderHistoryItemQuery) =>
  read<ProviderHistoryStagedItem[]>(source, { operation: "items", query });
