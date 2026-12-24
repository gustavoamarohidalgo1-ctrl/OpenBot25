import assert from "node:assert/strict";
import { appendFile, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import {
  CLAUDE_NO_RESPONSE_TEXT,
  claudeHistoryReader,
} from "../src/backend/claude-history";
import type { ProviderHistoryFragment, ReadProviderHistory } from "../src/backend/provider-history";
import type { NativeRecord } from "../src/backend/native-protocol-types";

type ClaudeSessionMessage = NativeRecord<"ClaudeSessionMessage">;

const differences: string[] = [];
const WAKE_TURN_ID = "332e41b7-568d-8d2c-80d7-b3c33abe7a56";
const TASK_TURN_ID = "7fc2feff-45ec-8899-98f6-0b48c5081303";

const output = resolve(import.meta.dirname, "../.openbot-build/claude-history-transcript-e2e");
const timestamp = "2026-01-02T08:45:11.250-05:00";
const text = (value: string) => ({ type: "text", text: value });
const thinking = { type: "thinking", thinking: "Reason" };
const call = { type: "tool_use", name: "Read", id: "read-1" };
const placeholder = { model: "<synthetic>", content: [text(CLAUDE_NO_RESPONSE_TEXT)] };

async function collect(reader: ReadProviderHistory, threadId: string, items: "full" | "none", limit = Infinity) {
  const fragments: ProviderHistoryFragment[] = [];
  await Effect.runPromise(
    reader({ threadId, items }, (fragment) => {
      fragments.push(fragment);
      return Effect.succeed(fragments.length < limit);
    }),
  );
  return fragments;
}

function message(type: ClaudeSessionMessage["type"], uuid: string, content: unknown): ClaudeSessionMessage {
  return {
    type,
    uuid,
    session_id: "session",
    message: { role: type, content },
    parent_tool_use_id: null,
    parent_agent_id: null,
  };
}

async function transcriptHistory(root: string) {
  const project = join(root, "projects", "fixture");
  await mkdir(project, { recursive: true });
  const reader = claudeHistoryReader({ configDirectory: root, projectDirectoryName: "fixture", indexDirectory: root });
  const user = (uuid: string, parentUuid: string | null, content: unknown) => ({
    ...message("user", uuid, content),
    parentUuid,
    timestamp,
  });
  const assistant = (uuid: string, parentUuid: string | null, content: unknown) => ({
    ...message("assistant", uuid, content),
    parentUuid,
  });
  const write = async (name: string, rows: readonly object[], partial = "") => {
    const path = join(project, `${name}.jsonl`);
    const lines = rows.map((entry) => JSON.stringify(entry)).join("\r\n");
    await writeFile(path, `{invalid\r\n${lines}\r\n${partial}`);
    return path;
  };
  const layouts = {
    preserved: { preservedMessages: { uuids: ["saved", 8], anchorUuid: "start" } },
    segment: { preservedSegment: { headUuid: "saved", tailUuid: "saved", anchorUuid: "start" } },
    missing: { preservedMessages: { uuids: ["saved", "absent"], anchorUuid: "start" } },
  };
  const results: Record<string, string[]> = {};
  for (const [name, compactMetadata] of Object.entries(layouts)) {
    const path = await write(
      name,
      [
        user("start", null, "First"),
        assistant("saved", null, "Earlier answer"),
        { type: "system", uuid: "boundary", subtype: "compact_boundary", parentUuid: "start", compactMetadata },
        user("second", "boundary", "¿Cómo? 🌔"),
        assistant("draft", "second", [text("Reading"), call]),
        user("result", "draft", [text("not a turn"), { type: "tool_result", tool_use_id: "read-1", content: "OK" }]),
        user("interrupt", "result", "[Request interrupted by user]"),
        assistant("answer", "interrupt", [text("Antes 🌙"), thinking, text("Después")]),
        { ...assistant("placeholder", "answer", ""), message: placeholder },
      ],
      JSON.stringify(user("tail", "placeholder", "Final")),
    );
    const full = await collect(reader, name, "full");
    const withPartialLine = full.map((fragment) => fragment.turnId);
    if (withPartialLine.join() !== "second,start") differences.push(`${name}: ${withPartialLine.join()}`);
    const [second, first] = full.filter((fragment) => fragment.turnId !== "tail");
    const ids = first?.items.map((item) => item.id);
    const savedIds = name === "missing" ? ["start"] : ["start", "saved"];
    if (ids?.join() !== savedIds.join()) differences.push(`${name}: ${ids?.join()}`);
    assert.deepEqual(
      second?.items.map((item) => [item.id, item.text, item.status, item.phase]),
      [
        ["second", undefined, undefined, undefined],
        ["draft", "Reading", undefined, "commentary"],
        ["read-1", undefined, "in_progress", undefined],
        ["read-1", "OK", "completed", undefined],
        ["answer:narration", "Antes 🌙\n", undefined, "commentary"],
        ["answer:reasoning", "Reason", undefined, "commentary"],
        ["answer", "Después", undefined, undefined],
      ],
    );
    await appendFile(path, "\n");
    const metadata = await collect(reader, name, "none");
    assert.ok(metadata.every((fragment) => fragment.complete && fragment.items.length === 0));
    results[name] = metadata.map((fragment) => fragment.turnId);
    assert.deepEqual(results[name], ["tail", "second", "start"]);
  }
  const answers = ["Hello", "🌎", "A"];
  for (const [index, answer] of answers.entries()) {
    const name = `thinking-first-${index}`;
    const rows = [user("prompt", null, "Prompt"), assistant("answer", "prompt", [thinking, text(answer)])];
    await write(name, rows);
    const fileTurns = await collect(reader, name, "full");
    const replies = (turns: ProviderHistoryFragment[]) =>
      turns.flatMap((turn) =>
        turn.items.filter((item) => item.type === "agentMessage").map((item) => [item.text, item.phase]),
      );
    assert.deepEqual(replies(fileTurns), [
      ["Reason", "commentary"],
      [answer, undefined],
    ]);
  }
  await write("marked", [user("marked", null, "\uFEFF<command-name>Literal")]);
  const markedTurn = await collect(reader, "marked", "full");
  assert.equal(markedTurn[0]?.items.length, 0);
  await write("notifications", [
    {
      ...user("task", null, "<task-notification><task-id>t1</task-id>"),
      origin: { kind: "task-notification", runId: "r1" },
    },
    assistant("task-reply", "task", "Complete"),
    user("wake", "task-reply", "<task-notification>Ready"),
    { ...assistant("wake-reply", "wake", "Ready"), message: { id: "api-id", content: "Ready" } },
  ]);
  const notifications = await collect(reader, "notifications", "full");
  assert.deepEqual(
    notifications.map((fragment) => fragment.liveTurnId),
    [WAKE_TURN_ID, TASK_TURN_ID],
  );
  await write("chunked", [
    user("question", null, "Question"),
    ...Array.from({ length: 51 }, (_, i) => assistant(`answer-${i}`, i === 0 ? "question" : `answer-${i - 1}`, "Text")),
  ]);
  const stopped = await collect(reader, "chunked", "full", 1);
  assert.equal(stopped.length, 1);
  assert.equal(stopped[0]?.complete, false);
  const complete = await collect(reader, "chunked", "full");
  assert.deepEqual(
    complete.map((item) => [item.itemOffset, item.items.length, item.complete]),
    [
      [0, 50, false],
      [50, 2, true],
    ],
  );
  assert.equal(complete[0]?.items.at(-1)?.phase, "commentary");
  assert.equal(complete[1]?.items.at(-1)?.phase, undefined);
  return {
    layouts: results,
    thinkingFirst: answers,
    notifications: notifications.map((item) => item.turnId),
    chunks: complete.map((item) => item.items.length),
  };
}

await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "fixture-"));
try {
  const transcript = await transcriptHistory(root);
  const report = { passed: differences.length === 0, differences, transcript };
  await writeFile(join(output, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  assert.deepEqual(differences, []);
} finally {
  await rm(root, { recursive: true, force: true });
}
