import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { EventFilter } from "@openbot/contracts/ipc-events";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  webhookRoutineSummary,
  webhookSecretKeyName,
  webhookToolTrigger,
} from "../src/backend/agent/webhook-routine-tool";

const OUT = resolve(import.meta.dirname, "../.openbot-build/webhook-routine-parity-e2e");

function libraryFile():
  | "openbot_webhook_routine.dll"
  | "libopenbot_webhook_routine.dylib"
  | "libopenbot_webhook_routine.so" {
  if (process.platform === "win32") return "openbot_webhook_routine.dll";
  if (process.platform === "darwin") return "libopenbot_webhook_routine.dylib";
  return "libopenbot_webhook_routine.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: JSON.stringify(actual) === JSON.stringify(expected) });
}

type Outcome = { readonly ok: true; readonly value: unknown } | { readonly ok: false; readonly error: string };

function runTrigger(args: DynamicRecord, current?: { eventType: string | null; filters: EventFilter[] }): Outcome {
  try {
    return { ok: true, value: webhookToolTrigger(args, current) };
  } catch (cause) {
    return { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  }
}

const accepted = (eventType: string | null, filters: readonly unknown[] = []): Outcome => ({
  ok: true,
  value: { eventType, filters },
});
const EVENT_TYPE_REFUSED: Outcome = { ok: false, error: "eventType must be a non-empty string or null." };
const FILTERS_REFUSED: Outcome = {
  ok: false,
  error: 'filters must be a list of { "pointer": JSON Pointer, "value": scalar }.',
};
const NUMBER_REFUSED: Outcome = { ok: false, error: "Native operation is unavailable." };

const VALID_FILTERS = [
  { pointer: "/type", value: "x" },
  { pointer: "", value: null },
  { pointer: "/a~0b", value: 1.5 },
  { pointer: "/a~1b", value: true },
];

const CURRENT = { eventType: "orders.created", filters: [{ pointer: "/type", value: "x" }] };

const TRIGGER_CASES: readonly {
  readonly name: string;
  readonly args: DynamicRecord;
  readonly current?: typeof CURRENT;
  readonly expected: Outcome;
}[] = [
  { name: "trigger-defaults-from-current", args: {}, current: CURRENT, expected: accepted("orders.created", CURRENT.filters) },
  { name: "trigger-no-current-no-args", args: {}, expected: accepted(null) },
  { name: "trigger-explicit-trimmed", args: { eventType: "  orders.created  ", filters: [] }, expected: accepted("orders.created") },
  { name: "trigger-explicit-null", args: { eventType: null, filters: [] }, expected: accepted(null) },
  { name: "trigger-eventtype-number", args: { eventType: 42, filters: [] }, expected: EVENT_TYPE_REFUSED },
  { name: "trigger-eventtype-blank", args: { eventType: "   ", filters: [] }, expected: EVENT_TYPE_REFUSED },
  { name: "trigger-eventtype-empty", args: { eventType: "", filters: [] }, expected: EVENT_TYPE_REFUSED },
  {
    name: "trigger-filters-valid",
    args: { eventType: "orders.created", filters: VALID_FILTERS },
    expected: accepted("orders.created", VALID_FILTERS),
  },
  { name: "trigger-filters-tilde-invalid", args: { filters: [{ pointer: "/a~2b", value: 1 }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-tilde-end", args: { filters: [{ pointer: "/a~", value: 1 }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-no-slash", args: { filters: [{ pointer: "abc", value: 1 }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-long-pointer", args: { filters: [{ pointer: `/${"a".repeat(2048)}`, value: 1 }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-value-object", args: { filters: [{ pointer: "/x", value: { nested: 1 } }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-not-array", args: { filters: "nope" }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-missing-value", args: { filters: [{ pointer: "/x" }] }, expected: FILTERS_REFUSED },
  { name: "trigger-filters-infinity-gate", args: { filters: [{ pointer: "/x", value: Number.POSITIVE_INFINITY }] }, expected: NUMBER_REFUSED },
  { name: "trigger-eventtype-nonascii", args: { eventType: "café.events", filters: [] }, expected: accepted("café.events") },
];

const SECRET_CASES: readonly { readonly name: string; readonly routineId: string; readonly expected: string }[] = [
  { name: "secret-uuid", routineId: "123e4567-e89b-1234-5678-1234567890ab", expected: "WEBHOOK_SECRET_123E4567E89B123456781234567890AB" },
  { name: "secret-mixed-case", routineId: "AbC-123-xYz", expected: "WEBHOOK_SECRET_ABC123XYZ" },
  { name: "secret-empty", routineId: "", expected: "WEBHOOK_SECRET_" },
  { name: "secret-only-dashes", routineId: "---", expected: "WEBHOOK_SECRET_" },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WEBHOOK_ROUTINE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `webhook routine library not found at ${libraryPath}`);

  for (const entry of TRIGGER_CASES) {
    compare(entry.name, runTrigger(entry.args, entry.current), entry.expected);
  }
  for (const entry of SECRET_CASES) {
    compare(entry.name, webhookSecretKeyName(entry.routineId), entry.expected);
  }
  compare(
    "summary-basic",
    webhookRoutineSummary({
      id: "r1",
      name: "Orders",
      active: true,
      trigger: { ...CURRENT, url: "https://hooks.example/r1" },
    }),
    { routineId: "r1", name: "Orders", active: true, ...CURRENT, url: "https://hooks.example/r1" },
  );
  compare(
    "summary-null-url",
    webhookRoutineSummary({
      id: "r2",
      name: "Idle",
      active: false,
      trigger: { eventType: null, filters: [], url: null },
    }),
    { routineId: "r2", name: "Idle", active: false, eventType: null, filters: [], url: null },
  );

  assert.deepEqual(runTrigger({}, CURRENT), {
    ok: true,
    value: { eventType: "orders.created", filters: [{ pointer: "/type", value: "x" }] },
  });
  assert.deepEqual(runTrigger({ eventType: "\uFEFF ação 😀 ", filters: [{ pointer: "/tipo 😀", value: "é" }] }), {
    ok: true,
    value: { eventType: "ação 😀", filters: [{ pointer: "/tipo 😀", value: "é" }] },
  });
  assert.equal(
    webhookSecretKeyName("123e4567-e89b-1234-5678-1234567890ab"),
    "WEBHOOK_SECRET_123E4567E89B123456781234567890AB",
  );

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
