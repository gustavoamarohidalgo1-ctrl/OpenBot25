import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";

import {
  type StoredWorkflowRun,
  type StoredWorkflowStep,
  publicRun,
  publicStep,
} from "../src/backend/workflows/workflow-run-store";
import {
  branchPickNative,
  publicRunNative,
  runCursorNative,
  stepSourcesValidNative,
} from "../src/backend/workflows/workflow-run-store-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/workflow-run-store-parity-e2e");

function libraryFile():
  | "openbot_workflow_run_store.dll"
  | "libopenbot_workflow_run_store.dylib"
  | "libopenbot_workflow_run_store.so" {
  if (process.platform === "win32") return "openbot_workflow_run_store.dll";
  if (process.platform === "darwin") return "libopenbot_workflow_run_store.dylib";
  return "libopenbot_workflow_run_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "public-run-full": {
    id: "run-1",
    workflowId: "wf-1",
    number: 3,
    triggerNodeId: "node-1",
    source: "manual",
    status: "running",
    error: "boom",
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: "2026-01-01T01:00:00.000Z",
  },
  "public-run-null-trigger": {
    id: "run-1",
    workflowId: "wf-1",
    number: 3,
    triggerNodeId: null,
    source: "manual",
    status: "done",
    error: null,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
  },
  "public-step-full": {
    id: "step-1",
    workflowId: "wf-1",
    runId: "run-1",
    nodeId: "node-2",
    attempt: 1,
    agentId: "agent-1",
    status: "running",
    output: "ok",
    branch: null,
    error: null,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
  },
  "public-step-nulls": {
    id: "step-1",
    workflowId: "wf-1",
    runId: null,
    nodeId: "node-2",
    attempt: 1,
    agentId: null,
    status: "done",
    output: null,
    branch: "yes",
    error: null,
    startedAt: null,
    endedAt: null,
  },
};

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

function storedRun(overrides: Partial<StoredWorkflowRun> = {}): StoredWorkflowRun {
  return {
    id: "run-1",
    workflowId: "wf-1",
    number: 3,
    triggerNodeId: "node-1",
    source: "manual",
    status: "running",
    error: null,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
    graph: { nodes: [], edges: [], strokes: [] },
    fromNodeId: null,
    scheduledFor: null,
    payload: null,
    ...overrides,
  };
}

function storedStep(overrides: Partial<StoredWorkflowStep> = {}): StoredWorkflowStep {
  return {
    id: "step-1",
    workflowId: "wf-1",
    runId: "run-1",
    nodeId: "node-2",
    attempt: 1,
    agentId: "agent-1",
    status: "running",
    output: null,
    branch: "yes",
    error: null,
    startedAt: "2026-01-01T00:00:00.000Z",
    endedAt: null,
    kind: "agent",
    input: "{}",
    settings: null,
    sources: null,
    deliveryId: "delivery-1",
    turnId: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    sequence: 7,
    ...overrides,
  };
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WORKFLOW_RUN_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `workflow run store library not found at ${libraryPath}`);

  compare("public-run-full", () => publicRun(storedRun({ error: "boom", endedAt: "2026-01-01T01:00:00.000Z" })));
  compare("public-run-null-trigger", () => publicRun(storedRun({ triggerNodeId: null, status: "done" })));
  compare("public-step-full", () => publicStep(storedStep({ output: "ok", branch: null })));
  compare("public-step-nulls", () =>
    publicStep(storedStep({ runId: null, agentId: null, startedAt: null, endedAt: null, status: "done" })),
  );

  assert.notEqual(publicRunNative(storedRun()), undefined, "native public run fixture");

  results.push({
    name: "cursor-sources-branch",
    pass:
      JSON.stringify(runCursorNative("2026-01-01T00:00:00.000Z|run-9")) ===
        '{"startedAt":"2026-01-01T00:00:00.000Z","runId":"run-9"}' &&
      JSON.stringify(runCursorNative("plain")) === '{"startedAt":"plain","runId":""}' &&
      stepSourcesValidNative(true, [true, true]) === true &&
      stepSourcesValidNative(true, [true, false]) === false &&
      stepSourcesValidNative(false, []) === false &&
      branchPickNative("yes", ["yes", "no"]) === "yes" &&
      branchPickNative("maybe", ["yes", "no"]) === null,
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
