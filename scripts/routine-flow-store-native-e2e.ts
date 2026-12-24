import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { toLink, toPosition, toRun, toStep } from "../src/backend/routine-flows/routine-flow-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-flow-store-native-e2e");

function libraryFile():
  | "openbot_routine_flow_store.dll"
  | "libopenbot_routine_flow_store.dylib"
  | "libopenbot_routine_flow_store.so" {
  if (process.platform === "win32") return "openbot_routine_flow_store.dll";
  if (process.platform === "darwin") return "libopenbot_routine_flow_store.dylib";
  return "libopenbot_routine_flow_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function linkRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    link_id: "link-1",
    routine_id: "routine-1",
    from_agent_id: "agent-1",
    to_agent_id: "agent-2",
    instruction: "summarize",
    created_at: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function stepRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    step_id: "step-1",
    run_id: "run-1",
    agent_id: "agent-1",
    delivery_id: "delivery-1",
    input: "input text",
    output: "output text",
    status: "succeeded",
    error: null,
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T01:00:00.000Z",
    ...overrides,
  };
}

function runRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    run_id: "run-1",
    routine_id: "routine-1",
    agent_id: "agent-1",
    run_kind: "scheduled",
    run_source: "script",
    routine_name: "Daily",
    scheduled_for: "2026-01-01T08:00:00.000Z",
    instruction: "report",
    delivery_id: "delivery-1",
    status: "succeeded",
    error: null,
    created_at: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const link = {
  id: "link-1",
  routineId: "routine-1",
  fromAgentId: "agent-1",
  toAgentId: "agent-2",
  instruction: "summarize",
  createdAt: "2026-01-01T00:00:00.000Z",
};
const step = {
  id: "step-1",
  runId: "run-1",
  agentId: "agent-1",
  deliveryId: "delivery-1",
  input: "input text",
  output: "output text",
  status: "succeeded",
  error: null,
  createdAt: "2026-01-01T00:00:00.000Z",
  updatedAt: "2026-01-01T01:00:00.000Z",
};
const run = {
  id: "run-1",
  routineId: "routine-1",
  agentId: "agent-1",
  kind: "scheduled",
  source: "script",
  routineName: "Daily",
  scheduledFor: "2026-01-01T08:00:00.000Z",
  instruction: "report",
  deliveryId: "delivery-1",
  status: "succeeded",
  error: null,
  createdAt: "2026-01-01T00:00:00.000Z",
};
const { source: _source, ...sourceless } = run;

const CASES: readonly DecodeCase[] = [
  { name: "link-normal", run: () => toLink(linkRow()), expected: link },
  {
    name: "link-numeric-and-null-fields",
    run: () => toLink(linkRow({ link_id: 7, instruction: null })),
    expected: { ...link, id: "7", instruction: "null" },
  },
  {
    name: "step-invalid-status",
    run: () => toStep(stepRow({ status: "bogus" })),
    expected: { ...step, status: "failed" },
  },
  { name: "step-normal", run: () => toStep(stepRow()), expected: step },
  {
    name: "step-nullable-fields",
    run: () => toStep(stepRow({ delivery_id: null, output: null, error: "boom" })),
    expected: { ...step, deliveryId: null, output: null, error: "boom" },
  },
  { name: "run-scheduled-with-source", run: () => toRun(runRow()), expected: run },
  {
    name: "position-normal",
    run: () => toPosition({ node_key: "agent-1", x: "12", y: 3.5 }),
    expected: { nodeKey: "agent-1", x: 12, y: 3.5 },
  },
  {
    name: "run-manual-invalid-source-omitted",
    run: () => toRun(runRow({ run_kind: "other", run_source: "bogus" })),
    expected: { ...sourceless, kind: "manual" },
  },
  {
    name: "run-invalid-status",
    run: () => toRun(runRow({ status: "bogus", run_source: "test" })),
    expected: { ...run, source: "test", status: "failed" },
  },
  {
    name: "position-missing-x-throws",
    run: () => {
      assert.throws(() => toPosition({ node_key: "agent-1", y: 2 }));
      return "thrown";
    },
    expected: "thrown",
  },
];

function compare(entry: DecodeCase): void {
  results.push({ name: entry.name, pass: isDeepStrictEqual(entry.run(), entry.expected) });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ROUTINE_FLOW_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `routine flow store library not found at ${libraryPath}`);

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
