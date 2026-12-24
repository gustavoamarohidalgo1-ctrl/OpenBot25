import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/database-core");
const databaseCoreOps = callNative.api;
const chunkRangesNative = (count: number, size: number) =>
  callNative.select("envelope", { op: "chunkRanges", count, size })?.ranges;

const OUT = resolve(import.meta.dirname, "../.openbot-build/database-core-native-e2e");

function libraryFile(): "openbot_database_core.dll" | "libopenbot_database_core.dylib" | "libopenbot_database_core.so" {
  if (process.platform === "win32") return "openbot_database_core.dll";
  if (process.platform === "darwin") return "libopenbot_database_core.dylib";
  return "libopenbot_database_core.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("chunk-ranges", () => {
    assert.deepStrictEqual(chunkRangesNative(0, 500), []);
    assert.deepStrictEqual(chunkRangesNative(3, 2), [
      [0, 2],
      [2, 3],
    ]);
    assert.deepStrictEqual(chunkRangesNative(1000, 500), [
      [0, 500],
      [500, 1000],
    ]);
    assert.strictEqual(chunkRangesNative(3, 0), undefined);
  });
  check("placeholders-and-bounds", () => {
    assert.strictEqual(databaseCoreOps.placeholdersNative(3), "?, ?, ?");
    assert.strictEqual(databaseCoreOps.placeholdersNative(0), "");
    assert.deepStrictEqual(databaseCoreOps.threadAttachmentBoundsNative("thread-9"), {
      low: "thread-9:",
      high: "thread-9;",
    });
    assert.strictEqual(databaseCoreOps.receiptRowValidNative({ isRecord: true, hasSeq: true, hasResult: true }), true);
    assert.strictEqual(
      databaseCoreOps.receiptRowValidNative({ isRecord: true, hasSeq: false, hasResult: true }),
      false,
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_DATABASE_CORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `database core library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_DATABASE_CORE_DISABLED = "1";
  const disabledUndefined =
    chunkRangesNative(1, 1) === undefined &&
    databaseCoreOps.placeholdersNative(1) === undefined &&
    databaseCoreOps.threadAttachmentBoundsNative("t") === undefined &&
    databaseCoreOps.receiptRowValidNative({ isRecord: true, hasSeq: true, hasResult: true }) === undefined;
  delete process.env.OPENBOT_DATABASE_CORE_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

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
