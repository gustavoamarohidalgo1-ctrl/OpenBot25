import { randomUUID } from "node:crypto";
import type { OpenBotDatabase } from "../src/backend/openbot-database";
import { databaseMethods } from "../src/backend/rust-stores";

interface FileRow {
  id: string;
  name: string;
  path: string;
}

interface MessageRow {
  id: string;
  sender: {
    kind: string;
    agentId?: string;
    routineId?: string;
    runId?: string;
    routineName?: string;
    scheduledFor?: string;
  };
  text: string;
  replyToMessageId: string | null;
  createdAt: string;
  attachments: FileRow[];
}

interface DeliveryRow {
  id: string;
  messageId: string;
  recipientAgentId: string;
  status: string;
  turnId: string | null;
  error: string | null;
  createdAt: string;
}

interface GeneratedRow extends FileRow {
  size: number;
  kind: string;
  mimeType: string;
  previewKind: string;
  previewUrl: string | null;
  sha256: string;
}

interface ReactionRow {
  agentId: string;
  messageId: string;
  emoji: string;
  actor: { kind: "user" } | { kind: "agent"; agentId: string };
  updatedAt: string;
}

export interface MailboxRows {
  messages: MessageRow[];
  deliveries: DeliveryRow[];
  drafts: (FileRow & { createdAt: string })[];
  generatedAttachments: GeneratedRow[];
  pausedAgentIds: string[];
  idempotency: Record<string, string>;
  reactions: ReactionRow[];
}

export interface MailboxRowChanges {
  messages: readonly string[];
  deliveries: readonly string[];
  drafts: readonly string[];
  generated: readonly string[];
  reactions: readonly string[];
  savedKeys: Readonly<Record<string, string>>;
  deletedKeys: readonly string[];
}

export interface MailboxRowsWrite {
  readonly commandId?: string;
  readonly eventType: string;
  readonly rows: MailboxRows;
  readonly changes?: Partial<MailboxRowChanges>;
  readonly fileDeletions?: readonly string[];
}

interface Operations {
  savedRows(): MailboxRows | null;
  saveRows(
    commandId: string,
    eventType: string,
    rows: MailboxRows,
    changes: MailboxRowChanges | null,
    fileDeletions: readonly string[],
  ): boolean;
}

const NO_CHANGES: MailboxRowChanges = {
  messages: [],
  deliveries: [],
  drafts: [],
  generated: [],
  reactions: [],
  savedKeys: {},
  deletedKeys: [],
};

const operations = (database: OpenBotDatabase) => databaseMethods<Operations>("mailbox", database);

export const mailboxRows = (extra: Partial<MailboxRows> = {}): MailboxRows => ({
  messages: [],
  deliveries: [],
  drafts: [],
  generatedAttachments: [],
  pausedAgentIds: [],
  idempotency: {},
  reactions: [],
  ...extra,
});

export const savedMailboxRows = (database: OpenBotDatabase): MailboxRows | null => operations(database).savedRows();

export function saveMailboxRows(database: OpenBotDatabase, write: MailboxRowsWrite): boolean {
  const { commandId = `mailbox:${write.eventType}:${randomUUID()}`, eventType, rows, fileDeletions = [] } = write;
  const changes = write.changes ? { ...NO_CHANGES, ...write.changes } : null;
  return operations(database).saveRows(commandId, eventType, rows, changes, fileDeletions);
}
