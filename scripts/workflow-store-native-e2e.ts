import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { WorkflowSummary, WorkflowVersion } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { toSummary, toVersion } from "../src/backend/workflows/workflow-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/workflow-store-native-e2e");

function libraryFile():
  | "openbot_workflow_store.dll"
  | "libopenbot_workflow_store.dylib"
  | "libopenbot_workflow_store.so" {
  if (process.platform === "win32") return "openbot_workflow_store.dll";
  if (process.platform === "darwin") return "libopenbot_workflow_store.dylib";
  return "libopenbot_workflow_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Decoded = WorkflowSummary | WorkflowVersion;
type Outcome = { readonly value: Decoded } | { readonly error: string };

function outcome(run: () => Decoded): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function summaryRow(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    workflow_id: "workflow-1",
    title: "Daily",
    steps: 4,
    updated_at: "2026-01-01T01:00:00.000Z",
    last_run_status: null,
    last_run_at: null,
    paused: 0,
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const CASES: readonly DecodeCase[] = [
  { name: "summary-no-last-run", run: () => outcome(() => toSummary(summaryRow())) },
  {
    name: "summary-last-run-paused",
    run: () =>
      outcome(() =>
        toSummary(summaryRow({ last_run_status: "done", last_run_at: "2026-01-01T02:00:00.000Z", paused: 1 })),
      ),
  },
  {
    name: "summary-invalid-status-null-lastrun",
    run: () =>
      outcome(() => toSummary(summaryRow({ last_run_status: "bogus", last_run_at: "2026-01-01T02:00:00.000Z" }))),
  },
  {
    name: "summary-numeric-at-throws",
    run: () => outcome(() => toSummary(summaryRow({ last_run_at: 5 }))),
  },
  {
    name: "summary-missing-steps-throws",
    run: () => {
      const { steps: _steps, ...row } = summaryRow();
      return outcome(() => toSummary(row));
    },
  },
  {
    name: "version-normal",
    run: () =>
      outcome(() =>
        toVersion({ version_id: "version-1", created_at: "2026-01-01T00:00:00.000Z", kind: "auto", graph_revision: 7 }),
      ),
  },
  {
    name: "version-invalid-kind-throws",
    run: () =>
      outcome(() =>
        toVersion({
          version_id: "version-1",
          created_at: "2026-01-01T00:00:00.000Z",
          kind: "bogus",
          graph_revision: 7,
        }),
      ),
  },
  {
    name: "version-missing-revision-throws",
    run: () =>
      outcome(() => toVersion({ version_id: "version-1", created_at: "2026-01-01T00:00:00.000Z", kind: "run" })),
  },
];

const summary = { id: "workflow-1", title: "Daily", steps: 4, updatedAt: "2026-01-01T01:00:00.000Z" };
const UNAVAILABLE = { error: "Native operation is unavailable." };
const EXPECTED: Readonly<Record<string, Outcome>> = {
  "summary-no-last-run": { value: { ...summary, lastRun: null } },
  "summary-last-run-paused": {
    value: { ...summary, lastRun: { status: "done", at: "2026-01-01T02:00:00.000Z" }, paused: true },
  },
  "summary-invalid-status-null-lastrun": { value: { ...summary, lastRun: null } },
  "summary-numeric-at-throws": { error: "Invalid SQLite column last_run_at." },
  "summary-missing-steps-throws": { error: "Invalid SQLite column." },
  "version-invalid-kind-throws": { error: "Invalid SQLite column." },
  "version-missing-revision-throws": { error: "Invalid SQLite column." },
  "version-normal": {
    value: { id: "version-1", at: "2026-01-01T00:00:00.000Z", kind: "auto", revision: 7 },
  },
};

function compare(entry: DecodeCase): void {
  results.push({ name: entry.name, pass: isDeepStrictEqual(entry.run(), EXPECTED[entry.name]) });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WORKFLOW_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `workflow store library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  process.env.OPENBOT_WORKFLOW_STORE_DISABLED = "1";
  results.push({
    name: "disabled-throws",
    pass: isDeepStrictEqual(
      outcome(() => toSummary(summaryRow())),
      UNAVAILABLE,
    ),
  });
  delete process.env.OPENBOT_WORKFLOW_STORE_DISABLED;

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
