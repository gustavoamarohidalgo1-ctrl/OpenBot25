import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { mergeImageGenerationInfo } from "@openbot/contracts/ipc";
import { withoutQueuePositions } from "../src/backend/database/conversation-writer";
import { operations as conversationWriterKeysOps } from "../src/backend/database/conversation-writer-keys-native";

function keptUnsavedImage(
  existing: ConversationMessage,
  imported: ConversationMessage,
  imageGeneration: { prompt: string; resolution: string; aspectRatio: string } | undefined,
): Partial<ConversationMessage> {
  const native = conversationWriterKeysOps.keptUnsavedImageNative.from.document<Partial<ConversationMessage>>(
    "object",
    existing,
    imported,
    imageGeneration ?? null,
  );
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

function replacedUpdate(
  previous: unknown,
  changedMessages: readonly ConversationMessage[],
  activeTurnId: string | null,
): boolean {
  const native = conversationWriterKeysOps.replacedUpdateNative({ previous, changedMessages, activeTurnId });
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "conversation-writer-merge-native-e2e");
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

function makeMessage(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id: "m1",
    author: "agent",
    text: "hello",
    status: "completed",
    createdAt: "2026-01-01T00:00:00.000Z",
    attachments: [],
    ...overrides,
  };
}

const results: CaseResult[] = [];

const queued = makeMessage({
  delivery: { id: "d1", status: "queued", position: 3 },
  exchange: {
    direction: "outgoing",
    messageId: "m1",
    senderAgentId: "agent-a",
    recipientAgentIds: [],
    replyToMessageId: null,
    deliveries: [{ id: "d1", recipientAgentId: "agent-a", status: "queued", position: 1, error: null }],
  },
});
push(
  results,
  "without-queue",
  parsed(conversationWriterKeysOps.withoutQueuePositionsNative(queued)),
  withoutQueuePositions(queued),
);

const failedImage = makeMessage({
  id: "img-1",
  itemType: "image_generation",
  status: "failed",
  imageGeneration: { prompt: "a cat", resolution: "1024x1024", aspectRatio: "square", error: "boom" },
});
push(
  results,
  "kept-unsaved-image",
  parsed(
    conversationWriterKeysOps.keptUnsavedImageNative({
      existing: failedImage,
      imported: makeMessage({ id: "img-1" }),
      imageGeneration: null,
    }),
  ),
  keptUnsavedImage(failedImage, makeMessage({ id: "img-1" }), undefined),
);

const infoA = { prompt: "old prompt", resolution: "512x512", aspectRatio: "square" as const };
const infoB = { prompt: "new prompt", resolution: "huge", aspectRatio: "landscape" as const };
push(
  results,
  "merge-image-info",
  parsed(conversationWriterKeysOps.mergeImageGenerationInfoNative({ stored: infoA, update: infoB })),
  mergeImageGenerationInfo(infoA, infoB),
);

const attachmentA = {
  id: "att-1",
  name: "a.png",
  size: 100,
  kind: "image" as const,
  mimeType: "image/png",
  previewKind: "image" as const,
  previewUrl: "https://example.com/a.png",
};
const attachmentB = { ...attachmentA, id: "att-2", name: "b.png" };
const existing = makeMessage({
  id: "m2",
  attachments: [attachmentA],
  reactions: [{ emoji: "like", actor: { kind: "user" } }],
  delivery: { id: "d1", status: "queued", position: 1 },
});
const imported = makeMessage({
  id: "m2",
  text: "new text",
  createdAt: "2026-01-02T00:00:00.000Z",
  attachments: [attachmentB],
  turnId: "turn-9",
});
const expectedImported = {
  ...existing,
  ...imported,
  id: existing.id,
  author: existing.author,
  createdAt: existing.createdAt,
  turnId: "turn-9",
  attachments: [attachmentA, attachmentB],
  reactions: existing.reactions,
  delivery: existing.delivery,
};
push(
  results,
  "merge-imported-exact",
  parsed(conversationWriterKeysOps.mergeImportedMessageNative(existing, imported)),
  expectedImported,
);

const updated = makeMessage({
  id: "m2",
  text: "live text",
  createdAt: "2026-01-03T00:00:00.000Z",
  delivery: { id: "d1", status: "queued", position: 5 },
});
push(results, "merge-live", parsed(conversationWriterKeysOps.mergeLiveMessageNative(existing, updated)), {
  ...existing,
  ...updated,
  id: existing.id,
  author: existing.author,
  createdAt: updated.createdAt,
});

const previous = {
  activeTurnId: "turn-1",
  removedMessageIds: [],
  changedMessages: [{ id: "m1", author: "agent", createdAt: "2026-01-01T00:00:00.000Z" }],
};
const nextMessages = [makeMessage({ id: "m1" })];
push(
  results,
  "replaced-update",
  conversationWriterKeysOps.replacedUpdateNative({ previous, changedMessages: nextMessages, activeTurnId: "turn-1" }),
  replacedUpdate(previous, nextMessages, "turn-1"),
);
push(
  results,
  "replaced-update-miss",
  conversationWriterKeysOps.replacedUpdateNative({ previous, changedMessages: nextMessages, activeTurnId: "turn-2" }),
  replacedUpdate(previous, nextMessages, "turn-2"),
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
  throw new Error(`${report.failed} conversation merge case(s) differ. See ${join(outDir, "report.json")}`);
}
