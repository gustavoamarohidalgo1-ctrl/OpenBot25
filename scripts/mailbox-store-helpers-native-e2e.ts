import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type AttachmentSummary, type ConversationMessage, type ConversationReactionActor, isAttachmentSummary } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { StoredAttachment, StoredDraft } from "../src/backend/attachment-files";
import {
  type MessagingOrigin,
  keptDraftExpired,
  messageFiles,
  normalizeStoredState,
} from "../src/backend/mailbox-store";
import { operations as engineOperations } from "../src/backend/mailbox-store-native";

import { nativeInlineAdapter } from "../src/backend/native-request";

const callNativeObject = nativeInlineAdapter("agent-history-transfer", "openbot_native_agent_history_transfer_v1");

function messageFilesNative(message: ConversationMessage): AttachmentSummary[] | undefined {
  const result = callNativeObject({ op: "messageFiles", message });
  if (!result || !Array.isArray(result.files))
    return undefined;
  const files: AttachmentSummary[] = [];
  for (const file of result.files) {
    if (!isAttachmentSummary(file))
      return undefined;
    files.push(file);
  }
  return files;
}

const mailboxStoreOps = engineOperations;

type StoredMessage = { id: string };
type StoredDelivery = { id: string };
type ConversationIndexEntry = DynamicRecord;
function queueSaveHash(text: string, keepAttachmentIds: string[], attachmentDraftIds: string[]): string {
  const native = mailboxStoreOps.queueSaveHashNative({ text, keepAttachmentIds, attachmentDraftIds });
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function storedRowId(row: unknown): string | null {
  const native = mailboxStoreOps.storedRowIdNative(row);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function conversationEntry(
  message: StoredMessage,
  agentId: string,
  deliveriesByMessage: ReadonlyMap<string, StoredDelivery[]>,
): ConversationIndexEntry | undefined {
  const native = mailboxStoreOps.conversationEntryNative.from.document<ConversationIndexEntry>(
    "object",
    message,
    agentId,
    deliveriesByMessage.get(message.id) ?? [],
  );

  if (native !== undefined) return native ?? undefined;
  throw new Error("Native operation is unavailable.");
}

interface AttachmentShape {
  readonly id: string;
  readonly name: string;
  readonly size: number;
  readonly kind: "image" | "file";
  readonly mimeType: string;
  readonly previewKind: "image" | "pdf" | "text" | "none";
  readonly previewUrl: string;
  readonly path: string;
  readonly sha256: string;
}

interface PersonShape {
  readonly id: string;
  readonly sender: { readonly kind: "user" };
  readonly createdAt: string;
  readonly text: string;
  readonly attachments: AttachmentShape[];
  readonly replyToMessageId: null;
}

interface ReplyShape {
  readonly id: string;
  readonly author: "agent";
  readonly status: "completed";
  readonly sender: { readonly kind: "agent"; readonly agentId: string };
  readonly replyToMessageId: string;
  readonly expectsReply: false;
  readonly createdAt: string;
  readonly text: string;
  readonly attachments: AttachmentShape[];
}

interface ReactionShape {
  readonly agentId: string;
  readonly messageId: string;
  readonly emoji: string;
  readonly actor: { readonly kind: "user" } | { readonly kind: "agent"; readonly agentId: string };
  readonly updatedAt: string;
}

interface DeliveryShape {
  readonly id: string;
  readonly messageId: string;
  readonly recipientAgentId: string;
  readonly queueOrder: number;
  readonly status: "queued" | "completed";
  readonly turnId: null;
  readonly error: null;
  readonly createdAt: string;
}

interface StateShape {
  readonly version: 3;
  readonly pausedAgentIds: string[];
  readonly messages: PersonShape[];
  readonly deliveries: DeliveryShape[];
  readonly drafts: StoredDraft[];
  readonly generatedAttachments: AttachmentShape[];
  readonly idempotency: Record<string, string>;
  readonly reactions: ReactionShape[];
}

function answersSameRequest(
  first: { sender: { kind: "agent"; agentId: string } },
  second: { sender: { kind: "agent"; agentId: string } },
): boolean {
  const decided = mailboxStoreOps.answersSameRequestNative(first, second);
  if (decided !== undefined) return decided;
  throw new Error("Native operation is unavailable.");
}
function isStoredAttachment(value: unknown): value is StoredAttachment {
  const native = mailboxStoreOps.isStoredAttachmentNative(value);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function isStoredReactionActor(value: unknown): value is ConversationReactionActor {
  const native = mailboxStoreOps.isStoredReactionActorNative(value);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function isFinishedEditOutcomes(value: unknown): value is DynamicRecord {
  const native = mailboxStoreOps.isFinishedEditOutcomesNative(value);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function isMessagingOrigin(value: unknown): value is MessagingOrigin {
  const native = mailboxStoreOps.isMessagingOriginNative(value);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function toCurrentMailboxState(value: unknown): DynamicRecord | null {
  const native = mailboxStoreOps.toCurrentMailboxStateNative.from.document<DynamicRecord>(
    "object",
    value,
    INPUT_LIMITS.routineName,
    INPUT_LIMITS.accountName,
    INPUT_LIMITS.identifier,
  );
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "mailbox-store-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

const attachment: AttachmentShape = {
  id: "att-1",
  name: "photo.png",
  size: 1204,
  kind: "image",
  mimeType: "image/png",
  previewKind: "image",
  previewUrl: "https://example.com/photo.png",
  path: "/tmp/photo.png",
  sha256: "abc123",
};
push(
  results,
  "is-stored-attachment",
  mailboxStoreOps.isStoredAttachmentNative(attachment),
  isStoredAttachment(attachment),
);
push(
  results,
  "is-stored-attachment-bad",
  mailboxStoreOps.isStoredAttachmentNative({ id: "x" }),
  isStoredAttachment({ id: "x" }),
);

const origin = {
  linkId: "link-1",
  authorId: "user-9",
  authorName: "Ada",
  platformMessageId: "pm-1",
  mentioned: true,
  replyTo: { authorName: "Bo", text: "hi", sentAt: "2026-01-01T00:00:00Z" },
};
push(results, "is-messaging-origin", mailboxStoreOps.isMessagingOriginNative(origin), isMessagingOrigin(origin));

push(
  results,
  "reaction-actor-user",
  mailboxStoreOps.isStoredReactionActorNative({ kind: "user" }),
  isStoredReactionActor({ kind: "user" }),
);

push(
  results,
  "queue-save-hash",
  mailboxStoreOps.queueSaveHashNative({ text: "hello", keepAttachmentIds: ["a1"], attachmentDraftIds: [] }),
  queueSaveHash("hello", ["a1"], []),
);

const personMessage: PersonShape = {
  id: "m1",
  sender: { kind: "user" },
  createdAt: "2026-01-01T00:00:00.000Z",
  text: "hi",
  attachments: [],
  replyToMessageId: null,
};

const replyMessage: ReplyShape = {
  id: "m2",
  author: "agent",
  status: "completed",
  sender: { kind: "agent", agentId: "agent-a" },
  replyToMessageId: "m1",
  expectsReply: false,
  createdAt: "2026-01-01T00:01:00.000Z",
  text: "answer",
  attachments: [],
};

push(
  results,
  "answers-same-request",
  mailboxStoreOps.answersSameRequestNative(replyMessage, replyMessage),
  answersSameRequest(replyMessage, replyMessage),
);

const draft: StoredDraft = {
  id: "att-draft",
  name: "draft.png",
  size: 10,
  kind: "image",
  mimeType: "image/png",
  previewKind: "image",
  previewUrl: "https://example.com/draft.png",
  path: "/tmp/draft.png",
  sha256: "def456",
  createdAt: "2026-01-01T00:00:00.000Z",
};
const nowMs = Date.parse("2026-01-03T00:00:00.000Z");
push(
  results,
  "kept-draft-expired",
  mailboxStoreOps.keptDraftExpiredNative({ createdAt: draft.createdAt, nowMs, maxAgeMs: 24 * 60 * 60_000 }),
  keptDraftExpired(draft, nowMs),
);

const outcomes = { edit1: { action: "save", saveHash: "h1" }, edit2: { action: "cancel" } };
push(
  results,
  "finished-edit-outcomes",
  mailboxStoreOps.isFinishedEditOutcomesNative(outcomes),
  isFinishedEditOutcomes(outcomes),
);

const withVoice: ReplyShape & { readonly voiceRecording: AttachmentShape } = {
  ...replyMessage,
  attachments: [attachment],
  voiceRecording: { ...attachment, id: "att-voice" },
};
push(results, "message-files", messageFilesNative(withVoice), messageFiles(withVoice));

const deliveriesByMessage = new Map<string, DeliveryShape[]>([
  [
    "m2",
    [
      {
        id: "d1",
        messageId: "m2",
        recipientAgentId: "agent-b",
        queueOrder: 0,
        status: "queued",
        turnId: null,
        error: null,
        createdAt: "2026-01-01T00:00:00.000Z",
      },
      {
        id: "d2",
        messageId: "m2",
        recipientAgentId: "agent-a",
        queueOrder: 1,
        status: "queued",
        turnId: null,
        error: null,
        createdAt: "2026-01-01T00:00:00.000Z",
      },
    ],
  ],
]);
push(
  results,
  "conversation-entry",
  parsed(
    mailboxStoreOps.conversationEntryNative({
      message: replyMessage,
      agentId: "agent-a",
      deliveries: deliveriesByMessage.get("m2") ?? [],
    }),
  ),
  conversationEntry(replyMessage, "agent-a", deliveriesByMessage),
);

push(
  results,
  "stored-row-id",
  mailboxStoreOps.storedRowIdNative({ messageId: "m9" }),
  storedRowId({ messageId: "m9" }),
);

const storedState: StateShape = {
  version: 3,
  pausedAgentIds: ["agent-x"],
  messages: [personMessage],
  deliveries: [
    {
      id: "d1",
      messageId: "m1",
      recipientAgentId: "agent-a",
      queueOrder: 5,
      status: "queued",
      turnId: null,
      error: null,
      createdAt: "2026-01-01T00:00:00.000Z",
    },
    {
      id: "d2",
      messageId: "m1",
      recipientAgentId: "agent-a",
      queueOrder: 2,
      status: "queued",
      turnId: null,
      error: null,
      createdAt: "2026-01-01T00:00:00.000Z",
    },
    {
      id: "d3",
      messageId: "m1",
      recipientAgentId: "agent-b",
      queueOrder: 0,
      status: "completed",
      turnId: null,
      error: null,
      createdAt: "2026-01-01T00:00:00.000Z",
    },
  ],
  drafts: [],
  generatedAttachments: [],
  idempotency: {},
  reactions: [
    {
      agentId: "agent-a",
      messageId: "m1",
      emoji: "like",
      actor: { kind: "agent", agentId: "agent-a" },
      updatedAt: "2026-01-01T00:00:00.000Z",
    },
  ],
};
push(
  results,
  "normalize-stored-state",
  parsed(mailboxStoreOps.normalizeStoredStateNative(storedState)),
  normalizeStoredState(storedState),
);
const legacyState = {
  pausedBotIds: ["agent-x"],
  messages: [
    {
      id: "m1",
      sender: { kind: "bot", botId: "agent-a" },
      replyToMessageId: "",
      text: "hi",
    },
  ],
  deliveries: [{ id: "d1", recipientBotId: "agent-a" }],
  generatedAttachments: [{ id: "g1", ownerBotId: "agent-a" }],
  reactions: [{ messageId: "m1", actor: { kind: "bot", botId: "agent-a" } }],
};
push(
  results,
  "to-current-state",
  parsed(
    mailboxStoreOps.toCurrentMailboxStateNative({
      value: legacyState,
      routineLimit: INPUT_LIMITS.routineName,
      accountLimit: INPUT_LIMITS.accountName,
      identifierLimit: INPUT_LIMITS.identifier,
    }),
  ),
  toCurrentMailboxState(legacyState),
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} mailbox store helper case(s) differ. See ${join(outDir, "report.json")}`);
}
