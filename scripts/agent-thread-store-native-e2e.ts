import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { AgentThreadRecord } from "../src/backend/agent-threads/agent-thread-store";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-thread-store-native-e2e");

function libraryFile():
  | "openbot_agent_thread_store.dll"
  | "libopenbot_agent_thread_store.dylib"
  | "libopenbot_agent_thread_store.so" {
  if (process.platform === "win32") return "openbot_agent_thread_store.dll";
  if (process.platform === "darwin") return "libopenbot_agent_thread_store.dylib";
  return "libopenbot_agent_thread_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: AgentThreadRecord } | { readonly error: string };

function outcome(run: () => AgentThreadRecord): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function threadRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    task_id: "task-1",
    agent_id: "agent-1",
    thread_id: "thread-1",
    origin: "user",
    title: "Chat",
    title_source: "auto",
    outcome: null,
    error: null,
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T01:00:00.000Z",
    archived_at: null,
    branch_source_thread_id: null,
    branch_source_message_id: null,
    branch_through_message_id: null,
    routine_id: null,
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const EXPECTED: Readonly<Record<string, Outcome>> = {
  "thread-normal": {
    "value": {
      "taskId": "task-1",
      "agentId": "agent-1",
      "threadId": "thread-1",
      "origin": "user",
      "title": "Chat",
      "titleSource": "auto",
      "outcome": null,
      "error": null,
      "createdAt": "2026-01-01T00:00:00.000Z",
      "updatedAt": "2026-01-01T01:00:00.000Z",
      "closedAt": null,
      "branch": null,
      "routineId": null
    }
  },
  "thread-branch-outcome-routine": {
    "value": {
      "taskId": "task-1",
      "agentId": "agent-1",
      "threadId": "thread-1",
      "origin": "agent",
      "title": "Chat",
      "titleSource": "user",
      "outcome": "completed",
      "error": "boom",
      "createdAt": "2026-01-01T00:00:00.000Z",
      "updatedAt": "2026-01-01T01:00:00.000Z",
      "closedAt": "2026-01-02T00:00:00.000Z",
      "branch": {
        "sourceThreadId": "thread-0",
        "sourceMessageId": "message-0",
        "throughMessageId": "message-9"
      },
      "routineId": "routine-1"
    }
  },
  "thread-incomplete-branch-throws": {
    "error": "Native operation is unavailable."
  },
  "thread-invalid-origin-throws": {
    "error": "Native operation is unavailable."
  },
  "thread-invalid-title-source-throws": {
    "error": "Native operation is unavailable."
  },
  "thread-invalid-outcome-throws": {
    "error": "Native operation is unavailable."
  },
  "thread-missing-title-throws": {
    "error": "Native operation is unavailable."
  }
};

const decodeThread = (row: DynamicRecord): AgentThreadRecord => {
  const record = bridgeValue(JSON.parse(JSON.stringify({ op: "agentStoreLogic.thread", row })));
  return requireNative(nativeDocument<AgentThreadRecord>("json", JSON.stringify(record)));
};

const CASES: readonly DecodeCase[] = [
  { name: "thread-normal", run: () => outcome(() => decodeThread(threadRow())) },
  {
    name: "thread-branch-outcome-routine",
    run: () =>
      outcome(() =>
        decodeThread(
          threadRow({
            origin: "agent",
            title_source: "user",
            outcome: "completed",
            error: "boom",
            archived_at: "2026-01-02T00:00:00.000Z",
            branch_source_thread_id: "thread-0",
            branch_source_message_id: "message-0",
            branch_through_message_id: "message-9",
            routine_id: "routine-1",
          }),
        ),
      ),
  },
  {
    name: "thread-incomplete-branch-throws",
    run: () => outcome(() => decodeThread(threadRow({ branch_source_thread_id: "thread-0" }))),
  },
  {
    name: "thread-invalid-origin-throws",
    run: () => outcome(() => decodeThread(threadRow({ origin: "bogus" }))),
  },
  {
    name: "thread-invalid-title-source-throws",
    run: () => outcome(() => decodeThread(threadRow({ title_source: "bogus" }))),
  },
  {
    name: "thread-invalid-outcome-throws",
    run: () => outcome(() => decodeThread(threadRow({ outcome: "bogus" }))),
  },
  {
    name: "thread-missing-title-throws",
    run: () => {
      const { title: _title, ...row } = threadRow();
      return outcome(() => decodeThread(row));
    },
  },
];

function compare(entry: DecodeCase): void {
  let pass = true;
  try {
    assert.deepStrictEqual(entry.run(), EXPECTED[entry.name]);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_THREAD_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent thread store library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);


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
