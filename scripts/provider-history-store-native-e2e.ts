import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  compactedItemJson,
  decodeProviderHistoryStagedItems,
  decodeProviderHistoryStagedTurnPage,
  providerHistoryStagedLimit,
} from "../src/backend/database/provider-history-store";
import { callNative, operations as providerHistoryStoreOps } from "../src/backend/database/provider-history-store-native";
import { isPlainJsonValue } from "../src/backend/native-guards";

function unclaimedThreadsNative(
  rows: readonly DynamicRecord[],
): { readonly threadId: string; readonly agentId: string }[] | undefined {
  const prepared: DynamicRecord[] = [];
  for (const row of rows) {
    const fields = { threadId: row.thread_id, agentId: row.agent_id };
    if (!Object.values(fields).every((value) => value === undefined || isPlainJsonValue(value))) {
      return undefined;
    }
    prepared.push(fields);
  }
  return callNative.decode("unclaimedThreadsNative", { op: "unclaimedThreads", rows: prepared });
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-history-store-native-e2e");

function libraryFile():
  | "openbot_provider_history_store.dll"
  | "libopenbot_provider_history_store.dylib"
  | "libopenbot_provider_history_store.so" {
  if (process.platform === "win32") return "openbot_provider_history_store.dll";
  if (process.platform === "darwin") return "libopenbot_provider_history_store.dylib";
  return "libopenbot_provider_history_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly name: string; readonly error: string };
const unavailable = { name: "Error", error: "Native operation is unavailable." };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return cause instanceof Error
      ? { name: cause.name, error: cause.message }
      : { name: typeof cause, error: String(cause) };
  }
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
  readonly expected: Outcome;
  readonly disabled?: Outcome;
}

function turnRow(overrides: Partial<DynamicRecord> = {}): DynamicRecord {
  return {
    session_id: "sess-1",
    turn_id: "turn-1",
    turn_status: "completed",
    turn_started_at: 1000,
    complete: 1,
    imported: 0,
    updated_at: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function itemRow(itemJson: string, overrides: Partial<DynamicRecord> = {}): DynamicRecord {
  return {
    session_id: "sess-1",
    turn_id: "turn-1",
    item_key: "key-1",
    item_index: 0,
    item_json: itemJson,
    imported: 1,
    updated_at: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function compactedCase(name: string, text: string): DecodeCase {
  const digest = JSON.stringify(`sha256:${createHash("sha256").update(text).digest("hex")}`);
  return {
    name,
    run: () =>
      outcome(() => ({
        stored: compactedItemJson(text),
        direct: providerHistoryStoreOps.compactedItemJsonNative(text),
      })),
    expected: { value: { stored: digest, direct: digest } },
    disabled: { value: { stored: digest, direct: undefined } },
  };
}

function limitCase(name: string, limit: number | undefined, value: number): DecodeCase {
  return { name, run: () => outcome(() => providerHistoryStagedLimit(limit)), expected: { value } };
}

const firstTurn = {
  sessionId: "sess-1",
  turnId: "turn-1",
  status: "completed",
  startedAt: 1000,
  complete: true,
  imported: false,
  updatedAt: "2026-01-01T00:00:00.000Z",
};
const stagedItem = {
  sessionId: "sess-1",
  turnId: "turn-1",
  itemKey: "key-1",
  itemIndex: 0,
  imported: true,
  updatedAt: "2026-01-01T00:00:00.000Z",
};

const CASES: readonly DecodeCase[] = [
  compactedCase("compacted-empty", ""),
  compactedCase("compacted-hello", "hello"),
  compactedCase("compacted-unicode", "héllo 😀 world"),
  compactedCase("compacted-long", "x".repeat(5000)),
  limitCase("limit-default", undefined, 50),
  limitCase("limit-zero", 0, 1),
  limitCase("limit-normal", 7, 7),
  limitCase("limit-capped", 9999, 500),
  limitCase("limit-floor", 2.9, 2),
  limitCase("limit-nan", Number.NaN, 50),
  limitCase("limit-infinity", Number.POSITIVE_INFINITY, 50),
  limitCase("limit-negative", -5, 1),
  {
    name: "turn-page-basic",
    expected: {
      value: {
        turns: [
          firstTurn,
          { ...firstTurn, turnId: "turn-2", status: null, startedAt: null, complete: false, imported: true },
        ],
        nextCursor: null,
      },
    },
    run: () =>
      outcome(() =>
        decodeProviderHistoryStagedTurnPage([
          turnRow(),
          turnRow({ turn_id: "turn-2", turn_status: null, turn_started_at: null, complete: 0, imported: 1 }),
        ]),
      ),
  },
  {
    name: "turn-page-next-cursor",
    expected: {
      value: {
        turns: [firstTurn, { ...firstTurn, turnId: "turn-2", startedAt: 2000 }],
        nextCursor: { startedAt: 2000, turnId: "turn-2" },
      },
    },
    run: () =>
      outcome(() =>
        decodeProviderHistoryStagedTurnPage([turnRow(), turnRow({ turn_id: "turn-2", turn_started_at: 2000 })], 2),
      ),
  },
  {
    name: "turn-page-empty",
    expected: { value: { turns: [], nextCursor: null } },
    run: () => outcome(() => decodeProviderHistoryStagedTurnPage([])),
  },
  {
    name: "turn-page-bad-row-throws",
    expected: unavailable,
    run: () => outcome(() => decodeProviderHistoryStagedTurnPage([turnRow({ session_id: 42 })])),
  },
  {
    name: "turn-page-bad-status-throws",
    expected: unavailable,
    run: () => outcome(() => decodeProviderHistoryStagedTurnPage([turnRow({ turn_status: 5 })])),
  },
  {
    name: "staged-item-agent-message",
    expected: { value: [{ ...stagedItem, item: { type: "agentMessage", id: "i1", text: "hello" } }] },
    run: () =>
      outcome(() =>
        decodeProviderHistoryStagedItems([itemRow(JSON.stringify({ type: "agentMessage", id: "i1", text: "hello" }))]),
      ),
  },
  {
    name: "staged-item-reasoning",
    expected: {
      value: [
        {
          ...stagedItem,
          item: { type: "agentMessage", id: "i2", phase: "commentary", summary: ["thinking"], text: "thinking" },
        },
      ],
    },
    run: () =>
      outcome(() =>
        decodeProviderHistoryStagedItems([
          itemRow(JSON.stringify({ type: "reasoning", id: "i2", summary: ["thinking"] })),
        ]),
      ),
  },
  {
    name: "staged-item-compacted-throws",
    expected: unavailable,
    run: () => outcome(() => decodeProviderHistoryStagedItems([itemRow(compactedItemJson("{}"))])),
  },
  {
    name: "staged-item-bad-json-throws",
    expected: unavailable,
    run: () => outcome(() => decodeProviderHistoryStagedItems([itemRow("{oops")])),
  },
  {
    name: "staged-item-missing-type-throws",
    expected: unavailable,
    run: () => outcome(() => decodeProviderHistoryStagedItems([itemRow(JSON.stringify({ id: "i3" }))])),
  },
];

function compare(entry: DecodeCase): void {
  process.env.OPENBOT_PROVIDER_HISTORY_STORE_DISABLED = "1";
  const disabledBefore = entry.run();
  delete process.env.OPENBOT_PROVIDER_HISTORY_STORE_DISABLED;
  const native = entry.run();
  process.env.OPENBOT_PROVIDER_HISTORY_STORE_DISABLED = "1";
  const disabledAfter = entry.run();
  delete process.env.OPENBOT_PROVIDER_HISTORY_STORE_DISABLED;
  let pass = true;
  try {
    assert.deepStrictEqual(native, entry.expected);
    assert.deepStrictEqual(disabledBefore, entry.disabled ?? unavailable);
    assert.deepStrictEqual(disabledAfter, entry.disabled ?? unavailable);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

function directChecks(): void {
  assert.strictEqual(providerHistoryStoreOps.isCompactedItemJsonNative('"sha256:abc"'), true);
  assert.strictEqual(providerHistoryStoreOps.isCompactedItemJsonNative('{"type":"agentMessage"}'), false);

  assert.deepStrictEqual(
    unclaimedThreadsNative([
      { thread_id: "t1", agent_id: "a1" },
      { thread_id: "t2", agent_id: "a2" },
    ]),
    [
      { threadId: "t1", agentId: "a1" },
      { threadId: "t2", agentId: "a2" },
    ],
  );
  assert.strictEqual(unclaimedThreadsNative([{ thread_id: 5, agent_id: "a1" }]), undefined);
  assert.deepStrictEqual(providerHistoryStoreOps.latestAgentsNative('{"agents":[1,2]}'), [1, 2]);
  assert.deepStrictEqual(providerHistoryStoreOps.latestAgentsNative('{"foo":1}'), []);
  assert.deepStrictEqual(providerHistoryStoreOps.latestAgentsNative("[]"), []);
  assert.strictEqual(providerHistoryStoreOps.latestAgentsNative("{oops"), undefined);
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROVIDER_HISTORY_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `provider history store library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  directChecks();

  results.push({
    name: "roster-change-and-sql",
    pass:
      providerHistoryStoreOps.agentRowChangedNative({
        hasStored: false,
        storedSortOrder: null,
        index: 0,
        storedJson: null,
        json: "{}",
      }) === true &&
      providerHistoryStoreOps.agentRowChangedNative({
        hasStored: true,
        storedSortOrder: 1,
        index: 1,
        storedJson: "{}",
        json: "{}",
      }) === false &&
      JSON.stringify(providerHistoryStoreOps.staleAgentIdsNative(["a1", "a2", "a3"], ["a2"])) === '["a1","a3"]' &&
      providerHistoryStoreOps.distinctAggregateTypesSqlNative()?.startsWith("WITH RECURSIVE types(t) AS (") === true &&
      providerHistoryStoreOps.pruneRosterSqlNative()?.selectSql ===
        "SELECT command_id FROM orchestration_events WHERE \n    aggregate_type = 'agents' AND aggregate_id = 'agents' AND sequence < ?\n      AND event_type <> 'agent.model-changed'",
  });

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
