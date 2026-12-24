import { createNativeRequest, requireNative } from "../native-request";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods } from "../rust-stores";
import type { ContextEntry, HistoryFilter } from "./messaging-types";

const native = createNativeRequest("openbot_messaging_history_store", "utf8_growing");

export interface ThreadedEntry extends ContextEntry {
  threadKey: string;
}

export interface AuthoredEntry extends ContextEntry {
  authorId: string;
}

interface NewEntry extends Pick<ContextEntry, "id" | "authorName" | "text" | "sentAt"> {
  filesJson: string;
}

type Channel = [connectionId: string, platformChannelId: string];
type Message = [...Channel, messageId: string];
type Position = [...Channel, threadKey: string, authorId: string];

export interface MessagingHistoryStore {
  save(...input: [...Position, entry: ContextEntry, now: string]): boolean;
  between(...input: [...Channel, threadKey: string, afterId: string | null, beforeId: string]): ContextEntry[];
  latest(...input: [...Channel, limit: number]): ThreadedEntry[];
  recent(...input: [...Channel, threadKey: string | null, limit: number, filter?: HistoryFilter]): AuthoredEntry[];
  saveFilePath(...input: [...Message, fileId: string, path: string, size: number]): boolean;
  savedFile(...input: [...Message, fileId: string]): string | null;
  prune(before: string): string[];
  forgetMessage(...input: [...Message, authorId: string]): string[];
  editMessage(...input: [...Message, authorId: string, text: string]): void;
  trimFiles(connectionId: string, limit: number): string[];
  forget(connectionId: string): string[];
}

interface HistoryRows extends Omit<MessagingHistoryStore, "save"> {
  save(...input: [...Position, entry: NewEntry, now: string]): boolean;
}

export function messagingHistoryStore(database: Pick<OpenBotDatabase, "connection">): MessagingHistoryStore {
  const rows = databaseMethods<HistoryRows>("history.messaging", database);
  return Object.assign(Object.create(rows), {
    save: (
      ...[connectionId, channelId, threadKey, authorId, entry, now]: Parameters<MessagingHistoryStore["save"]>
    ) => {
      const { files, ...message } = entry;
      const filesJson = JSON.stringify(files ?? []);
      return rows.save(connectionId, channelId, threadKey, authorId, { ...message, filesJson }, now);
    },
  });
}

export function matchesHistoryFilter(entry: ContextEntry, { before, query }: HistoryFilter): boolean {
  const filter = { before: before ?? null, query: query ?? null };
  return requireNative(native.select("boolean", { op: "matchesHistoryFilter", entry, filter }, "matches"));
}
