import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  type RoutineResultOutgoing,
  type RoutineResultPendingRun,
  toDelivery,
  toDestination,
} from "../src/backend/routine-results/routine-result-store";
import {
  routineResultOutgoingNative,
  routineResultPendingRunNative,
} from "../src/backend/routine-results/routine-result-store-native";

function toOutgoing(row: DynamicRecord): RoutineResultOutgoing {
  const native = routineResultOutgoingNative(row);
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}
function toPendingRun(row: DynamicRecord): RoutineResultPendingRun {
  const native = routineResultPendingRunNative(row);

  if (native) return native;
  throw new Error("Native operation is unavailable.");
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-result-store-native-e2e");

function libraryFile():
  | "openbot_routine_result_store.dll"
  | "libopenbot_routine_result_store.dylib"
  | "libopenbot_routine_result_store.so" {
  if (process.platform === "win32") return "openbot_routine_result_store.dll";
  if (process.platform === "darwin") return "libopenbot_routine_result_store.dylib";
  return "libopenbot_routine_result_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function destinationRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    connection_id: "conn-1",
    platform: "slack",
    connection_name: "Slack",
    place_id: "place-1",
    place_name: "general",
    ...overrides,
  };
}

function deliveryRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    run_id: "run-1",
    status: "sent",
    reason: null,
    attempts: 2,
    updated_at: "2026-01-01T02:00:00.000Z",
    sent_at: "2026-01-01T01:00:00.000Z",
    ...destinationRow(),
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => unknown;
}

const CASES: readonly DecodeCase[] = [
  { name: "destination-normal", run: () => toDestination(destinationRow()) },
  { name: "destination-invalid-platform", run: () => toDestination(destinationRow({ platform: "myspace" })) },
  { name: "destination-platform-number", run: () => toDestination(destinationRow({ platform: 7 })) },
  {
    name: "destination-numeric-ids",
    run: () => toDestination(destinationRow({ connection_id: 42, place_id: 9 })),
  },
  { name: "destination-missing-fields", run: () => toDestination({}) },
  { name: "delivery-normal", run: () => toDelivery(deliveryRow()) },
  {
    name: "delivery-invalid-status-and-reason",
    run: () => toDelivery(deliveryRow({ status: "bogus", reason: "bogus", attempts: "3" })),
  },
  {
    name: "delivery-attempts-null-sent-absent",
    run: () => {
      const { sent_at: _sentAt, ...row } = deliveryRow({ attempts: null });
      return toDelivery(row);
    },
  },
  {
    name: "delivery-attempts-missing-nan",
    run: () => {
      const { attempts: _attempts, ...row } = deliveryRow();
      return toDelivery(row);
    },
  },
  {
    name: "pending-normal",
    run: () =>
      toPendingRun({
        run_id: "run-1",
        routine_id: "routine-1",
        agent_id: "agent-1",
        routine_name: "Daily",
        delivery_id: "del-1",
        run_updated_at: "2026-01-01T03:00:00.000Z",
        ...destinationRow(),
      }),
  },
  {
    name: "pending-delivery-null",
    run: () =>
      toPendingRun({
        run_id: "run-1",
        routine_id: "routine-1",
        agent_id: "agent-1",
        routine_name: "Daily",
        delivery_id: null,
        run_updated_at: "2026-01-01T03:00:00.000Z",
        ...destinationRow({ platform: "telegram" }),
      }),
  },
  {
    name: "outgoing-normal",
    run: () =>
      toOutgoing({
        run_id: "run-1",
        agent_id: "agent-1",
        text: "done",
        attempts: "2",
        expires_at: "2026-01-02T00:00:00.000Z",
        ...destinationRow(),
      }),
  },
  {
    name: "outgoing-attempts-float",
    run: () =>
      toOutgoing({
        run_id: "run-1",
        agent_id: "agent-1",
        text: "done",
        attempts: 1.5,
        expires_at: "2026-01-02T00:00:00.000Z",
        ...destinationRow(),
      }),
  },
];

const destination = {
  connectionId: "conn-1",
  platform: "slack",
  connectionName: "Slack",
  placeId: "place-1",
  placeName: "general",
};
const delivery = {
  runId: "run-1",
  status: "sent",
  reason: null,
  attempts: 2,
  destination,
  updatedAt: "2026-01-01T02:00:00.000Z",
  sentAt: "2026-01-01T01:00:00.000Z",
};
const pending = {
  runId: "run-1",
  routineId: "routine-1",
  agentId: "agent-1",
  routineName: "Daily",
  deliveryId: "del-1",
  endedAt: "2026-01-01T03:00:00.000Z",
  destination,
};
const outgoing = {
  runId: "run-1",
  agentId: "agent-1",
  destination,
  text: "done",
  attempts: 2,
  expiresAt: "2026-01-02T00:00:00.000Z",
};
const missing = "undefined";
const EXPECTED: Readonly<Record<string, unknown>> = {
  "destination-normal": destination,
  "destination-invalid-platform": destination,
  "destination-platform-number": destination,
  "destination-numeric-ids": { ...destination, connectionId: "42", placeId: "9" },
  "destination-missing-fields": {
    connectionId: missing,
    platform: "slack",
    connectionName: missing,
    placeId: missing,
    placeName: missing,
  },
  "delivery-normal": delivery,
  "delivery-invalid-status-and-reason": { ...delivery, status: "failed", attempts: 3 },
  "delivery-attempts-null-sent-absent": { ...delivery, attempts: 0, sentAt: null },
  "delivery-attempts-missing-nan": "throws",
  "pending-normal": pending,
  "pending-delivery-null": { ...pending, deliveryId: null, destination: { ...destination, platform: "telegram" } },
  "outgoing-normal": outgoing,
  "outgoing-attempts-float": { ...outgoing, attempts: 1.5 },
};

function outcome(run: () => unknown): unknown {
  try {
    return run();
  } catch {
    return "throws";
  }
}

function compare(entry: DecodeCase): void {
  results.push({ name: entry.name, pass: isDeepStrictEqual(outcome(entry.run), EXPECTED[entry.name]) });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ROUTINE_RESULT_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `routine result store library not found at ${libraryPath}`);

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
