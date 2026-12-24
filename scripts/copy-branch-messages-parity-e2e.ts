import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AttachmentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { copyBranchMessages } from "../src/backend/agent-threads/agent-thread-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/copy-branch-messages-parity-e2e");

function libraryFile():
  | "openbot_copy_branch_messages.dll"
  | "libopenbot_copy_branch_messages.dylib"
  | "libopenbot_copy_branch_messages.so" {
  if (process.platform === "win32") return "openbot_copy_branch_messages.dll";
  if (process.platform === "darwin") return "libopenbot_copy_branch_messages.dylib";
  return "libopenbot_copy_branch_messages.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function normalize(messages: readonly ConversationMessage[]): string {
  const indexById = new Map(messages.map((message, index) => [message.id, index]));
  return JSON.stringify(
    messages.map((message, index) => ({
      ...message,
      id: `id-${index}`,
      ...(message.replyToMessageId
        ? { replyToMessageId: `id-${indexById.get(message.replyToMessageId) ?? "outside"}` }
        : {}),
    })),
  );
}

function compare(
  name: string,
  messages: readonly ConversationMessage[],
  files: ReadonlyMap<string, AttachmentSummary>,
): void {
  process.env.OPENBOT_COPY_BRANCH_MESSAGES_DISABLED = "1";
  const expected = normalize(copyBranchMessages(messages, files));
  delete process.env.OPENBOT_COPY_BRANCH_MESSAGES_DISABLED;
  const native = normalize(copyBranchMessages(messages, files));
  process.env.OPENBOT_COPY_BRANCH_MESSAGES_DISABLED = "1";
  const fallback = normalize(copyBranchMessages(messages, files));
  delete process.env.OPENBOT_COPY_BRANCH_MESSAGES_DISABLED;
  const pass = expected === native && expected === fallback;
  results.push({ name, pass });
}

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id: "m1",
    author: "user",
    text: "hello",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function attachment(overrides: Partial<AttachmentSummary> = {}): AttachmentSummary {
  return {
    id: "att1",
    name: "photo.png",
    size: 123,
    kind: "image",
    mimeType: "image/png",
    previewKind: "image",
    previewUrl: null,
    ...overrides,
  };
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_COPY_BRANCH_MESSAGES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `copy branch messages library not found at ${libraryPath}`);

  const noFiles = new Map<string, AttachmentSummary>();
  compare(
    "basic-reply",
    [message({ id: "m1" }), message({ id: "m2", author: "assistant", replyToMessageId: "m1" })],
    noFiles,
  );
  compare(
    "attachments-replaced",
    [message({ attachments: [attachment({ id: "att1" }), attachment({ id: "att2", name: "keep.txt" })] })],
    new Map([["att1", attachment({ id: "att1", name: "renamed.png", size: 999 })]]),
  );
  compare(
    "voice-replaced",
    [message({ voiceRecording: attachment({ id: "voice1", name: "voice.ogg", mimeType: "audio/ogg" }) })],
    new Map([["voice1", attachment({ id: "voice1", name: "moved.ogg", mimeType: "audio/ogg" })]]),
  );
  compare("reply-outside-omitted", [message({ replyToMessageId: "outside-id" })], noFiles);
  compare("reply-null-omitted", [message({ replyToMessageId: null })], noFiles);
  const withDelivery: DynamicRecord = { delivery: { id: "d1", status: "completed", position: 0 } };
  compare("stripped-fields", [{ ...message({ reaction: null, reactions: [] }), ...withDelivery }], noFiles);
  compare(
    "duplicate-ids",
    [message({ id: "dup" }), message({ id: "dup", author: "assistant", replyToMessageId: "dup" })],
    noFiles,
  );
  compare("empty-list", [], noFiles);
  compare("empty-attachments", [message({ attachments: [] })], noFiles);

  const copied = copyBranchMessages(
    [message({ id: "m1" }), message({ id: "m2", author: "assistant", replyToMessageId: "m1" })],
    noFiles,
  );
  const firstCopied = copied[0];
  const secondCopied = copied[1];
  assert.ok(firstCopied && secondCopied, "copy fixture entries");
  assert.notEqual(firstCopied.id, "m1", "copy fixture new id");
  assert.equal(secondCopied.replyToMessageId, firstCopied.id, "copy fixture reply remap");

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
