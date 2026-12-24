import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { RoutineRunFields } from "@openbot/contracts/ipc";
import { createNativeRequest } from "../src/backend/native-request";

const { decode } = createNativeRequest("openbot_routine_records", "utf8_growing");
const eventRun = ({ source, missed, ...fields }: RoutineRunFields, errorLimit: number) =>
  decode("routineEventRunNative", {
    op: "eventRun",
    ...fields,
    sourcePresent: source !== undefined,
    source: source ?? null,
    missedPresent: missed !== undefined,
    missed: missed ?? null,
    errorLimit,
  });

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-records-native-e2e");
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
  return isDeepStrictEqual(left, right);
}

function fieldsOf(overrides: Partial<RoutineRunFields> = {}): RoutineRunFields {
  return {
    id: "run-1",
    routineId: "routine-1",
    triggerId: "trigger-1",
    kind: "scheduled",
    scheduledFor: "2026-01-01T00:00:00.000Z",
    routineName: "Morning check",
    instruction: "Check the inbox",
    status: "succeeded",
    error: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:01:00.000Z",
    ...overrides,
  };
}

const cases: Array<{
  name: string;
  fields: RoutineRunFields;
  limit: number;
  expected: unknown;
}> = [
  {
    name: "minimal",
    fields: fieldsOf(),
    limit: 100000,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: "trigger-1",
      kind: "scheduled",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "succeeded",
      error: null,
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
  {
    name: "with-source-and-missed",
    fields: fieldsOf({ source: "webhook", missed: { count: 3, until: null }, triggerId: null }),
    limit: 100000,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: null,
      kind: "scheduled",
      source: "webhook",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "succeeded",
      error: null,
      missed: { count: 3, until: null },
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
  {
    name: "with-missed-until",
    fields: fieldsOf({ missed: { count: 1, until: "2026-01-02T00:00:00.000Z" } }),
    limit: 100000,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: "trigger-1",
      kind: "scheduled",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "succeeded",
      error: null,
      missed: { count: 1, until: "2026-01-02T00:00:00.000Z" },
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
  {
    name: "error-sliced",
    fields: fieldsOf({ error: "boom ".repeat(10) }),
    limit: 7,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: "trigger-1",
      kind: "scheduled",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "succeeded",
      error: "boom bo",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
  {
    name: "error-exact-limit",
    fields: fieldsOf({ error: "12345" }),
    limit: 5,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: "trigger-1",
      kind: "scheduled",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "succeeded",
      error: "12345",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
  {
    name: "manual-kind",
    fields: fieldsOf({ kind: "manual", status: "failed", error: "nope" }),
    limit: 100000,
    expected: {
      id: "run-1",
      routineId: "routine-1",
      triggerId: "trigger-1",
      kind: "manual",
      scheduledFor: "2026-01-01T00:00:00.000Z",
      routineName: "Morning check",
      instruction: "Check the inbox",
      status: "failed",
      error: "nope",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:01:00.000Z",
    },
  },
];

for (const entry of cases) {
  const native = eventRun(entry.fields, entry.limit);
  record(`run:${entry.name}`, same(native, entry.expected), native !== undefined);
}

const spanish = "Canción de José 😀 cafe\u0301 “hola”\u00a0";
for (const [error, limit, shown] of [
  [spanish, 100000, spanish],
  ["avería 😀 total", 9, "avería 😀"],
  ["avería 😀 total", 8, "avería "],
] as const) {
  const run = eventRun(fieldsOf({ routineName: spanish, instruction: spanish, error }), limit);
  const kept = run?.routineName === spanish && run.instruction === spanish && run.error === shown;
  record(`run:spanish-${limit}`, kept, run !== undefined);
}

process.env.OPENBOT_ROUTINE_RECORDS_DISABLED = "1";
const disabledRun = eventRun(fieldsOf(), 100000);
delete process.env.OPENBOT_ROUTINE_RECORDS_DISABLED;
record("disabled:facade-fallback", disabledRun === undefined, false);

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
  throw new Error(`${report.failed} routine record case(s) differ. See ${join(outDir, "report.json")}`);
}
