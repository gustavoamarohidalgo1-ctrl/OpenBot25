import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { mergeConversationSnapshots, mergeProviderHistoryMessages } from "../src/backend/conversation-snapshots";
import { nativeInlineAdapter } from "../src/backend/native-request";

const conversationSnapshotsOps = nativeInlineAdapter(
  "conversation-snapshots",
  "openbot_native_conversation_snapshots_v1",
).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "conversation-snapshots-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function canonical(value: unknown): string {
  if (Array.isArray(value)) return "[" + value.map((entry) => canonical(entry)).join(",") + "]";
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    return "{" + entries.map(([key, entry]) => JSON.stringify(key) + ":" + canonical(entry)).join(",") + "}";
  }
  return JSON.stringify(value) ?? "null";
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: canonical(native) === canonical(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "teammate-message",
  parseNative(
    conversationSnapshotsOps.teammateMessageNative({
      recipientAgentId: "agent-b",
      teammate: {
        senderAgentId: "agent-a",
        replyToMessageId: "m0",
        messageId: "m1",
        expectsReply: false,
        text: "found it",
      },
      row: { id: "row-1", turnId: "t1", createdAt: "2026-01-01T00:00:00Z" },
      itemType: "agent_exchange",
    }),
  ),
  {
    id: "row-1",
    turnId: "t1",
    createdAt: "2026-01-01T00:00:00Z",
    author: "agent",
    source: "agent",
    senderAgentId: "agent-a",
    replyToMessageId: "m0",
    exchange: {
      direction: "incoming",
      messageId: "m1",
      senderAgentId: "agent-a",
      recipientAgentIds: ["agent-b"],
      replyToMessageId: "m0",
      deliveries: [],
      expectsReply: false,
    },
    text: "found it",
    status: "completed",
    itemType: "agent_exchange",
  },
);
check(
  "delivery-fields",
  parseNative(
    conversationSnapshotsOps.deliveryFieldsNative({
      delivery: {
        id: "d1",
        sender: { kind: "agent", agentId: "a1" },
        recipientAgentId: "a2",
        messageId: "m1",
        replyToMessageId: null,
        expectsReply: true,
        attachments: [],
        text: "hi",
        createdAt: "2026-01-01T00:00:00Z",
        status: "completed",
        position: 3,
      },
      senderTaskId: "task-1",
    }),
  ),
  {
    id: "d1",
    senderKind: "agent",
    senderAgentId: "a1",
    recipientAgentId: "a2",
    messageId: "m1",
    replyToMessageId: null,
    expectsReply: true,
    senderTaskId: "task-1",
    attachments: [],
    text: "hi",
    createdAt: "2026-01-01T00:00:00Z",
    status: "completed",
    position: 3,
  },
);
check(
  "stored-notice",
  conversationSnapshotsOps.isStoredClaudeNoticeNative({
    author: "user",
    hasDelivery: false,
    taskNotification: true,
    localCommand: false,
    interruptMarker: false,
    compactionSummary: false,
  }),
  true,
);
check(
  "stored-notice-delivery",
  conversationSnapshotsOps.isStoredClaudeNoticeNative({
    author: "user",
    hasDelivery: true,
    taskNotification: true,
    localCommand: false,
    interruptMarker: false,
    compactionSummary: false,
  }),
  false,
);
const spanishImage = (resolution: string) => ({
  agentId: "agent-1",
  threadId: "thread-1",
  activeTurnId: null,
  revision: 1,
  messages: [
    {
      id: "m1",
      author: "assistant" as const,
      text: "canción “ñ” 😀",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed" as const,
      imageGeneration: { prompt: "un ñandú 😀", resolution, aspectRatio: "square" as const },
    },
  ],
});
const spanish = spanishImage("tamaño 1024 × 1024");
check(
  "spanish-resolution",
  mergeConversationSnapshots(spanish, spanish).messages[0]?.imageGeneration?.prompt,
  "un ñandú 😀",
);
check(
  "spanish-resolution-provider-history",
  mergeProviderHistoryMessages(spanish.messages, spanish.messages)[0]?.imageGeneration?.prompt,
  "un ñandú 😀",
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
  throw new Error(`${report.failed} conversation snapshots 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
