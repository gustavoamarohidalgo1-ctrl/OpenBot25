import type { AttachmentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import { Effect, Schema } from "effect";
import { type AgentThreadStore, messageCopies, type StoredHistoryThread } from "./agent-threads/agent-thread-store";
import { decodeConversationMessageJson } from "./database/database-rows";
import type { MailboxStore } from "./mailbox-store";
import type { OpenBotDatabase } from "./openbot-database";

export const HISTORY_IMPORTED_EVENT = "thread.history-imported";
const IMPORT_BATCH = 200;

export interface HistoryThread extends Omit<StoredHistoryThread, "messages"> {
  messages: ConversationMessage[];
  preview?: string;
}

export interface HistoryFile {
  path: string;
  name: string;
  mimeType: string;
}

export interface ImportHistoryThreadInput {
  agentId: string;
  thread: HistoryThread;
  files: ReadonlyMap<string, HistoryFile>;
  agentIds: ReadonlyMap<string, string>;
  routineIds: ReadonlyMap<string, string>;
  runIds: ReadonlyMap<string, string>;
}

interface AgentHistoryTransferOptions {
  database: OpenBotDatabase;
  threads: AgentThreadStore;
  mailbox: Pick<
    MailboxStore,
    "resolveAttachment" | "stageGeneratedCopy" | "persistGeneratedAttachmentsWith" | "discardStagedGeneratedAttachments"
  >;
  mainThread(agentId: string): string;
  registerTaskThread(agentId: string, threadId: string): void;
}

export class AgentHistoryTransferFailed extends Schema.TaggedError<AgentHistoryTransferFailed>()(
  "AgentHistoryTransferFailed",
  { cause: Schema.Defect() },
) {}

export const messageFiles = ({ attachments = [], voiceRecording }: ConversationMessage): AttachmentSummary[] =>
  voiceRecording ? [...attachments, voiceRecording] : attachments;

const failed = ({ cause }: { readonly cause: unknown }) => new AgentHistoryTransferFailed({ cause });

const stored = <A>(work: () => A) =>
  Effect.try({ try: work, catch: (cause) => new AgentHistoryTransferFailed({ cause }) });

export class AgentHistoryTransfer {
  readonly #options: AgentHistoryTransferOptions;

  constructor(options: AgentHistoryTransferOptions) {
    this.#options = options;
  }

  readThreads(agentId: string, mainThreadId: string | null): HistoryThread[] {
    return this.#options.threads.history(agentId, mainThreadId).map((thread) => ({
      ...thread,
      messages: thread.messages.map(decodeConversationMessageJson),
    }));
  }

  readonly resolveFile = Effect.fn("AgentHistoryTransfer.resolveFile")(function* (
    this: AgentHistoryTransfer,
    attachmentId: string,
  ) {
    return yield* this.#options.mailbox.resolveAttachment(attachmentId).pipe(Effect.mapError(failed));
  });

  readonly importThread = Effect.fn("AgentHistoryTransfer.importThread")(function* (
    this: AgentHistoryTransfer,
    input: ImportHistoryThreadInput,
  ) {
    const { agentId, thread } = input;
    const { database, mailbox } = this.#options;
    const threadId = yield* stored(() => this.#targetThread(input));
    const messages = messageCopies.importedMessages(
      thread.messages,
      Object.fromEntries(input.agentIds),
      Object.fromEntries(input.routineIds),
      Object.fromEntries(input.runIds),
    );
    for (let start = 0; start < messages.length; start += IMPORT_BATCH) {
      const batch = messages.slice(start, start + IMPORT_BATCH);
      const staged: string[] = [];
      yield* Effect.gen(function* () {
        const copies: Record<string, AttachmentSummary> = {};
        for (const { id } of batch.flatMap(messageFiles)) {
          const file = input.files.get(id);
          if (!file || Object.hasOwn(copies, id)) continue;
          const copy = yield* mailbox
            .stageGeneratedCopy({ ...file, sourcePath: file.path, ownerAgentId: agentId, ownerThreadId: threadId })
            .pipe(Effect.mapError(failed));
          staged.push(copy.id);
          copies[id] = copy;
        }
        const changedMessages = messageCopies.withFiles(batch, copies);
        yield* stored(() =>
          mailbox.persistGeneratedAttachmentsWith(staged, "attachment.history-imported", () =>
            database.persistConversationChanges({
              agentId,
              threadId,
              activeTurnId: null,
              changedMessages,
              eventType: HISTORY_IMPORTED_EVENT,
            }),
          ),
        );
      }).pipe(Effect.onError(() => mailbox.discardStagedGeneratedAttachments(staged).pipe(Effect.ignore)));
    }
    return { threadId, lastMessageId: messages.at(-1)?.id ?? null };
  });

  #targetThread({ agentId, thread, routineIds }: ImportHistoryThreadInput): string {
    const options = this.#options;
    if (thread.main) return options.mainThread(agentId);
    const { origin, title } = thread;
    const routineId = thread.routineId ? routineIds.get(thread.routineId) : undefined;
    const titleSource = thread.titleSource === "auto" ? "auto" : "agent";
    const { taskId, threadId } = options.threads.create({ agentId, origin, title, titleSource, routineId });
    if (thread.titleSource === "user") options.threads.rename(threadId, title);
    if (thread.archived) options.threads.close(taskId);
    options.registerTaskThread(agentId, threadId);
    return threadId;
  }
}
