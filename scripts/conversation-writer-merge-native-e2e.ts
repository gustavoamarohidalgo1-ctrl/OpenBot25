import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { isTurnEndEvent, withoutQueuePositions } from "../src/backend/database/conversation-writer-keys-native";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "conversation-writer-merge-native-e2e");
mkdirSync(outDir, { recursive: true });

const plain: ConversationMessage = {
  id: "m1",
  author: "agent",
  text: "hello",
  status: "completed",
  createdAt: "2026-01-01T00:00:00.000Z",
  attachments: [],
};
const queued = (position: number | null): ConversationMessage => ({
  ...plain,
  delivery: { id: "d1", status: "queued", position },
  exchange: {
    direction: "outgoing",
    messageId: "m1",
    senderAgentId: "agent-a",
    recipientAgentIds: [],
    replyToMessageId: null,
    deliveries: [{ id: "d1", recipientAgentId: "agent-a", status: "queued", position, error: null }],
  },
});
const cases = [
  { name: "without-queue", actual: withoutQueuePositions(queued(3)), expected: queued(null) },
  { name: "without-queue-plain", actual: withoutQueuePositions(plain), expected: plain },
  { name: "turn-completed", actual: isTurnEndEvent("turn.completed"), expected: true },
  { name: "turn-started", actual: isTurnEndEvent("turn.started"), expected: false },
];
for (const { name, actual, expected } of cases) assert.equal(JSON.stringify(actual), JSON.stringify(expected), name);
const report = { passed: true, cases: cases.map(({ name }) => name) };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
