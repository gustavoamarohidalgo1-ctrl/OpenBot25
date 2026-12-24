import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "stored-validators-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const goodMessage = {
  id: "m1",
  sender: { kind: "user" },
  text: "hello",
  attachments: [],
  replyToMessageId: null,
  createdAt: "2026-01-01T00:00:00.000Z",
};
check(
  "message-good",
  mailboxStoreOps.isStoredMessageNative(goodMessage, true) === true,
  mailboxStoreOps.isStoredMessageNative(goodMessage, true),
);
check(
  "message-bad-sender",
  mailboxStoreOps.isStoredMessageNative({ ...goodMessage, sender: { kind: "agent" } }, true) === false,
  mailboxStoreOps.isStoredMessageNative({ ...goodMessage, sender: { kind: "agent" } }, true),
);
const goodDelivery = {
  id: "d1",
  messageId: "m1",
  recipientAgentId: "a1",
  status: "queued",
  turnId: null,
  error: null,
  createdAt: "2026-01-01T00:00:00.000Z",
};
check(
  "delivery-good",
  mailboxStoreOps.isStoredDeliveryNative(goodDelivery, ["retry"], false) === true,
  mailboxStoreOps.isStoredDeliveryNative(goodDelivery, ["retry"], false),
);
check(
  "delivery-bad-status",
  mailboxStoreOps.isStoredDeliveryNative({ ...goodDelivery, status: "weird" }, ["retry"], false) === false,
  mailboxStoreOps.isStoredDeliveryNative({ ...goodDelivery, status: "weird" }, ["retry"], false),
);
const attachment = {
  id: "att1",
  name: "file.png",
  size: 10,
  kind: "image",
  mimeType: "image/png",
  previewKind: "image",
  path: "/tmp/file.png",
  sha256: "abc",
};
check(
  "draft-good",
  mailboxStoreOps.isStoredDraftNative({ createdAt: "2026-01-01T00:00:00.000Z", ...attachment }) === true,
  mailboxStoreOps.isStoredDraftNative({ createdAt: "2026-01-01T00:00:00.000Z", ...attachment }),
);
check(
  "generated-good",
  mailboxStoreOps.isStoredGeneratedNative({ ...attachment, ownerAgentId: "a1" }) === true,
  mailboxStoreOps.isStoredGeneratedNative({ ...attachment, ownerAgentId: "a1" }),
);
check(
  "reaction-good",
  mailboxStoreOps.isStoredReactionNative(
    { agentId: "a1", messageId: "m1", emoji: "heart", actor: { kind: "user" }, updatedAt: "2026-01-01T00:00:00.000Z" },
    true,
  ) === true,
  mailboxStoreOps.isStoredReactionNative(
    { agentId: "a1", messageId: "m1", emoji: "heart", actor: { kind: "user" }, updatedAt: "2026-01-01T00:00:00.000Z" },
    true,
  ),
);
check(
  "state-good",
  mailboxStoreOps.isStoredStateNative({
    value: {
      version: 3,
      messages: [goodMessage],
      deliveries: [goodDelivery],
      drafts: [],
      pausedAgentIds: [],
      idempotency: { k1: "m1" },
      reactions: [],
    },
    steerFallbacks: ["retry"],
    senderMemberFlags: [true],
    steeredAtFlags: [false],
    emojiFlags: [],
  }) === true,
  mailboxStoreOps.isStoredStateNative({
    value: {
      version: 3,
      messages: [goodMessage],
      deliveries: [goodDelivery],
      drafts: [],
      pausedAgentIds: [],
      idempotency: { k1: "m1" },
      reactions: [],
    },
    steerFallbacks: ["retry"],
    senderMemberFlags: [true],
    steeredAtFlags: [false],
    emojiFlags: [],
  }),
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
  throw new Error(`${report.failed} stored validators case(s) differ. See ${join(outDir, "report.json")}`);
}
