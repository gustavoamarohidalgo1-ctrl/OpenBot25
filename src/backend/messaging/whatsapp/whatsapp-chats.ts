import type { MenuPost, MessageKeyFacts, RecentMessage } from "./whatsapp-chats-types";

export type { MessageKeyFacts } from "./whatsapp-chats-types";

import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { WAMessage } from "@openbot/whatsapp/baileys";
import { bridgeValue } from "../../rust-backend";
import { type AuthoredEntry, matchesHistoryFilter } from "../messaging-history-store";
import type { ContextEntry, HistoryFilter, InboundFile } from "../messaging-types";
import type { WhatsAppArchive } from "./whatsapp-archive";

type WhatsAppChatsStatePayload = {
  instance?: number;
  key?: string;
  value?: string | null | undefined | MenuPost | MessageKeyFacts;
  entry?: RecentMessage;
  chatJid?: string;
  threadKey?: string | null;
  afterId?: string | null;
  beforeId?: string;
  messageId?: string;
  authorId?: string;
  text?: string;
  limit?: number;
  matches?: boolean[];
};

const releaseChatsStates = new FinalizationRegistry<number>((instance) => {
  try {
    bridgeValue({ op: "whatsappChatsState.drop", instance });
  } catch {
    return;
  }
});

function callChatsState<T>(op: string, payload: WhatsAppChatsStatePayload): T {
  const encoded = JSON.parse(JSON.stringify({ op, ...payload }));
  if (!isDynamicRecord(encoded)) throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(bridgeValue(encoded)));
}

function createChatsState(owner: WhatsAppChatState): number {
  const created = bridgeValue({ op: "whatsappChatsState.create" });
  if (!isDynamicRecord(created) || typeof created.instance !== "number")
    throw new Error("Native operation is unavailable.");
  releaseChatsStates.register(owner, created.instance);
  return created.instance;
}

export class WhatsAppChatState {
  readonly #state = createChatsState(this);
  readonly #media = new Map<string, WAMessage>();
  #archive: WhatsAppArchive | null = null;
  attach(archive: WhatsAppArchive): void {
    if (this.#archive?.connectionId === archive.connectionId) return;
    this.#archive?.close();
    this.#archive = archive;
  }
  detach(): void {
    this.#archive?.close();
    this.#archive = null;
  }
  name(key: string): string | null {
    return callChatsState<string | null>("whatsappChatsState.nameGet", { instance: this.#state, key });
  }
  rememberName(key: string, value: string | null | undefined): void {
    callChatsState<null>("whatsappChatsState.nameSet", { instance: this.#state, key, value: value ?? null });
  }
  groupName(key: string): string | null {
    return callChatsState<string | null>("whatsappChatsState.groupNameGet", { instance: this.#state, key });
  }
  rememberGroup(key: string, value: string | null | undefined): void {
    callChatsState<null>("whatsappChatsState.groupNameSet", { instance: this.#state, key, value: value ?? null });
  }
  rememberMessage(entry: RecentMessage): void {
    const file = entry.files?.[0];
    this.#archive?.save(
      entry.chatJid,
      entry.threadKey,
      entry.authorId,
      toContextEntry(entry),
      file ? this.media(file.id) : null,
    );
    callChatsState<boolean>("whatsappChatsState.rememberMessage", { instance: this.#state, entry });
  }
  history(chatJid: string, threadKey: string, afterId: string | null, beforeId: string): ContextEntry[] {
    if (this.#archive) return this.#archive.between(chatJid, threadKey, afterId, beforeId);
    return callChatsState<ContextEntry[]>("whatsappChatsState.historyEntries", {
      instance: this.#state,
      chatJid,
      threadKey,
      afterId,
      beforeId,
    });
  }
  recent(chatJid: string, threadKey: string | null, limit: number, filter: HistoryFilter = {}): AuthoredEntry[] {
    if (this.#archive) return this.#archive.recent(chatJid, threadKey, limit, filter);
    const snapshot = callChatsState<RecentMessage[]>("whatsappChatsState.recentSnapshot", { instance: this.#state });
    const matches = snapshot.map((entry) => matchesHistoryFilter(entry, filter));
    return callChatsState<AuthoredEntry[]>("whatsappChatsState.selectRecent", {
      instance: this.#state,
      chatJid,
      threadKey,
      limit,
      matches,
    });
  }
  rememberKey(key: string, value: MessageKeyFacts): void {
    callChatsState<null>("whatsappChatsState.keyRemember", { instance: this.#state, key, value });
  }
  keyOf(key: string): MessageKeyFacts | null {
    return callChatsState<MessageKeyFacts | null>("whatsappChatsState.keyGet", { instance: this.#state, key });
  }
  rememberMedia(key: string, value: WAMessage): void {
    const evicted = callChatsState<string[]>("whatsappChatsState.mediaTrack", { instance: this.#state, key });
    this.#media.delete(key);
    this.#media.set(key, value);
    for (const removed of evicted) this.#media.delete(removed);
  }
  media(key: string): WAMessage | null {
    return this.#media.get(key) ?? null;
  }
  async savedFile(file: InboundFile): Promise<string | null> {
    return (await this.#archive?.savedFile(file)) ?? null;
  }
  forgetMessage(chatJid: string, messageId: string, authorId: string): void {
    callChatsState<boolean>("whatsappChatsState.forgetMessage", {
      instance: this.#state,
      chatJid,
      messageId,
      authorId,
    });
    this.#archive?.forget(chatJid, messageId, authorId);
  }
  editMessage(chatJid: string, messageId: string, authorId: string, text: string): void {
    callChatsState<boolean>("whatsappChatsState.editMessage", {
      instance: this.#state,
      chatJid,
      messageId,
      authorId,
      text,
    });
    this.#archive?.edit(chatJid, messageId, authorId, text);
  }
  rememberMenu(key: string, value: MenuPost): void {
    callChatsState<null>("whatsappChatsState.menuRemember", { instance: this.#state, key, value });
  }
  snapshot(): { menus: Array<[string, MenuPost]> } {
    return {
      menus: callChatsState<Array<[string, MenuPost]>>("whatsappChatsState.menuSnapshot", { instance: this.#state }),
    };
  }
  menu(key: string): MenuPost | null {
    return callChatsState<MenuPost | null>("whatsappChatsState.menuGet", { instance: this.#state, key });
  }
  latestMenu(chatJid: string, threadKey: string): { messageId: string; menu: MenuPost } | null {
    return callChatsState<{ messageId: string; menu: MenuPost } | null>("whatsappChatsState.latestMenu", {
      instance: this.#state,
      chatJid,
      threadKey,
    });
  }
  forgetMenu(key: string): void {
    callChatsState<null>("whatsappChatsState.menuForget", { instance: this.#state, key });
  }
}

const toContextEntry = ({
  chatJid: _chat,
  threadKey: _thread,
  authorId: _author,
  ...entry
}: RecentMessage): ContextEntry => entry;
