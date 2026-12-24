import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { messageOrderKeyFromRow, migrationCursorFromRow, storedCursorFromRow } from "../src/backend/conversation-read-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/conversation-read-state-native-e2e");

function libraryFile():
  | "openbot_conversation_read_state.dll"
  | "libopenbot_conversation_read_state.dylib"
  | "libopenbot_conversation_read_state.so" {
  if (process.platform === "win32") return "openbot_conversation_read_state.dll";
  if (process.platform === "darwin") return "libopenbot_conversation_read_state.dylib";
  return "libopenbot_conversation_read_state.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type CursorValue = string | null | undefined | [string, number, string, number, string, number, string];
type CursorOutcome = { readonly value: CursorValue } | { readonly error: string };

function attempt(run: () => CursorValue): CursorOutcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

interface DecoderCase {
  readonly name: string;
  readonly expected: CursorOutcome;
  readonly run: () => CursorOutcome;
}

const DECODER_CASES: readonly DecoderCase[] = [
  { name: "stored-missing-row", expected: { value: undefined }, run: () => attempt(() => storedCursorFromRow(undefined)) },
  { name: "stored-value", expected: { value: "m1" }, run: () => attempt(() => storedCursorFromRow({ through_message_id: "m1" })) },
  { name: "stored-null", expected: { value: null }, run: () => attempt(() => storedCursorFromRow({ through_message_id: null })) },
  {
    name: "stored-numeric-throws", expected: { error: "Native operation is unavailable." },
    run: () => attempt(() => storedCursorFromRow({ through_message_id: 5 })),
  },
  {
    name: "stored-nonrecord-throws", expected: { error: "Native operation is unavailable." },
    run: () => attempt(() => storedCursorFromRow("row")),
  },
  {
    name: "stored-absent-key-throws", expected: { error: "Native operation is unavailable." },
    run: () => attempt(() => storedCursorFromRow({})),
  },
  { name: "migration-missing-row", expected: { value: null }, run: () => attempt(() => migrationCursorFromRow(undefined)) },
  { name: "migration-value", expected: { value: "m1" }, run: () => attempt(() => migrationCursorFromRow({ through_message_id: "m1" })) },
  { name: "migration-null", expected: { value: null }, run: () => attempt(() => migrationCursorFromRow({ through_message_id: null })) },
  {
    name: "migration-numeric-throws", expected: { error: "Native operation is unavailable." },
    run: () => attempt(() => migrationCursorFromRow({ through_message_id: 5 })),
  },
  {
    name: "migration-nonrecord-throws", expected: { error: "Native operation is unavailable." },
    run: () => attempt(() => migrationCursorFromRow("row")),
  },
  { name: "orderkey-missing-row", expected: { value: undefined }, run: () => attempt(() => messageOrderKeyFromRow(undefined)) },
  {
    name: "orderkey-valid", expected: { value: ["2026-01-01T00:00:00.000Z", 1, "g1", 2, "2026-01-01T01:00:00.000Z", 3, "m1"] },
    run: () =>
      attempt(() =>
        messageOrderKeyFromRow({
          group_start: "2026-01-01T00:00:00.000Z",
          group_first: 1,
          group_id: "g1",
          turn_rank: 2,
          created_at: "2026-01-01T01:00:00.000Z",
          ordinal: 3,
          message_id: "m1",
        }),
      ),
  },
  {
    name: "orderkey-missing-ordinal-throws", expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        messageOrderKeyFromRow({
          group_start: "2026-01-01T00:00:00.000Z",
          group_first: 1,
          group_id: "g1",
          turn_rank: 2,
          created_at: "2026-01-01T01:00:00.000Z",
          message_id: "m1",
        }),
      ),
  },
  {
    name: "orderkey-string-number-throws", expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        messageOrderKeyFromRow({
          group_start: "2026-01-01T00:00:00.000Z",
          group_first: "1",
          group_id: "g1",
          turn_rank: 2,
          created_at: "2026-01-01T01:00:00.000Z",
          ordinal: 3,
          message_id: "m1",
        }),
      ),
  },
];

function compareDecoder({ name, run, expected }: DecoderCase): void {
  results.push({ name, pass: isDeepStrictEqual(run(), expected) });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CONVERSATION_READ_STATE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `conversation read state library not found at ${libraryPath}`);

  for (const entry of DECODER_CASES) compareDecoder(entry);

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
