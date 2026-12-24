import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  ROUTINE_RUN_SOURCES,
  type RoutineLimitPolicy,
  type RoutinePausedByRun,
  type RoutineSchedule,
} from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter, requireNative } from "../src/backend/native-request";
import { type OwnedRoutine, type OwnedRoutineRun, type RoutineTables, runStartColumns } from "../src/backend/routine-store";
import { bridgeValue } from "../src/backend/rust-backend";
import { decode, required, routineFieldsNative, routineScheduleTriggerNative } from "../src/backend/routine-store-native";
import { parseEventFilters } from "../src/backend/webhook-trigger";

const callNative = nativeAdapter("routine-store");

function routinePausedByRunNative(row: DynamicRecord): { readonly pausedByRun?: RoutinePausedByRun } | undefined {
  const result = callNative.api.pausedByRun(row.paused_by_run ?? null);
  if (result === undefined) return undefined;
  return result === null ? {} : { pausedByRun: result };
}

function routineScheduleTriggerFromRow(trigger: DynamicRecord, routineId: string): OwnedRoutine["trigger"] {
  const native = routineScheduleTriggerNative(trigger, routineId);
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}
function routineRunFromRow(
  row: DynamicRecord,
  tables: Pick<RoutineTables, "ownerColumn" | "handleColumn">,
): OwnedRoutineRun {
  return required.run(row, tables.ownerColumn, tables.handleColumn, ROUTINE_RUN_SOURCES);
}
function routineFieldsFromRow(
  row: DynamicRecord,
  tables: Pick<RoutineTables, "ownerColumn" | "runInColumn" | "checkScriptColumn">,
): Omit<OwnedRoutine, "trigger"> {
  const native = routineFieldsNative(row, tables);
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}
function pausedByRunColumn(row: DynamicRecord): { pausedByRun?: RoutinePausedByRun } {
  const native = routinePausedByRunNative(row);
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}

function routineWebhookTriggerFromRow(row: DynamicRecord) {
  try {
    const filters = parseEventFilters(String(row.filters_json));
    return requireNative(decode("routineWebhookTriggerNative", { op: "webhookTrigger", row, filters }));
  } catch {
    throw new Error("Native operation is unavailable.");
  }
}
function createPlan(schedule: RoutineSchedule, limitPolicy?: RoutineLimitPolicy) {
  const plan: { limitPolicy: string; missedPolicy: string } = JSON.parse(
    JSON.stringify(
      bridgeValue({
        op: "mailboxLogic.routineCreatePlan",
        tables: CREATE_TABLES,
        ownerId: "agent-1",
        input: { name: "Report", instruction: "Write it.", active: true, ...(limitPolicy ? { limitPolicy } : {}) },
        schedule: JSON.parse(JSON.stringify(schedule)),
        routineId: "routine-1",
        nowIso: "2026-01-01T00:00:00.000Z",
      }),
    ),
  );
  return plan;
}
const limitPolicyFor = (schedule: RoutineSchedule, requested: RoutineLimitPolicy | undefined) =>
  createPlan(schedule, requested).limitPolicy;
const defaultMissedPolicy = (schedule: RoutineSchedule) => createPlan(schedule).missedPolicy;

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-store-native-e2e");

function libraryFile(): "openbot_routine_store.dll" | "libopenbot_routine_store.dylib" | "libopenbot_routine_store.so" {
  if (process.platform === "win32") return "openbot_routine_store.dll";
  if (process.platform === "darwin") return "libopenbot_routine_store.dylib";
  return "libopenbot_routine_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];

const CREATE_TABLES = { commandPrefix: "routine", eventPrefix: "routine", routineAggregate: "routine" };
const DAILY: RoutineSchedule = { kind: "daily", time: "08:00" };
const ONCE: RoutineSchedule = { kind: "once", date: "2026-01-02", time: "08:00" };
const HOURLY: RoutineSchedule = { kind: "hourly", minute: 15 };

type HelperOutcome =
  | string
  | boolean
  | { readonly kind: string; readonly source?: string }
  | { readonly pausedByRun?: { readonly scheduledFor: string } };

interface HelperCase {
  readonly name: string;
  readonly run: () => HelperOutcome;
}

const CASES: readonly HelperCase[] = [
  { name: "runstart-scheduled", run: () => runStartColumns("scheduled") },
  { name: "runstart-test", run: () => runStartColumns("test") },
  { name: "runstart-webhook", run: () => runStartColumns("webhook") },
  {
    name: "paused-valid-iso",
    run: () => pausedByRunColumn({ paused_by_run: JSON.stringify({ scheduledFor: "2026-01-01T08:00:00.000Z" }) }),
  },
  {
    name: "paused-leap-valid",
    run: () => pausedByRunColumn({ paused_by_run: JSON.stringify({ scheduledFor: "2024-02-29" }) }),
  },
  {
    name: "paused-feb29-rollover",
    run: () => pausedByRunColumn({ paused_by_run: JSON.stringify({ scheduledFor: "2026-02-29" }) }),
  },
  {
    name: "paused-invalid-json",
    run: () => pausedByRunColumn({ paused_by_run: "not json" }),
  },
  {
    name: "paused-nonstring",
    run: () => pausedByRunColumn({ paused_by_run: 5 }),
  },
  { name: "paused-absent", run: () => pausedByRunColumn({}) },
  {
    name: "paused-invalid-date-text",
    run: () => pausedByRunColumn({ paused_by_run: JSON.stringify({ scheduledFor: "not-a-date" }) }),
  },
];

type DecodedRow = Omit<OwnedRoutine, "trigger"> | OwnedRoutineRun;
type RowOutcome<T> = { readonly value: T } | { readonly error: string };

function attempt<T>(run: () => T): RowOutcome<T> {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

const AGENT_TABLES = {
  ownerColumn: "agent_id",
  handleColumn: "delivery_id",
  runInColumn: true,
  checkScriptColumn: true,
} as const;
const CHANNEL_TABLES = {
  ownerColumn: "channel_id",
  handleColumn: "request_message_id",
  runInColumn: false,
  checkScriptColumn: false,
} as const;

function fieldsRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    routine_id: "routine-1",
    agent_id: "agent-1",
    channel_id: "channel-1",
    name: "Daily",
    instruction: "report",
    active: 1,
    timezone: "Europe/Warsaw",
    limit_policy: "wait",
    missed_policy: "skip",
    run_in: "thread",
    check_script: "check.sh",
    paused_by_run: JSON.stringify({ scheduledFor: "2026-01-01T08:00:00.000Z" }),
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T01:00:00.000Z",
    ...overrides,
  };
}

function runDataRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    run_id: "run-1",
    routine_id: "routine-1",
    agent_id: "agent-1",
    channel_id: "channel-1",
    trigger_id: "trigger-1",
    run_kind: "scheduled",
    run_source: null,
    scheduled_for: "2026-01-01T08:00:00.000Z",
    routine_name: "Daily",
    instruction: "report",
    delivery_id: "delivery-1",
    request_message_id: "request-1",
    status: "succeeded",
    error: null,
    missed_count: null,
    missed_until: null,
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T01:00:00.000Z",
    ...overrides,
  };
}

interface RowCase {
  readonly name: string;
  readonly run: () => RowOutcome<DecodedRow>;
}

const ROW_CASES: readonly RowCase[] = [
  {
    name: "fields-agent-active",
    run: () => attempt(() => routineFieldsFromRow(fieldsRow(), AGENT_TABLES)),
  },
  {
    name: "fields-agent-inactive-paused",
    run: () => attempt(() => routineFieldsFromRow(fieldsRow({ active: 0 }), AGENT_TABLES)),
  },
  {
    name: "fields-channel-no-optional-columns",
    run: () =>
      attempt(() => routineFieldsFromRow(fieldsRow({ run_in: "bogus", check_script: "../evil.sh" }), CHANNEL_TABLES)),
  },
  {
    name: "fields-invalid-limit-throws",
    run: () => attempt(() => routineFieldsFromRow(fieldsRow({ limit_policy: "bogus" }), AGENT_TABLES)),
  },
  {
    name: "fields-invalid-runin-throws",
    run: () => attempt(() => routineFieldsFromRow(fieldsRow({ run_in: "bogus" }), AGENT_TABLES)),
  },
  {
    name: "fields-bad-checkscript-omitted",
    run: () => attempt(() => routineFieldsFromRow(fieldsRow({ check_script: "../evil.sh" }), AGENT_TABLES)),
  },
  {
    name: "fields-missing-name-throws",
    run: () => {
      const { name: _name, ...row } = fieldsRow();
      return attempt(() => routineFieldsFromRow(row, AGENT_TABLES));
    },
  },
  {
    name: "run-normal-scheduled",
    run: () => attempt(() => routineRunFromRow(runDataRow(), AGENT_TABLES)),
  },
  {
    name: "run-manual-source-missed",
    run: () =>
      attempt(() =>
        routineRunFromRow(
          runDataRow({
            run_kind: "manual",
            run_source: "script",
            missed_count: 3,
            missed_until: "2026-01-01T09:00:00.000Z",
          }),
          AGENT_TABLES,
        ),
      ),
  },
  {
    name: "run-invalid-status-throws",
    run: () => attempt(() => routineRunFromRow(runDataRow({ status: "bogus" }), AGENT_TABLES)),
  },
  {
    name: "run-invalid-kind-throws",
    run: () => attempt(() => routineRunFromRow(runDataRow({ run_kind: "bogus" }), AGENT_TABLES)),
  },
  {
    name: "run-invalid-source-throws",
    run: () => attempt(() => routineRunFromRow(runDataRow({ run_source: "bogus" }), AGENT_TABLES)),
  },
  {
    name: "run-missed-count-string-throws",
    run: () => attempt(() => routineRunFromRow(runDataRow({ missed_count: "3" }), AGENT_TABLES)),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "runstart-scheduled": { kind: "scheduled" },
  "runstart-test": { kind: "manual", source: "test" },
  "runstart-webhook": { kind: "manual", source: "webhook" },
  "paused-valid-iso": { pausedByRun: { scheduledFor: "2026-01-01T08:00:00.000Z" } },
  "paused-leap-valid": { pausedByRun: { scheduledFor: "2024-02-29" } },
  "paused-feb29-rollover": { pausedByRun: { scheduledFor: "2026-02-29" } },
  "paused-invalid-json": {},
  "paused-nonstring": {},
  "paused-absent": {},
  "paused-invalid-date-text": {},
  "fields-agent-active": {
    value: {
      id: "routine-1",
      ownerId: "agent-1",
      name: "Daily",
      instruction: "report",
      active: true,
      timezone: "Europe/Warsaw",
      limitPolicy: "wait",
      missedPolicy: "skip",
      runIn: "thread",
      checkScript: "check.sh",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "fields-agent-inactive-paused": {
    value: {
      id: "routine-1",
      ownerId: "agent-1",
      name: "Daily",
      instruction: "report",
      active: false,
      timezone: "Europe/Warsaw",
      limitPolicy: "wait",
      missedPolicy: "skip",
      runIn: "thread",
      checkScript: "check.sh",
      pausedByRun: { scheduledFor: "2026-01-01T08:00:00.000Z" },
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "fields-channel-no-optional-columns": {
    value: {
      id: "routine-1",
      ownerId: "channel-1",
      name: "Daily",
      instruction: "report",
      active: true,
      timezone: "Europe/Warsaw",
      limitPolicy: "wait",
      missedPolicy: "skip",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "fields-invalid-limit-throws": { error: "Native operation is unavailable." },
  "fields-invalid-runin-throws": { error: "Native operation is unavailable." },
  "fields-bad-checkscript-omitted": {
    value: {
      id: "routine-1",
      ownerId: "agent-1",
      name: "Daily",
      instruction: "report",
      active: true,
      timezone: "Europe/Warsaw",
      limitPolicy: "wait",
      missedPolicy: "skip",
      runIn: "thread",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "fields-missing-name-throws": { error: "Native operation is unavailable." },
  "run-normal-scheduled": {
    value: {
      id: "run-1",
      routineId: "routine-1",
      ownerId: "agent-1",
      triggerId: "trigger-1",
      kind: "scheduled",
      scheduledFor: "2026-01-01T08:00:00.000Z",
      routineName: "Daily",
      instruction: "report",
      handleId: "delivery-1",
      status: "succeeded",
      error: null,
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "run-manual-source-missed": {
    value: {
      id: "run-1",
      routineId: "routine-1",
      ownerId: "agent-1",
      triggerId: "trigger-1",
      kind: "manual",
      source: "script",
      scheduledFor: "2026-01-01T08:00:00.000Z",
      routineName: "Daily",
      instruction: "report",
      handleId: "delivery-1",
      status: "succeeded",
      error: null,
      missed: { count: 3, until: "2026-01-01T09:00:00.000Z" },
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
    },
  },
  "run-invalid-status-throws": { error: "Native operation is unavailable." },
  "run-invalid-kind-throws": { error: "Native operation is unavailable." },
  "run-invalid-source-throws": { error: "Native operation is unavailable." },
  "run-missed-count-string-throws": { error: "Native operation is unavailable." },
};

const POLICY_CASES = [
  { name: "limit-once-overrides-skip", run: () => limitPolicyFor(ONCE, "skip"), expected: "wait" },
  { name: "limit-daily-requested-skip", run: () => limitPolicyFor(DAILY, "skip"), expected: "skip" },
  { name: "limit-daily-undefined-wait", run: () => limitPolicyFor(DAILY, undefined), expected: "wait" },
  { name: "limit-hourly-wait", run: () => limitPolicyFor(HOURLY, "wait"), expected: "wait" },
  { name: "missed-once", run: () => defaultMissedPolicy(ONCE), expected: "run-once" },
  { name: "missed-daily", run: () => defaultMissedPolicy(DAILY), expected: "skip" },
];

const TRIGGER_CASES = [
  {
    name: "schedule-trigger-normal",
    expected: {
      value: {
        id: "trigger-1",
        routineId: "routine-1",
        schedule: { kind: "daily", time: "08:00" },
        nextRunAt: "2026-01-02T08:00:00.000Z",
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T01:00:00.000Z",
      },
    },
    run: () =>
      attempt(() =>
        routineScheduleTriggerFromRow(
          {
            trigger_id: "trigger-1",
            schedule_json: JSON.stringify({ kind: "daily", time: "08:00" }),
            next_run_at: "2026-01-02T08:00:00.000Z",
            created_at: "2026-01-01T00:00:00.000Z",
            updated_at: "2026-01-01T01:00:00.000Z",
          },
          "routine-1",
        ),
      ),
  },
  {
    name: "schedule-trigger-invalid-schedule-throws",
    expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        routineScheduleTriggerFromRow(
          {
            trigger_id: "trigger-1",
            schedule_json: JSON.stringify({ kind: "daily", time: "bogus" }),
            next_run_at: "2026-01-02T08:00:00.000Z",
            created_at: "2026-01-01T00:00:00.000Z",
            updated_at: "2026-01-01T01:00:00.000Z",
          },
          "routine-1",
        ),
      ),
  },
  {
    name: "schedule-trigger-invalid-json-throws",
    expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        routineScheduleTriggerFromRow(
          {
            trigger_id: "trigger-1",
            schedule_json: "not json",
            next_run_at: "2026-01-02T08:00:00.000Z",
            created_at: "2026-01-01T00:00:00.000Z",
            updated_at: "2026-01-01T01:00:00.000Z",
          },
          "routine-1",
        ),
      ),
  },
  {
    name: "schedule-trigger-missing-json-throws",
    expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        routineScheduleTriggerFromRow(
          {
            trigger_id: "trigger-1",
            next_run_at: "2026-01-02T08:00:00.000Z",
            created_at: "2026-01-01T00:00:00.000Z",
            updated_at: "2026-01-01T01:00:00.000Z",
          },
          "routine-1",
        ),
      ),
  },
  {
    name: "webhook-trigger-normal",
    expected: {
      value: {
        kind: "webhook",
        routeId: "route-1",
        url: null,
        eventType: null,
        filters: [],
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T01:00:00.000Z",
      },
    },
    run: () =>
      attempt(() =>
        routineWebhookTriggerFromRow({
          route_id: "route-1",
          url: null,
          event_type: null,
          filters_json: "[]",
          created_at: "2026-01-01T00:00:00.000Z",
          updated_at: "2026-01-01T01:00:00.000Z",
        }),
      ),
  },
  {
    name: "webhook-trigger-filters",
    expected: {
      value: {
        kind: "webhook",
        routeId: "route-1",
        url: "https://example.invalid/hook",
        eventType: "push",
        filters: [
          { pointer: "/a", value: "x" },
          { pointer: "", value: 5 },
          { pointer: "/b/c", value: true },
          { pointer: "/n", value: null },
        ],
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T01:00:00.000Z",
      },
    },
    run: () =>
      attempt(() =>
        routineWebhookTriggerFromRow({
          route_id: "route-1",
          url: "https://example.invalid/hook",
          event_type: "push",
          filters_json: JSON.stringify([
            { pointer: "/a", value: "x" },
            { pointer: "", value: 5 },
            { pointer: "/b/c", value: true },
            { pointer: "/n", value: null },
          ]),
          created_at: "2026-01-01T00:00:00.000Z",
          updated_at: "2026-01-01T01:00:00.000Z",
        }),
      ),
  },
  {
    name: "webhook-trigger-invalid-filters-throws",
    expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        routineWebhookTriggerFromRow({
          route_id: "route-1",
          url: null,
          event_type: null,
          filters_json: JSON.stringify([{ pointer: "/a~2b", value: "x" }]),
          created_at: "2026-01-01T00:00:00.000Z",
          updated_at: "2026-01-01T01:00:00.000Z",
        }),
      ),
  },
  {
    name: "webhook-trigger-missing-route-throws",
    expected: { error: "Native operation is unavailable." },
    run: () =>
      attempt(() =>
        routineWebhookTriggerFromRow({
          url: null,
          event_type: null,
          filters_json: "[]",
          created_at: "2026-01-01T00:00:00.000Z",
          updated_at: "2026-01-01T01:00:00.000Z",
        }),
      ),
  },
];

function compareExpected(name: string, run: () => unknown, expected: unknown): void {
  try {
    assert.deepStrictEqual(run(), expected);
    results.push({ name, pass: true });
  } catch (cause) {
    results.push({ name, pass: false, detail: cause instanceof Error ? cause.message : String(cause) });
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ROUTINE_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `routine store library not found at ${libraryPath}`);

  for (const entry of [...CASES, ...ROW_CASES]) compareExpected(entry.name, entry.run, EXPECTED[entry.name]);
  for (const entry of POLICY_CASES) compareExpected(entry.name, entry.run, entry.expected);
  for (const entry of TRIGGER_CASES) compareExpected(entry.name, entry.run, entry.expected);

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
