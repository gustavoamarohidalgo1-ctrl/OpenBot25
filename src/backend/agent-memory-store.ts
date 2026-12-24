import type {
  AgentMemory,
  AgentMemorySelection,
  AgentMemorySelectionChange,
  AgentMemorySelectionState,
} from "@openbot/contracts/ipc";
import type {
  AgentMemoryListPage,
  AgentMemorySearchResult,
  SaveAutomaticMemoryInput,
} from "./agent-memory-store-types";
import type { MemoryStore } from "./memory-store";
import type { OpenBotDatabase } from "./openbot-database";
import { databaseMethods, isStoreRefusal } from "./rust-stores";

export type { AgentMemoryListPage, AgentMemorySearchResult } from "./agent-memory-store-types";

export interface AgentMemoryStore extends MemoryStore<AgentMemory> {
  createManual(agentId: string, text: string, limit?: number): AgentMemory;
  saveAutomatic(
    agentId: string,
    input: Omit<SaveAutomaticMemoryInput, "agentId"> & { readonly limit?: number },
  ): AgentMemory | null;
  duplicate(fromAgentId: string, toAgentId: string): AgentMemory[];
  forSites(agentId: string, sites: readonly string[], limit?: number): AgentMemory[];
  listSelections(agentId: string): AgentMemorySelection[];
  getSelection(agentId: string, memoryId: string): AgentMemorySelection | null;
  selectionState(agentId: string): AgentMemorySelectionState;
  setInclusions(
    agentId: string,
    changes: readonly AgentMemorySelectionChange[],
    actor: "user" | "agent",
  ): AgentMemorySelectionState;
  initializeSelection(agentId: string): void;
  search(agentId: string, query: string, limit?: number): AgentMemorySearchResult;
  listPage(agentId: string, after?: string | null): AgentMemoryListPage;
}

export const agentMemoryStore = (database: OpenBotDatabase): AgentMemoryStore =>
  databaseMethods("memories", database, "agent");

export const isMemorySelectionError = (error: unknown) => isStoreRefusal(error, "memorySelection");
