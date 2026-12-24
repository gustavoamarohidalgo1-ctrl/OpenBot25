import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { decodeSummaryRow, prepareSaveThreadSummary } from "../src/backend/database/thread-summaries";
import { nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("database/thread-summaries");
const prepareThreadSummaryNative = (input: object) =>
  callNative.decode("prepareThreadSummaryNative", { op: "prepareSummary", ...input });

const outDir = join(import.meta.dir, "..", ".openbot-build", "thread-summaries-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const prepared = prepareThreadSummaryNative({
  threadId: "t1",
  throughMessageId: "m1",
  text: "summary text",
  estimatedTokens: 42,
  id: "sum-1",
  createdAt: "2026-01-01T00:00:00.000Z",
  eventId: "evt-1",
});
record(
  "prepare:direct",
  same(prepared, {
    summary: {
      id: "sum-1",
      threadId: "t1",
      throughMessageId: "m1",
      text: "summary text",
      estimatedTokens: 42,
      createdAt: "2026-01-01T00:00:00.000Z",
    },
    commandId: "thread-summary:sum-1",
    eventId: "evt-1",
  }),
  prepared !== undefined,
);

const preparedNull = prepareThreadSummaryNative({
  threadId: "t2",
  throughMessageId: null,
  text: "other",
  estimatedTokens: 0,
  id: "sum-2",
  createdAt: "2026-01-02T00:00:00.000Z",
  eventId: "evt-2",
});
record(
  "prepare:null-through",
  preparedNull?.summary.throughMessageId === null && preparedNull.commandId === "thread-summary:sum-2",
  preparedNull !== undefined,
);

const baseRow: DynamicRecord = {
  summary_id: "s1",
  thread_id: "t1",
  through_message_id: "m1",
  summary_text: "summary text",
  estimated_tokens: 42,
  created_at: "2026-01-01T00:00:00.000Z",
};

const decodeCases: Array<{ name: string; row: DynamicRecord; expected: unknown }> = [
  {
    name: "valid",
    row: baseRow,
    expected: baseRow,
  },
  {
    name: "through-null",
    row: { ...baseRow, through_message_id: null },
    expected: { ...baseRow, through_message_id: null },
  },
  {
    name: "summary-id-number",
    row: { ...baseRow, summary_id: 1 },
    expected: "Invalid SQLite column summary_id.",
  },
  {
    name: "summary-id-before-thread",
    row: { ...baseRow, summary_id: 1, thread_id: 2 },
    expected: "Invalid SQLite column summary_id.",
  },
  {
    name: "thread-missing",
    row: { ...baseRow, thread_id: undefined },
    expected: "Invalid SQLite column thread_id.",
  },
  {
    name: "through-number",
    row: { ...baseRow, through_message_id: 5 },
    expected: "Invalid SQLite column through_message_id.",
  },
  {
    name: "text-null",
    row: { ...baseRow, summary_text: null },
    expected: "Invalid SQLite column summary_text.",
  },
  {
    name: "tokens-string",
    row: { ...baseRow, estimated_tokens: "42" },
    expected: "Invalid SQLite column estimated_tokens.",
  },
  {
    name: "created-number",
    row: { ...baseRow, created_at: 7 },
    expected: "Invalid SQLite column created_at.",
  },
];

function decodeRow(row: DynamicRecord): unknown {
  try {
    return decodeSummaryRow(row);
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

for (const entry of decodeCases) record(`decode:${entry.name}`, same(decodeRow(entry.row), entry.expected), true);
const accentRow = { ...baseRow, summary_text: "café" };
record("decode:accents", same(decodeRow(accentRow), accentRow), true);

interface WiredPrepare {
  threadId: string;
  throughMessageId: string | null;
  text: string;
  estimatedTokens: number;
  commandMatches: boolean;
  hasEventId: boolean;
  hasId: boolean;
  createdAtParses: boolean;
}

function wiredPrepare(): WiredPrepare {
  const preparedSave = prepareSaveThreadSummary("t1", "m1", "summary text", 42);
  return {
    threadId: preparedSave.summary.threadId,
    throughMessageId: preparedSave.summary.throughMessageId,
    text: preparedSave.summary.text,
    estimatedTokens: preparedSave.summary.estimatedTokens,
    commandMatches: preparedSave.commandId === `thread-summary:${preparedSave.summary.id}`,
    hasEventId: preparedSave.eventId.length > 0,
    hasId: preparedSave.summary.id.length > 0,
    createdAtParses: !Number.isNaN(Date.parse(preparedSave.summary.createdAt)),
  };
}

const wiredActual = wiredPrepare();
record(
  "wired:prepare-shape",
  same(wiredActual, {
    threadId: "t1",
    throughMessageId: "m1",
    text: "summary text",
    estimatedTokens: 42,
    commandMatches: true,
    hasEventId: true,
    hasId: true,
    createdAtParses: true,
  }),
  true,
);

const accents = "Canción 👍 “sí”\u00a0e\u0301";
record("prepare:accents", prepareSaveThreadSummary("t1", null, accents, 3).summary.text === accents, true);

process.env.OPENBOT_THREAD_SUMMARIES_DISABLED = "1";
const disabledPrepare = prepareThreadSummaryNative({
  threadId: "t1",
  throughMessageId: null,
  text: "x",
  estimatedTokens: 1,
  id: "s",
  createdAt: "2026-01-01T00:00:00.000Z",
  eventId: "e",
});
delete process.env.OPENBOT_THREAD_SUMMARIES_DISABLED;
record("disabled:facade-fallback", disabledPrepare === undefined, false);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} thread summaries case(s) differ. See ${join(outDir, "report.json")}`);
}
