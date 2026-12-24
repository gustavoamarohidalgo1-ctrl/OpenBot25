import type { ChannelMemory } from "@openbot/contracts/ipc";
import type { MemoryStore } from "./memory-store";
import { operations } from "./memory-store-native";
import { requireNative } from "./native-request";
import type { OpenBotDatabase } from "./openbot-database";
import { databaseMethods } from "./rust-stores";

export interface ChannelMemoryStore extends MemoryStore<ChannelMemory> {
  saveAutomatic(
    channelId: string,
    input: { readonly text: string; readonly sourceTurnId: string; readonly commandId: string },
  ): ChannelMemory;
}

export const channelMemoryStore = (database: OpenBotDatabase): ChannelMemoryStore =>
  databaseMethods("memories", database, "channel");

const folded = (text: string): string => requireNative(operations.foldMemoryTextNative(text.normalize("NFKC")));

export function deleteMemoryByText(store: ChannelMemoryStore, channelId: string, text: string): boolean {
  const wanted = text.trim();
  const memories = store.list(channelId);
  const similar = () => {
    const index = requireNative(
      operations.onlySimilarIndexNative(
        folded(wanted),
        memories.map((memory) => folded(memory.text)),
      ),
    );
    return index === null ? undefined : memories[index];
  };
  const found =
    memories.find((memory) => memory.text === wanted) ??
    memories.find((memory) => memory.text.toLowerCase() === wanted.toLowerCase()) ??
    similar();
  return found ? store.delete(channelId, found.id) : false;
}
