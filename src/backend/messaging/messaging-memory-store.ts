import type { MemoryEntry } from "@openbot/contracts/ipc";
import type { MemoryStore } from "../memory-store";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods } from "../rust-stores";

export interface MessagingMemoryStore extends MemoryStore {
  saveAutomatic(
    connectionId: string,
    input: {
      readonly text: string;
      readonly memoryId?: string;
      readonly sourceTurnId: string;
      readonly commandId: string;
    },
  ): MemoryEntry;
}

export const messagingMemoryStore = (database: OpenBotDatabase): MessagingMemoryStore =>
  databaseMethods("memories", database, "messaging");
