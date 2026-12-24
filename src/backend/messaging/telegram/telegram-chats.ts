import { createOpenBotLogger } from "@openbot/logging";
import type { ThreadedEntry } from "../messaging-history-store";
import type { ContextEntry, HistoryFilter } from "../messaging-types";
import type { TelegramArchive, TelegramMessage } from "./telegram-chats-types";

const logger = createOpenBotLogger("telegram");
const RECENT_MESSAGES = 200;
const THREAD_ENTRIES = 2_000;
const ARCHIVE_FAILURES = {
  restore: "The saved Telegram messages could not be read.",
  save: "A Telegram message could not be saved.",
} as const;

function archived<T>(action: keyof typeof ARCHIVE_FAILURES, operation: () => T): T | null {
  try {
    return operation();
  } catch (cause) {
    logger.warn(ARCHIVE_FAILURES[action], { cause: cause instanceof Error ? cause.name : "unknown" });
    return null;
  }
}

export class TelegramChatState {
  readonly #names = new Map<string, string>();
  readonly #threads = new Map<number, string>();
  readonly #recent: ThreadedEntry[] = [];
  #archive: TelegramArchive | null = null;

  constructor(
    public title: string,
    public botUsername: string,
  ) {}

  name(userId: string): string | null {
    return this.#names.get(userId) ?? null;
  }

  rememberName(userId: string, name: string): void {
    if (name) this.#names.set(userId, name);
  }

  threadOf(messageId: number): string | null {
    return this.#threads.get(messageId) ?? null;
  }

  rememberThread(messageId: number, threadKey: string): void {
    this.#threads.delete(messageId);
    this.#threads.set(messageId, threadKey);
    const [oldest] = this.#threads.keys();
    if (this.#threads.size > THREAD_ENTRIES && oldest !== undefined) this.#threads.delete(oldest);
  }

  attach(archive: TelegramArchive): void {
    this.#archive = archive;
    const saved = archived("restore", () =>
      archive.store.latest(archive.connectionId, archive.chatId, RECENT_MESSAGES),
    );
    if (!saved) return;
    this.#recent.length = 0;
    for (const message of saved) {
      this.#keep(message);
      this.rememberThread(Number(message.id), message.threadKey);
    }
  }

  rememberMessage({ authorId, ...message }: TelegramMessage): void {
    const archive = this.#archive;
    if (!this.#keep(message) || !archive) return;
    const { connectionId, chatId, store } = archive;
    archived("save", () =>
      store.save(connectionId, chatId, message.threadKey, authorId, message, new Date().toISOString()),
    );
  }

  #keep(message: ThreadedEntry): boolean {
    if (this.#recent.some((entry) => entry.id === message.id)) return false;
    this.#recent.push(message);
    this.#recent.sort((left, right) => Number(left.id) - Number(right.id));
    if (this.#recent.length > RECENT_MESSAGES) this.#recent.shift();
    return true;
  }

  recentEntries(): ThreadedEntry[] {
    return [...this.#recent];
  }

  get searchesHistory(): boolean {
    return this.#archive !== null;
  }

  recentFromArchive(threadKey: string | null, limit: number, filter: HistoryFilter): ContextEntry[] | null {
    const archive = this.#archive;
    return (
      archive &&
      archived("restore", () => archive.store.recent(archive.connectionId, archive.chatId, threadKey, limit, filter))
    );
  }
}

export class TelegramChats {
  readonly #chats = new Map<string, TelegramChatState>();

  get(botId: string, chatId: string, title: string, botUsername: string): TelegramChatState {
    const key = `${botId}:${chatId}`;
    const chat = this.#chats.get(key) ?? new TelegramChatState(title, botUsername);
    if (botUsername) chat.botUsername = botUsername;
    this.#chats.set(key, chat);
    return chat;
  }
}
