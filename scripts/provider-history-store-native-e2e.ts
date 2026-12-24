import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { isPlainJsonValue } from "../src/backend/native-guards";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/provider-history-store");
const providerHistoryStoreOps = callNative.api;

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

function directChecks(): void {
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

  directChecks();
  results.push({ name: "roster-rows", pass: true });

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
