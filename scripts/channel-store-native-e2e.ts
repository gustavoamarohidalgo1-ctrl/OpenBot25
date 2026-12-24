import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { CHANNEL_PREVIEW_LIMIT, type ChannelMessage, type ConversationMessage } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { decodeAssignment, deletedChannelMessage, memberFolderSource, previewText } from "../src/backend/channel-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/channel-store-native-e2e");
const results: { name: string; pass: boolean; actual?: unknown; expected?: unknown }[] = [];
const check = (name: string, actual: unknown, expected: unknown) =>
  results.push(isDeepStrictEqual(actual, expected) ? { name, pass: true } : { name, pass: false, actual, expected });

function assignmentValue(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    id: "assignment-1",
    channelId: "channel-1",
    taskId: "task-1",
    agentId: "agent-1",
    taskRevision: 2,
    requestMessageId: "message-1",
    resources: ["host", "fs"],
    awaitedTaskIds: ["task-2"],
    pendingRevision: 3,
    pendingOutcome: "ok",
    throughSequence: 9,
    summaryVersion: 1,
    deliveryId: "delivery-1",
    turnId: "turn-1",
    state: "running",
    ...overrides,
  };
}

function channelEntry(
  messageOverrides: Partial<ConversationMessage>,
  entryOverrides: Partial<ChannelMessage> = {},
): ChannelMessage {
  return {
    id: "entry-1",
    channelId: "channel-1",
    sequence: 5,
    author: { kind: "member", id: "user-1", name: "User" },
    taskId: null,
    superseded: false,
    message: {
      id: "message-1",
      author: "user",
      text: "hello",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      ...messageOverrides,
    },
    ...entryOverrides,
  };
}

const refusal = (run: () => unknown): string => {
  try {
    run();
    return "";
  } catch (cause) {
    return cause instanceof Error ? cause.message : String(cause);
  }
};

check("assignment", decodeAssignment(assignmentValue()), assignmentValue());
check("assignment-text", decodeAssignment(assignmentValue({ pendingOutcome: "café 😀" })).pendingOutcome, "café 😀");
for (const [name, value] of Object.entries({
  "assignment-state": assignmentValue({ state: "unknown" }),
  "assignment-revision": assignmentValue({ taskRevision: "2" }),
  "assignment-shape": null,
})) {
  check(name, refusal(() => decodeAssignment(value)), "Native operation is unavailable.");
}

const { id: _id, ...assignmentWithoutId } = assignmentValue();
for (const [name, value] of Object.entries({
  "assignment-without-id": assignmentWithoutId,
  "assignment-awaited-number": assignmentValue({ awaitedTaskIds: [5] }),
})) {
  check(name, refusal(() => decodeAssignment(value)), "Native operation is unavailable.");
}
const emptyFields = { pendingRevision: null, pendingOutcome: null, deliveryId: null, turnId: null, state: "queued" };
check(
  "assignment-defaults",
  decodeAssignment(assignmentValue({ ...emptyFields, requestMessageId: 5, resources: "nope" })),
  assignmentValue({ ...emptyFields, requestMessageId: null, resources: ["host"] }),
);

check("preview-text", previewText(channelEntry({ text: "café 😀" })), "café 😀");
check(
  "preview-emoji-on-read-limit",
  previewText(channelEntry({ text: `${"ñ".repeat(CHANNEL_PREVIEW_LIMIT * 16 - 1)}😀` })),
  "ñ".repeat(CHANNEL_PREVIEW_LIMIT),
);
check(
  "preview-emoji-on-preview-limit",
  previewText(channelEntry({ text: `${"ñ".repeat(CHANNEL_PREVIEW_LIMIT - 1)}😀 “fin”` })),
  "ñ".repeat(CHANNEL_PREVIEW_LIMIT - 1),
);
check("preview-limit", previewText(channelEntry({ text: "x".repeat(5000) })).length <= CHANNEL_PREVIEW_LIMIT, true);
check("preview-markdown", previewText(channelEntry({ text: "**bold** hello" })), "**bold** hello");
check("preview-empty", previewText(channelEntry({ text: "" })), "Sent a message");
check(
  "preview-question",
  previewText(channelEntry({ text: "", questionPrompt: { requestId: "req-1", questions: [], resolution: null } })),
  "Asked a question",
);
check(
  "preview-attachment",
  previewText(
    channelEntry({
      text: "",
      attachments: [
        {
          id: "att-1",
          name: "a.png",
          size: 1,
          kind: "image",
          mimeType: "image/png",
          previewKind: "image",
          previewUrl: null,
        },
      ],
    }),
  ),
  "Sent an attachment",
);

const entry = channelEntry({ text: "secret", attachments: [] });
const deleted = deletedChannelMessage(entry);
check("deleted-flag", deleted.deleted, true);
check("deleted-sequence", [deleted.id, deleted.sequence, deleted.message.id], ["entry-1", 5, "message-1"]);
check("deleted-text", JSON.stringify(deleted).includes("secret"), false);
check("folders-absent", memberFolderSource(undefined, ["agent-1"], false), null);
check("folders-empty", memberFolderSource([], ["agent-1"], false), null);
check("folders-archived", memberFolderSource(["/work"], ["agent-1"], true), null);
check("folders-member", memberFolderSource(["/work"], ["agent-1"], false), {
  key: '[["/work"],["agent-1"]]',
  folders: ["/work"],
  agentIds: ["agent-1"],
});

const failed = results.filter((result) => !result.pass);
const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
await mkdir(OUT, { recursive: true });
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) throw new Error(`Channel store cases failed: ${failed.map((result) => result.name).join(", ")}`);
