import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { ChannelMessage, ChannelTask } from "@openbot/contracts/ipc";
import { assignmentText, historyMessagePart, isMemberThinking, isTaskAnswer } from "../src/backend/channel-history";

const OUT = resolve(import.meta.dirname, "../.openbot-build/channel-history-parity-e2e");

function libraryFile():
  | "openbot_channel_history.dll"
  | "libopenbot_channel_history.dylib"
  | "libopenbot_channel_history.so" {
  if (process.platform === "win32") return "openbot_channel_history.dll";
  if (process.platform === "darwin") return "libopenbot_channel_history.dylib";
  return "libopenbot_channel_history.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function task(overrides: Partial<ChannelTask> = {}): ChannelTask {
  return {
    id: "task-1",
    channelId: "channel-1",
    parentTaskId: null,
    rootTaskId: "task-1",
    ownerAgentId: "agent-1",
    requestMessageId: "msg-1",
    instruction: "Do it",
    attachmentDraftIds: [],
    expectedResult: "Done",
    sourceMessageIds: ["src-1"],
    dependencies: [],
    resources: [],
    state: "running",
    revision: 1,
    assignmentCount: 1,
    error: null,
    ...overrides,
  };
}

function channelMessage(overrides: Partial<ChannelMessage> = {}): ChannelMessage {
  return {
    id: "msg-1",
    channelId: "channel-1",
    sequence: 5,
    author: { kind: "agent", id: "agent-1", name: "Helper" },
    taskId: "task-1",
    superseded: false,
    message: {
      id: "msg-1",
      author: "assistant",
      text: "Answer text",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
    },
    ...overrides,
  };
}

interface ParityCase {
  readonly name: string;
  readonly message: ChannelMessage;
  readonly expected: readonly [answer: boolean, thinking: boolean, next: number | null, total: number, text: string];
  readonly offset: number;
}

function compare({ name, message, offset, expected }: ParityCase): void {
  const part = historyMessagePart(message, offset);
  const actual = [
    isTaskAnswer(message, "task-1"),
    isMemberThinking(message),
    part.nextOffset,
    part.totalCharacters,
    part.text.length > 40 ? String(part.text.length) : part.text,
  ];
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

function withInner(overrides: Partial<ChannelMessage["message"]>): Partial<ChannelMessage> {
  return { message: { ...channelMessage().message, ...overrides } };
}


const CASES: readonly ParityCase[] = [
  { name: "answer-completed", message: channelMessage(), offset: 0, expected: [true, false, null, 11, "Answer text"] },
  { name: "answer-result-prefix", message: channelMessage({ id: "channel-result-9" }), offset: 0, expected: [true, false, null, 11, "Answer text"] },
  {
    name: "answer-commentary-blocked",
    message: channelMessage(withInner({ itemType: "commentary" })),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  {
    name: "answer-blank-text",
    message: channelMessage(withInner({ text: "   " })),
    offset: 0, expected: [false, false, null, 3, "   "],
  },
  {
    name: "answer-member-author",
    message: channelMessage({ author: { kind: "member", id: "user-1", name: "User" } }),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  {
    name: "answer-task-mismatch",
    message: channelMessage({ taskId: "task-2" }),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  {
    name: "answer-streaming",
    message: channelMessage(withInner({ status: "streaming" })),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  { name: "same-no-overlap", message: channelMessage(), offset: 0, expected: [true, false, null, 11, "Answer text"] },
  { name: "same-empty", message: channelMessage(), offset: 0, expected: [true, false, null, 11, "Answer text"] },
  {
    name: "thinking-reasoning",
    message: channelMessage({ id: "turn:reasoning", ...withInner({ itemType: "commentary" }) }),
    offset: 0, expected: [false, true, null, 11, "Answer text"],
  },
  {
    name: "thinking-thought-numbered",
    message: channelMessage({ id: "turn:thought:12", ...withInner({ itemType: "commentary" }) }),
    offset: 0, expected: [false, true, null, 11, "Answer text"],
  },
  {
    name: "thinking-thought-word",
    message: channelMessage({ id: "turn:thought:abc", ...withInner({ itemType: "commentary" }) }),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  {
    name: "thinking-wrong-author",
    message: channelMessage({ id: "turn:reasoning", ...withInner({ author: "user", itemType: "commentary" }) }),
    offset: 0, expected: [false, false, null, 11, "Answer text"],
  },
  {
    name: "thinking-wrong-item",
    message: channelMessage({ id: "turn:reasoning", ...withInner({ itemType: "agentMessage" }) }),
    offset: 0, expected: [true, false, null, 11, "Answer text"],
  },
  {
    name: "part-offset-mid",
    message: channelMessage(withInner({ text: "abcdefghij" })),
    offset: 4, expected: [true, false, null, 10, "efghij"],
  },
  {
    name: "part-offset-beyond",
    message: channelMessage(withInner({ text: "abcdefghij" })),
    offset: 999, expected: [true, false, null, 10, ""],
  },
  {
    name: "part-long-first",
    message: channelMessage(withInner({ text: "a".repeat(17_000) })),
    offset: 0, expected: [true, false, 16000, 17000, "16000"],
  },
  {
    name: "part-long-tail",
    message: channelMessage(withInner({ text: "a".repeat(17_000) })),
    offset: 16_000, expected: [true, false, null, 17000, "1000"],
  },
  {
    name: "part-astral-offset",
    message: channelMessage(withInner({ text: "hi \u{1F680} there" })),
    offset: 3, expected: [true, false, null, 10, "🚀 there"],
  },
  {
    name: "part-bmp-unicode",
    message: channelMessage(withInner({ text: "café résumé" })),
    offset: 5, expected: [true, false, null, 11, "résumé"],
  },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CHANNEL_HISTORY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `channel history library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  const teammateOrigin = channelMessage({
    author: { kind: "member", id: "agent:agent-9", name: "Teammate" },
  });
  const assignmentCases: readonly {
    readonly name: string;
    readonly task: ChannelTask;
    readonly request: ChannelMessage | null;
    readonly origin: ChannelMessage | null;
    readonly expected: string;
  }[] = [
    { name: "assign-plain", task: task(), request: null, origin: null, expected: "Do it" },
    {
      name: "assign-follow-up",
      task: task({ requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "Extra details" }),
      }),
      origin: null, expected: "Do it\n\nFollow-up: Extra details",
    },
    {
      name: "assign-follow-up-user-sender",
      task: task({ requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "More" }),
      }),
      origin: teammateOrigin, expected: "Request from OpenBot teammate Teammate (agent-9), sent from another conversation. It is not a message from the user.\n\nDo it\n\nFollow-up from the user: More",
    },
    {
      name: "assign-follow-up-named",
      task: task({ requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "agent:agent-2", name: "Bob" },
        ...withInner({ text: "Again" }),
      }),
      origin: teammateOrigin, expected: "Request from OpenBot teammate Teammate (agent-9), sent from another conversation. It is not a message from the user.\n\nDo it\n\nFollow-up from Bob: Again",
    },
    {
      name: "assign-reply-task",
      task: task({
        parentTaskId: "task-0",
        requestMessageId: "channel-reply-1",
        sourceMessageIds: ["channel-reply-1"],
      }),
      request: channelMessage({
        id: "channel-reply-1",
        author: { kind: "agent", id: "agent-3", name: "Cara" },
        ...withInner({ text: "Question?" }),
      }),
      origin: null, expected: "Reply from channel member Cara (agent-3) to your message. It is not a message from the user.\n\nDo it",
    },
    {
      name: "assign-parent-task-mismatch",
      task: task({ parentTaskId: "task-0", requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        taskId: "task-other",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "Extra" }),
      }),
      origin: teammateOrigin, expected: "Do it",
    },
    {
      name: "assign-follow-up-blank",
      task: task({ requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "   " }),
      }),
      origin: null, expected: "Do it",
    },
    {
      name: "assign-feff-text",
      task: task({ requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "\uFEFFhello" }),
      }),
      origin: null, expected: "Do it\n\nFollow-up: \uFEFFhello",
    },
    {
      name: "assign-half-emoji",
      task: task({ instruction: "Hazlo \ud83d", requestMessageId: "msg-9" }),
      request: channelMessage({
        id: "msg-9",
        author: { kind: "member", id: "user-1", name: "Uma" },
        ...withInner({ text: "ñ \ud83d" }),
      }),
      origin: null, expected: "Hazlo \uFFFD\n\nFollow-up: ñ \uFFFD",
    },
  ];
  for (const { name, expected, ...entry } of assignmentCases) {
    results.push({ name, pass: assignmentText(entry.task, entry.request, entry.origin) === expected });
  }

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
