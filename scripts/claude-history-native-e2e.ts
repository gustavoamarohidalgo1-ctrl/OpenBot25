import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { claudeHistoryReader, decodeTranscriptRow } from "../src/backend/claude-history";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import type { ProviderHistoryFragment } from "../src/backend/provider-history";

const claudeHistoryOps = nativeAdapter("claude-history").required;

type ClaudeSessionMessage = NativeRecord<"ClaudeSessionMessage">;

const OUT = resolve(import.meta.dirname, "../.openbot-build/claude-history-native-e2e");

function libraryFile():
  | "openbot_claude_history.dll"
  | "libopenbot_claude_history.dylib"
  | "libopenbot_claude_history.so" {
  if (process.platform === "win32") return "openbot_claude_history.dll";
  if (process.platform === "darwin") return "libopenbot_claude_history.dylib";
  return "libopenbot_claude_history.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

async function outcome(run: () => Promise<unknown>): Promise<Outcome> {
  try {
    return { value: await run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function sessionMessage(
  type: ClaudeSessionMessage["type"],
  uuid: string,
  content: unknown,
  extra: Partial<ClaudeSessionMessage> = {},
): ClaudeSessionMessage {
  return {
    type,
    uuid,
    session_id: "session-1",
    message: { role: type, content },
    parent_tool_use_id: null,
    parent_agent_id: null,
    ...extra,
  };
}

async function historyFragments(messages: ClaudeSessionMessage[], includeItems: boolean) {
  const root = await mkdtemp(join(OUT, "history-"));
  try {
    const project = join(root, "projects", "fixture");
    await mkdir(project, { recursive: true });
    const rows = messages.map((message, index) => ({ ...message, parentUuid: messages[index - 1]?.uuid ?? null }));
    await writeFile(join(project, "session-1.jsonl"), rows.map((row) => `${JSON.stringify(row)}\n`).join(""));
    const reader = claudeHistoryReader({ configDirectory: root, projectDirectoryName: "fixture", indexDirectory: root });
    const fragments: ProviderHistoryFragment[] = [];
    await Effect.runPromise(
      reader({ threadId: "session-1", items: includeItems ? "full" : "none" }, (fragment) => {
        fragments.unshift({
          ...fragment,
          items: fragment.items.filter((item) => item.type === "userMessage" || item.type === "agentMessage"),
        });
        return Effect.succeed(true);
      }),
    );
    return fragments;
  } finally {
    await rm(root, { recursive: true, force: true });
  }
}

const startedAt = async (timestamp: string) =>
  (await historyFragments([sessionMessage("user", "u1", "hi", { timestamp })], false))[0]?.startedAt;

const CASES: readonly { readonly name: string; readonly run: () => Promise<Outcome> }[] = [
  {
    name: "transcript-row-normal",
    run: () =>
      outcome(async () =>
        decodeTranscriptRow({
          seq: 1,
          uuid: "u1",
          type: "user",
          offset: 0,
          length: 42,
          session_id: "session-1",
        }),
      ),
  },
  {
    name: "transcript-row-bad-type-throws",
    run: () =>
      outcome(async () =>
        decodeTranscriptRow({ seq: 1, uuid: "u1", type: "bogus", offset: 0, length: 42, session_id: null }),
      ),
  },
  {
    name: "sanitize-path",
    run: () => outcome(async () => claudeHistoryOps.sanitizeProjectPathNative("/Users/test/.claude/projects/-Users-test")),
  },
  { name: "sanitize-astral", run: () => outcome(async () => claudeHistoryOps.sanitizeProjectPathNative("a👍b")) },
  { name: "timestamp-iso-z", run: () => outcome(() => startedAt("2026-01-01T08:00:00.000Z")) },
  { name: "timestamp-date-only", run: () => outcome(() => startedAt("2026-01-01")) },
  { name: "timestamp-feb29-rollover", run: () => outcome(() => startedAt("2026-02-29T00:00:00Z")) },
  {
    name: "fragments-simple-turn",
    run: () =>
      outcome(() =>
        historyFragments(
          [
            sessionMessage("user", "u1", [{ type: "text", text: "hi" }], {
              timestamp: "2026-01-01T08:00:00.000Z",
            }),
            sessionMessage("assistant", "a1", [{ type: "text", text: "hello" }], {
              timestamp: "2026-01-01T08:01:00.000Z",
            }),
          ],
          true,
        ),
      ),
  },
  {
    name: "fragments-thinking-flow",
    run: () =>
      outcome(() =>
        historyFragments(
          [
            sessionMessage("user", "u1", [{ type: "text", text: "question" }]),
            sessionMessage("assistant", "a1", [
              { type: "text", text: "pre " },
              { type: "thinking", thinking: "hmm" },
              { type: "text", text: "answer" },
              { type: "tool_use", id: "t1", name: "search", input: {} },
            ]),
          ],
          true,
        ),
      ),
  },
  {
    name: "fragments-compaction-skip",
    run: () =>
      outcome(() =>
        historyFragments(
          [
            sessionMessage("user", "u1", [
              {
                type: "text",
                text: "This session is being continued from a previous conversation that ran out of context. Summary follows.",
              },
            ]),
            sessionMessage("assistant", "a1", [{ type: "text", text: "hidden" }]),
            sessionMessage("user", "u2", [{ type: "text", text: "new question" }]),
            sessionMessage("assistant", "a2", [{ type: "text", text: "visible" }]),
          ],
          true,
        ),
      ),
  },
  {
    name: "fragments-no-items",
    run: () =>
      outcome(() =>
        historyFragments(
          [
            sessionMessage("user", "u1", [{ type: "text", text: "hi" }]),
            sessionMessage("assistant", "a1", [{ type: "text", text: "hello" }]),
          ],
          false,
        ),
      ),
  },
  {
    name: "fragments-placeholder-skipped",
    run: () =>
      outcome(() =>
        historyFragments(
          [
            sessionMessage("user", "u1", [{ type: "text", text: "hi" }]),
            sessionMessage("assistant", "a1", [{ type: "text", text: "No response requested." }], {
              message: { model: "<synthetic>", content: [{ type: "text", text: "No response requested." }] },
            }),
          ],
          true,
        ),
      ),
  },
];

const unavailable = { error: "Native operation is unavailable." };

const turn = (turnId: string, startedAt: number, items: ProviderHistoryFragment["items"]): Outcome => ({
  value: [
    {
      turnId,
      startedAt,
      status: "completed",
      complete: true,
      ...(items.length > 0 ? { itemOffset: 0 } : {}),
      items,
    },
  ],
});
const userItem = (id: string, text: string) => ({
  id,
  type: "userMessage",
  clientId: id,
  content: [{ type: "text", text }],
});

const expected: Record<string, Outcome> = {
  "transcript-row-normal": {
    value: { seq: 1, uuid: "u1", type: "user", offset: 0, length: 42, session_id: "session-1" },
  },
  "transcript-row-bad-type-throws": unavailable,
  "sanitize-path": { value: "-Users-test--claude-projects--Users-test" },
  "sanitize-astral": { value: "a--b" },
  "timestamp-iso-z": { value: Date.UTC(2026, 0, 1, 8) / 1000 },
  "timestamp-date-only": { value: Date.UTC(2026, 0, 1) / 1000 },
  "timestamp-feb29-rollover": { value: Date.UTC(2026, 2, 1) / 1000 },
  "fragments-simple-turn": turn("u1", Date.UTC(2026, 0, 1, 8) / 1000, [
    userItem("u1", "hi"),
    { id: "a1", type: "agentMessage", text: "hello" },
  ]),
  "fragments-thinking-flow": turn("u1", 1, [
    userItem("u1", "question"),
    { id: "a1:narration", type: "agentMessage", phase: "commentary", text: "pre \n" },
    { id: "a1:reasoning", type: "agentMessage", phase: "commentary", text: "hmm" },
    { id: "a1", type: "agentMessage", phase: "commentary", text: "answer" },
  ]),
  "fragments-compaction-skip": turn("u2", 3, [
    userItem("u2", "new question"),
    { id: "a2", type: "agentMessage", text: "visible" },
  ]),
  "fragments-no-items": turn("u1", 1, []),
  "fragments-placeholder-skipped": turn("u1", 1, [userItem("u1", "hi")]),
};

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CLAUDE_HISTORY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `claude history library not found at ${libraryPath}`);

  delete process.env.OPENBOT_CLAUDE_HISTORY_DISABLED;

  for (const entry of CASES) {
    try {
      assert.deepStrictEqual(await entry.run(), expected[entry.name]);
      results.push({ name: entry.name, pass: true });
    } catch (cause) {
      results.push({ name: entry.name, pass: false, detail: String(cause) });
    }
  }

  const directPass = typeof claudeHistoryOps.claudeDerivedTurnIdNative("seed-1") === "string";
  process.env.OPENBOT_CLAUDE_HISTORY_DISABLED = "1";
  assert.throws(() => claudeHistoryOps.claudeDerivedTurnIdNative("seed-1"), /Native operation is unavailable/u);
  delete process.env.OPENBOT_CLAUDE_HISTORY_DISABLED;
  results.push({ name: "direct-native-and-disabled", pass: directPass });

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
