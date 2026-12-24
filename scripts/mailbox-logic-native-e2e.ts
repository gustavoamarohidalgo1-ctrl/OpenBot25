import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "mailbox-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const state: DynamicRecord = {
  messages: [
    { id: "m1", taskId: "task-1", sender: { kind: "agent", agentId: "a1" }, messaging: { linkId: "link-1" } },
    { id: "m2", sender: { kind: "user" } },
  ],
  deliveries: [
    { id: "d1", messageId: "m1", recipientAgentId: "a2", status: "queued" },
    { id: "d2", messageId: "m1", recipientAgentId: "a3", status: "queued" },
    { id: "d3", messageId: "m2", recipientAgentId: "a4", status: "queued" },
  ],
};
assert.deepEqual(call<DynamicRecord>({ op: "mailboxLogic.lanePairs", state }), [
  ["a2", "link-1"],
  ["a3", "link-1"],
]);
assert.deepEqual(call<DynamicRecord>({ op: "mailboxLogic.providerPairs", state }), [
  ["a2", "task-1"],
  ["a3", "task-1"],
  ["a1", "task-1"],
]);

const rawText = "See @[old](attachment:draft-1)";
const editId = "edit-1";
const applied = call<{
  readonly text: string;
  readonly attachments: Array<{ readonly id: string }>;
  readonly newAttachmentPaths: string[];
  readonly finishedEditOutcomes: DynamicRecord;
  readonly senderMemberAction: string;
  readonly senderMember: DynamicRecord | null;
}>({
  op: "mailboxLogic.queuedEditApply",
  message: { id: "m-edit", sender: { kind: "user" }, attachments: [{ id: "att-1", path: "/old" }] },
  delivery: { id: "d-edit", finishedEditOutcomes: {} },
  drafts: [{ id: "draft-1", path: "/draft" }],
  editId,
  text: rawText,
  rawText,
  keepAttachmentIds: ["att-1"],
  attachmentDraftIds: ["draft-1"],
  committed: [{ id: "new-att", name: "new.txt", path: "/new" }],
  sender: null,
});
assert.equal(applied.text, "See @[new.txt](attachment:new-att)");
assert.deepEqual(applied.attachments, [
  { id: "att-1", path: "/old" },
  { id: "new-att", name: "new.txt", path: "/new" },
]);
assert.deepEqual(applied.newAttachmentPaths, ["/new"]);
assert.equal(applied.senderMemberAction, "delete");
assert.equal(applied.senderMember, null);
assert.deepEqual(applied.finishedEditOutcomes[editId], {
  action: "save",
  saveHash: createHash("sha256")
    .update(JSON.stringify([rawText, ["att-1"], ["draft-1"]]))
    .digest("hex"),
});

const built = call<{
  readonly message: DynamicRecord;
  readonly deliveries: DynamicRecord[];
}>({
  op: "mailboxLogic.enqueueBuild",
  input: { sender: { kind: "user" }, text: "Hi" },
  text: "Hi",
  messaging: null,
  messageId: "message-2",
  createdAt: "2026-12-21T10:00:00.000Z",
  attachments: [],
  drafts: [],
  recipients: ["a1"],
  deliveryIds: ["delivery-2"],
  queueOrders: [3],
  voice: null,
});
assert.equal(built.message.id, "message-2");
assert.equal(built.message.text, "Hi");
assert.equal(built.message.replyToMessageId, null);
assert.deepEqual(built.deliveries, [
  {
    id: "delivery-2",
    messageId: "message-2",
    recipientAgentId: "a1",
    queueOrder: 3,
    status: "queued",
    turnId: null,
    error: null,
    createdAt: "2026-12-21T10:00:00.000Z",
  },
]);

const channel = call<{ readonly message: DynamicRecord }>({
  op: "mailboxLogic.channelAttachmentsBuild",
  input: { channelId: "channel-1", messageId: "channel-message-1", text: "Hi @[n](attachment:draft-1)" },
  createdAt: "2026-12-21T11:00:00.000Z",
  attachments: [{ id: "new-att", name: "file.txt", path: "/file" }],
  drafts: [{ id: "draft-1" }],
});
assert.equal(channel.message.channelId, "channel-1");
assert.equal(channel.message.text, "Hi @[file.txt](attachment:new-att)");
assert.deepEqual(channel.message.sender, { kind: "user" });

const report = { ok: true, cases: 18 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
