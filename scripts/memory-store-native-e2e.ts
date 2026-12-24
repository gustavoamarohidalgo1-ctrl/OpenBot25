import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { operations as memoryStoreOps } from "../src/backend/memory-store-native";
import { bridgeValue } from "../src/backend/rust-backend";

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
  process.env.OPENBOT_MEMORY_STORE_DISABLED = "1";
  directPass = directPass && memoryStoreOps.foldMemoryTextNative("Hello") === undefined;
  delete process.env.OPENBOT_MEMORY_STORE_DISABLED;
  results.push({ name: "direct-native-and-disabled", pass: directPass });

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
