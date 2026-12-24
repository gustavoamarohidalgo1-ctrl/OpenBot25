import type { DatabaseSync } from "node:sqlite";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES } from "@openbot/contracts/agent-memory-context";
import type { MemoryEntry } from "@openbot/contracts/ipc";

import { readColumns, requiredStringColumn } from "./database/database-rows";
import { prepareMutation } from "./database/mutation";
import { readQuery } from "./database/read-query";
import { nativeCall } from "./native-request";

const memorySelection = nativeCall("openbot_native_agent_memory_selection_v1");

export function planAgentMemorySelection(
  entries: readonly {
    readonly memory: Pick<MemoryEntry, "id" | "text" | "origin">;
    readonly userControlled: boolean;
    readonly essential: boolean;
  }[],
  budgetBytes: number = AGENT_MEMORY_CONTEXT_BUDGET_BYTES,
) {
  return memorySelection<{ updates: { id: string; inclusion: "essential" | "searchable" }[] }>({
    op: "planSelection",
    budgetBytes,
    entries: entries.map(({ memory: { id, text, origin }, userControlled, essential }) => ({
      id,
      text,
      origin,
      userControlled,
      essential,
    })),
  }).updates;
}

export function initializeAgentMemorySelection(db: DatabaseSync, agentId: string): void {
  const rows = readQuery(db, "agentMemorySelection.initializeAgentMemorySelection").rows(agentId);
  const entries = rows.map((row) => {
    const origin = requiredStringColumn(row, "origin");
    if (origin !== "manual" && origin !== "automatic") throw new Error("Invalid memory origin.");
    const memory: Pick<MemoryEntry, "id" | "text" | "origin"> = {
      ...readColumns(row, "columns.memory"),
      origin,
    };
    return { memory, userControlled: row.user_controlled === 1, essential: row.inclusion === "essential" };
  });
  const statement = prepareMutation(db, "agentMemorySelection.upsertAgentMemorySelections");
  for (const update of planAgentMemorySelection(entries)) {
    statement.run(update.id, update.inclusion);
  }
}
