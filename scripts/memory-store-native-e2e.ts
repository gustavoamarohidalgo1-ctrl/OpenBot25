import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { ConversationMemoryChange } from "@openbot/contracts/ipc";
import { callNative, operations as memoryStoreOps } from "../src/backend/memory-store-native";
import { bridgeValue } from "../src/backend/rust-backend";

function addChangesNative(
  changes: ReadonlyMap<string, readonly ConversationMemoryChange[]>,
  agentId: string,
  added: readonly ConversationMemoryChange[],
) {
  return callNative.decode("addChangesNative", { op: "addChanges", entries: [...changes], agentId, added });
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/memory-store-native-e2e");

function libraryFile(): "openbot_memory_store.dll" | "libopenbot_memory_store.dylib" | "libopenbot_memory_store.so" {
  if (process.platform === "win32") return "openbot_memory_store.dll";
  if (process.platform === "darwin") return "libopenbot_memory_store.dylib";
  return "libopenbot_memory_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MEMORY_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `memory store library not found at ${libraryPath}`);

  let directPass = memoryStoreOps.foldMemoryTextNative("Hello") === "hello";
  try {
    assert.deepStrictEqual(memoryStoreOps.reviewSiteNative("example.com"), { site: "example.com" });
    assert.deepStrictEqual(memoryStoreOps.reviewSiteNative(null), {});
    const change = { memoryId: "m1", action: "saved" as const, text: "hello" };
    assert.deepStrictEqual(
      addChangesNative(new Map([["agent-1", [change]]]), "agent-1", [{ ...change, memoryId: "m2" }]),
      [["agent-1", [change, { ...change, memoryId: "m2" }]]],
    );
    assert.deepStrictEqual(addChangesNative(new Map(), "agent-2", []), []);
    assert.deepStrictEqual(addChangesNative(new Map(), "agent-2", [change]), [["agent-2", [change]]]);
  } catch {
    directPass = false;
  }
  process.env.OPENBOT_MEMORY_STORE_DISABLED = "1";
  directPass =
    directPass &&
    memoryStoreOps.foldMemoryTextNative("Hello") === undefined &&
    memoryStoreOps.reviewSiteNative("example.com") === undefined &&
    addChangesNative(new Map(), "agent-1", []) === undefined;
  delete process.env.OPENBOT_MEMORY_STORE_DISABLED;
  results.push({ name: "direct-native-and-disabled", pass: directPass });

  const transformPass =
    JSON.stringify(
      memoryStoreOps.refusedChangesNative({
        type: "remember",
        previous: null,
        previousExists: false,
        hasDuplicateText: false,
        text: "call mom",
        memoryId: null,
        duplicateMemoryId: null,
        callId: "c1",
        identifierLimit: INPUT_LIMITS.identifier,
      }),
    ) === '[{"memoryId":"unsaved-c1","action":"notChanged","text":"call mom"}]' &&
    JSON.stringify(
      memoryStoreOps.refusedChangesNative({
        type: "forget",
        previous: { id: "m1", text: "old" },
        previousExists: true,
        hasDuplicateText: false,
        text: null,
        memoryId: "m1",
        duplicateMemoryId: null,
        callId: "c2",
        identifierLimit: INPUT_LIMITS.identifier,
      }),
    ) === '[{"memoryId":"m1","action":"notChanged","text":"old"}]' &&
    JSON.stringify(
      memoryStoreOps.committedChangesNative({
        type: "remember",
        previous: { id: "m1", text: "old" },
        currentExists: false,
        current: { id: "m1", text: "new" },
        newMemories: [],
        previousIds: null,
      }),
    ) === '[{"memoryId":"m1","action":"updated","text":"new","previousText":"old"}]' &&
    JSON.stringify(
      memoryStoreOps.committedChangesNative({
        type: "remember",
        previous: null,
        currentExists: false,
        current: null,
        newMemories: [
          { id: "m1", text: "one", origin: "automatic" },
          { id: "m2", text: "two", origin: "manual" },
        ],
        previousIds: ["m1"],
      }),
    ) === '[{"memoryId":"m2","action":"saved","text":"two"}]';
  results.push({ name: "refused-committed-changes", pass: transformPass });

  const projected = memoryStoreOps.projectedMemoriesNative({
    memories: [
      { id: "m1", text: "first", updatedAt: "t1" },
      { id: "m2", text: "second", updatedAt: "t2" },
    ],
    changedElsewhere: ["m2"],
    mutations: [
      {
        type: "remember",
        callId: "c1",
        text: "first updated",
        memoryId: "m1",
        hasExpected: true,
        expectedUpdatedAt: "t1",
      },
      {
        type: "remember",
        callId: "c2",
        text: "brand new",
        memoryId: null,
        hasExpected: false,
        expectedUpdatedAt: null,
      },
    ],
    reservedCallIds: ["c3"],
  });
  results.push({
    name: "projected-memories",
    pass:
      JSON.stringify(projected) ===
      JSON.stringify([
        { id: "m1", text: "first updated", updatedAt: null },
        { id: "m2", text: null, updatedAt: null },
        { id: "staged:c2", text: "brand new", updatedAt: null },
        { id: "reserved:c3", text: null, updatedAt: null },
      ]),
  });

  results.push({
    name: "fold-and-similar",
    pass:
      memoryStoreOps.foldMemoryTextNative("  Héllo   “World”  ") === "héllo 'world'" &&
      memoryStoreOps.foldMemoryTextNative("a\u2014b") === "a-b" &&
      memoryStoreOps.onlySimilarIndexNative("ana", ["ana", "bob", "ana"]) === null &&
      memoryStoreOps.onlySimilarIndexNative("bob", ["ana", "bob"]) === 1,
  });

  const recallTrim = (lengths: readonly number[], budget: number) =>
    bridgeValue({ op: "memoryFlow.recallTrim", lengths, budget });
  results.push({
    name: "recall-trim-count",
    pass:
      recallTrim([10, 500, 900, 2000], 1000) === 2 && recallTrim([2000], 1000) === 0 && recallTrim([5, 6], 1000) === 1,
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
