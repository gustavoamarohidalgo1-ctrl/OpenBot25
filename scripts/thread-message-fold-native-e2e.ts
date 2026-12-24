import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { AttachmentSummary, ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import {
  conversationSnapshotValue,
  type ThreadEventBranch,
  type ThreadEventMessages,
  ThreadMessageFold,
  threadEventMessages,
} from "../src/backend/database/thread-message-fold";

const OUT = resolve(import.meta.dirname, "../.openbot-build/thread-message-fold-native-e2e");

function libraryFile():
  | "openbot_thread_message_fold.dll"
  | "libopenbot_thread_message_fold.dylib"
  | "libopenbot_thread_message_fold.so" {
  if (process.platform === "win32") return "openbot_thread_message_fold.dll";
  if (process.platform === "darwin") return "libopenbot_thread_message_fold.dylib";
  return "libopenbot_thread_message_fold.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function message(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "msg-1",
    author: "assistant",
    text: "hello",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function snapshot(messages: ConversationMessage[]): ConversationSnapshot {
  return { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 1, messages };
}

function event(partial: Partial<ThreadEventMessages>): ThreadEventMessages {
  return {
    snapshot: null,
    appendedMessage: null,
    streamedMessage: null,
    importedMessage: null,
    changedEntries: [],
    changedMessages: [],
    removedMessageIds: [],
    activeTurnId: undefined,
    hasActiveTurnChange: false,
    ...partial,
  };
}

function image(id: string, name: string, size: number): AttachmentSummary {
  return { id, name, size, kind: "image", mimeType: "image/png", previewKind: "image", previewUrl: null };
}

interface FoldOutcome {
  readonly branch: ThreadEventBranch;
  readonly latest: ConversationSnapshot | null;
  readonly latestSequence: number;
}

function foldRun(steps: ReadonlyArray<{ sequence: number; event: ThreadEventMessages }>): FoldOutcome {
  const fold = new ThreadMessageFold("agent-1", "thread-1");
  let branch: ThreadEventBranch = "none";
  for (const step of steps) {
    branch = fold.apply(step.sequence, step.event);
  }
  return { branch, latest: fold.latest, latestSequence: fold.latestSequence };
}

type CaseOutcome = FoldOutcome | ConversationMessage | ThreadEventMessages | ConversationSnapshot | null;

interface FoldCase {
  readonly name: string;
  readonly run: () => CaseOutcome;
  readonly expected: CaseOutcome;
}

const FOLD_CASES: readonly FoldCase[] = [
  {
    name: "snapshot-sets-latest",
    run: () => foldRun([{ sequence: 3, event: event({ snapshot: snapshot([message({ id: "msg-1" })]) }) }]),
    expected: { branch: "snapshot", latest: snapshot([message({})]), latestSequence: 3 },
  },
  {
    name: "streamed-replaces-message",
    run: () =>
      foldRun([
        { sequence: 1, event: event({ snapshot: snapshot([message({ id: "msg-1", text: "old" })]) }) },
        {
          sequence: 2,
          event: event({ streamedMessage: message({ id: "msg-1", text: "new" }), activeTurnId: "turn-2" }),
        },
      ]),
    expected: {
      branch: "streamed",
      latest: { ...snapshot([message({ text: "new" })]), activeTurnId: "turn-2" },
      latestSequence: 2,
    },
  },
  {
    name: "streamed-pushes-new-message",
    run: () =>
      foldRun([
        { sequence: 1, event: event({ snapshot: snapshot([message({ id: "msg-1" })]) }) },
        { sequence: 2, event: event({ streamedMessage: message({ id: "msg-2", text: "second" }) }) },
      ]),
    expected: {
      branch: "streamed",
      latest: snapshot([message({}), message({ id: "msg-2", text: "second" })]),
      latestSequence: 2,
    },
  },
  {
    name: "message-appends-without-snapshot",
    run: () => foldRun([{ sequence: 5, event: event({ appendedMessage: message({ id: "msg-9" }) }) }]),
    expected: {
      branch: "message",
      latest: { ...snapshot([message({ id: "msg-9" })]), revision: 0 },
      latestSequence: 5,
    },
  },
  {
    name: "none-keeps-sequence",
    run: () =>
      foldRun([
        { sequence: 4, event: event({ snapshot: snapshot([message({ id: "msg-1" })]) }) },
        { sequence: 9, event: event({}) },
      ]),
    expected: { branch: "none", latest: snapshot([message({})]), latestSequence: 4 },
  },
  {
    name: "changes-removes-merges-appends",
    run: () =>
      foldRun([
        {
          sequence: 1,
          event: event({
            snapshot: snapshot([
              message({ id: "msg-1", text: "one" }),
              message({ id: "msg-2", text: "two" }),
              message({ id: "msg-3", text: "three" }),
            ]),
          }),
        },
        {
          sequence: 2,
          event: event({
            changedMessages: [
              message({ id: "msg-1", text: "one-updated", turnId: "turn-7" }),
              message({ id: "msg-4", text: "four" }),
            ],
            removedMessageIds: ["msg-2"],
            activeTurnId: null,
            hasActiveTurnChange: true,
          }),
        },
      ]),
    expected: {
      branch: "changes",
      latest: snapshot([
        message({ text: "one-updated", turnId: "turn-7" }),
        message({ id: "msg-3", text: "three" }),
        message({ id: "msg-4", text: "four" }),
      ]),
      latestSequence: 2,
    },
  },
  {
    name: "changes-keep-first-update-for-existing-and-new-ids",
    run: () =>
      foldRun([
        { sequence: 1, event: event({ snapshot: snapshot([message({ text: "old", turnId: "turn-1" })]) }) },
        {
          sequence: 2,
          event: threadEventMessages({
            changedMessages: [
              message({ text: "first" }),
              message({ id: "msg-2", text: "added" }),
              message({ text: "old", turnId: "turn-1" }),
              message({ id: "msg-2", text: "duplicate" }),
            ],
          }),
        },
      ]),
    expected: {
      branch: "changes",
      latest: snapshot([message({ text: "first", turnId: "turn-1" }), message({ id: "msg-2", text: "added" })]),
      latestSequence: 2,
    },
  },
  {
    name: "changes-remove-before-adding-the-same-id",
    run: () =>
      foldRun([
        {
          sequence: 1,
          event: event({
            snapshot: snapshot([message({ turnId: "turn-1", author: "user" }), message({ id: "msg-2" })]),
          }),
        },
        {
          sequence: 2,
          event: threadEventMessages({
            removedMessageIds: ["msg-1"],
            changedMessages: [message({ text: "replacement" })],
          }),
        },
      ]),
    expected: {
      branch: "changes",
      latest: snapshot([message({ id: "msg-2" }), message({ text: "replacement" })]),
      latestSequence: 2,
    },
  },
  {
    name: "imported-keeps-original-author-time-and-turn",
    run: () =>
      foldRun([
        { sequence: 1, event: event({ appendedMessage: message({ author: "user", turnId: "turn-1" }) }) },
        {
          sequence: 2,
          event: threadEventMessages({
            importedMessage: message({ text: "imported", createdAt: "2026-01-02T00:00:00.000Z" }),
          }),
        },
      ]),
    expected: {
      branch: "message",
      latest: { ...snapshot([message({ author: "user", turnId: "turn-1", text: "imported" })]), revision: 0 },
      latestSequence: 2,
    },
  },
  {
    name: "imported-merge-attachments-reactions",
    run: () =>
      foldRun([
        {
          sequence: 1,
          event: event({
            snapshot: snapshot([
              message({
                id: "msg-1",
                text: "old",
                attachments: [image("att-1", "a.png", 10)],
                reactions: [{ emoji: "👍", actor: { kind: "user" } }],
                delivery: { id: "delivery-1", status: "queued", position: 1 },
              }),
            ]),
          }),
        },
        {
          sequence: 2,
          event: event({
            importedMessage: message({
              id: "msg-1",
              text: "imported",
              turnId: "turn-3",
              attachments: [image("att-1", "a-renamed.png", 11), image("att-2", "b.png", 12)],
              reactions: [
                { emoji: "👍", actor: { kind: "user" } },
                { emoji: "🎉", actor: { kind: "agent", agentId: "agent-2" } },
              ],
            }),
          }),
        },
      ]),
    expected: {
      branch: "message",
      latest: snapshot([
        message({
          text: "imported",
          turnId: "turn-3",
          attachments: [image("att-1", "a-renamed.png", 11), image("att-2", "b.png", 12)],
          reactions: [
            { emoji: "👍", actor: { kind: "user" } },
            { emoji: "🎉", actor: { kind: "agent", agentId: "agent-2" } },
          ],
          delivery: { id: "delivery-1", status: "queued", position: 1 },
        }),
      ]),
      latestSequence: 2,
    },
  },
  {
    name: "imported-merge-keeps-image-size",
    run: () =>
      foldRun([
        {
          sequence: 1,
          event: event({
            snapshot: snapshot([
              message({
                id: "msg-1",
                imageGeneration: { prompt: "a cat", resolution: "2048 × 1024", aspectRatio: "landscape" },
              }),
            ]),
          }),
        },
        {
          sequence: 2,
          event: event({
            importedMessage: message({
              id: "msg-1",
              imageGeneration: { resolution: "auto", aspectRatio: "square" },
            }),
          }),
        },
      ]),
    expected: {
      branch: "message",
      latest: snapshot([
        message({ imageGeneration: { prompt: "a cat", resolution: "2048 × 1024", aspectRatio: "landscape" } }),
      ]),
      latestSequence: 2,
    },
  },
  {
    name: "imported-keeps-unsaved-failed-image",
    run: () =>
      foldRun([
        {
          sequence: 1,
          event: event({
            snapshot: snapshot([
              message({
                id: "msg-1",
                itemType: "image_generation",
                status: "failed",
                text: "failed",
                imageGeneration: { resolution: "1024 × 1024", aspectRatio: "square", error: "boom" },
              }),
            ]),
          }),
        },
        {
          sequence: 2,
          event: event({
            importedMessage: message({
              id: "msg-1",
              itemType: "image_generation",
              status: "completed",
              text: "done",
              imageGeneration: { prompt: "a cat", resolution: "1024 × 1024", aspectRatio: "square" },
            }),
          }),
        },
      ]),
    expected: {
      branch: "message",
      latest: snapshot([
        message({
          itemType: "image_generation",
          status: "failed",
          text: "done",
          imageGeneration: { prompt: "a cat", resolution: "1024 × 1024", aspectRatio: "square", error: "boom" },
        }),
      ]),
      latestSequence: 2,
    },
  },
  {
    name: "non-ascii-parity",
    run: () =>
      foldRun([
        { sequence: 1, event: event({ snapshot: snapshot([message({ id: "msg-1", text: "café" })]) }) },
        { sequence: 2, event: event({ streamedMessage: message({ id: "msg-1", text: "café ☕" }) }) },
      ]),
    expected: { branch: "streamed", latest: snapshot([message({ text: "café ☕" })]), latestSequence: 2 },
  },
];

const MERGE_CASES: readonly FoldCase[] = [
  
];

const EXTRACT_CASES: readonly FoldCase[] = [
  {
    name: "snapshot-valid",
    run: () =>
      conversationSnapshotValue({
        agentId: "agent-1",
        threadId: "thread-1",
        activeTurnId: null,
        revision: 2,
        messages: [message({ id: "msg-1" }), message({ id: "msg-2" })],
      }),
    expected: { ...snapshot([message({}), message({ id: "msg-2" })]), revision: 2 },
  },
  {
    name: "snapshot-bot-id-and-null-thread",
    run: () =>
      conversationSnapshotValue({
        botId: "agent-9",
        threadId: null,
        activeTurnId: "turn-1",
        revision: 0,
        messages: [],
      }),
    expected: { agentId: "agent-9", threadId: null, activeTurnId: "turn-1", revision: 0, messages: [] },
  },
  {
    name: "snapshot-agent-null-uses-bot-id",
    run: () =>
      conversationSnapshotValue({
        agentId: null,
        botId: "agent-9",
        threadId: "thread-1",
        activeTurnId: null,
        revision: 1,
        messages: [],
      }),
    expected: { ...snapshot([]), agentId: "agent-9" },
  },
  {
    name: "snapshot-invalid-message-entry",
    run: () =>
      conversationSnapshotValue({
        agentId: "agent-1",
        threadId: "thread-1",
        activeTurnId: null,
        revision: 1,
        messages: [message({ id: "msg-1" }), { bogus: 1 }],
      }),
    expected: null,
  },
  {
    name: "snapshot-missing-thread",
    run: () =>
      conversationSnapshotValue({
        agentId: "agent-1",
        activeTurnId: null,
        revision: 1,
        messages: [],
      }),
    expected: null,
  },
  {
    name: "snapshot-revision-string",
    run: () =>
      conversationSnapshotValue({
        agentId: "agent-1",
        threadId: "thread-1",
        activeTurnId: null,
        revision: "2",
        messages: [],
      }),
    expected: null,
  },
  {
    name: "extract-full-record",
    run: () =>
      threadEventMessages({
        snapshot: {
          agentId: "agent-1",
          threadId: "thread-1",
          activeTurnId: null,
          revision: 1,
          messages: [message({ id: "msg-1" })],
        },
        appendedMessage: {
          id: "msg-2",
          author: "agent",
          text: "legacy",
          createdAt: "2026-01-01T01:00:00.000Z",
          status: "completed",
          senderBotId: "agent-2",
        },
        changedMessages: [message({ id: "msg-3" }), { bogus: 1 }, message({ id: "msg-4" })],
        removedMessageIds: ["msg-8", 5, null, "msg-9"],
        activeTurnId: "turn-5",
      }),
    expected: event({
      snapshot: snapshot([message({})]),
      appendedMessage: message({
        id: "msg-2",
        author: "agent",
        text: "legacy",
        createdAt: "2026-01-01T01:00:00.000Z",
        senderAgentId: "agent-2",
      }),
      changedEntries: [message({ id: "msg-3" }), null, message({ id: "msg-4" })],
      changedMessages: [message({ id: "msg-3" }), message({ id: "msg-4" })],
      removedMessageIds: ["msg-8", "msg-9"],
      activeTurnId: "turn-5",
      hasActiveTurnChange: true,
    }),
  },
  {
    name: "extract-no-active-key",
    run: () => threadEventMessages({ appendedMessage: message({ id: "msg-5" }) }),
    expected: event({ appendedMessage: message({ id: "msg-5" }) }),
  },
  {
    name: "extract-active-null",
    run: () => threadEventMessages({ activeTurnId: null }),
    expected: event({ activeTurnId: null, hasActiveTurnChange: true }),
  },
  {
    name: "extract-null-record",
    run: () => threadEventMessages(null),
    expected: event({}),
  },
  {
    name: "extract-removed-not-array",
    run: () => threadEventMessages({ removedMessageIds: "msg-1" }),
    expected: event({}),
  },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_THREAD_MESSAGE_FOLD_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `thread message fold library not found at ${libraryPath}`);

  delete process.env.OPENBOT_THREAD_MESSAGE_FOLD_DISABLED;
  for (const entry of [...FOLD_CASES, ...MERGE_CASES, ...EXTRACT_CASES]) {
    results.push({ name: entry.name, pass: isDeepStrictEqual(entry.run(), entry.expected) });
  }

  
  process.env.OPENBOT_THREAD_MESSAGE_FOLD_DISABLED = "1";
  
  delete process.env.OPENBOT_THREAD_MESSAGE_FOLD_DISABLED;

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
