import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { AgentMemorySelection } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { agentMemorySelectionNative } = nativeInlineAdapter("agent-memory-store", "openbot_native_agent_memory_store_v1").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-memory-store-native-e2e");

function libraryFile():
  | "openbot_agent_memory_store.dll"
  | "libopenbot_agent_memory_store.dylib"
  | "libopenbot_agent_memory_store.so" {
  if (process.platform === "win32") return "openbot_agent_memory_store.dll";
  if (process.platform === "darwin") return "libopenbot_agent_memory_store.dylib";
  return "libopenbot_agent_memory_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly actual: AgentMemorySelection | typeof REFUSED;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const REFUSED = null;

function selectionRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    memory_id: "memory-1",
    inclusion: "essential",
    user_controlled: 1,
    revision: 3,
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly row: DynamicRecord;
  readonly expected: AgentMemorySelection | typeof REFUSED;
}

const { revision: _revision, ...rowWithoutRevision } = selectionRow();
const CASES: readonly DecodeCase[] = [
  {
    name: "selection-essential-user",
    row: selectionRow(),
    expected: { memoryId: "memory-1", inclusion: "essential", userControlled: true, revision: 3 },
  },
  {
    name: "selection-searchable-agent",
    row: selectionRow({ inclusion: "searchable", user_controlled: 0 }),
    expected: { memoryId: "memory-1", inclusion: "searchable", userControlled: false, revision: 3 },
  },
  { name: "selection-invalid-inclusion-refused", row: selectionRow({ inclusion: "bogus" }), expected: REFUSED },
  { name: "selection-numeric-memory-refused", row: selectionRow({ memory_id: 5 }), expected: REFUSED },
  { name: "selection-string-user-controlled-refused", row: selectionRow({ user_controlled: "1" }), expected: REFUSED },
  {
    name: "selection-float-revision",
    row: selectionRow({ revision: 2.5 }),
    expected: { memoryId: "memory-1", inclusion: "essential", userControlled: true, revision: 2.5 },
  },
  { name: "selection-missing-revision-refused", row: rowWithoutRevision, expected: REFUSED },
];

function decoded(row: DynamicRecord): AgentMemorySelection | typeof REFUSED {
  try {
    return agentMemorySelectionNative(row) ?? REFUSED;
  } catch {
    return REFUSED;
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_MEMORY_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent memory store library not found at ${libraryPath}`);

  for (const { name, row, expected } of CASES) {
    const actual = decoded(row);
    results.push({ name, actual, pass: isDeepStrictEqual(actual, expected) });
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
