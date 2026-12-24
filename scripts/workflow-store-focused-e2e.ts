import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { RoutineSchedule, WorkflowGraph } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { Effect } from "effect";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { WorkflowStore, WorkflowStoreError } from "../src/backend/workflows/workflow-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/workflow-store-focused-e2e");
const libraryFile =
  process.platform === "win32"
    ? "openbot_workflow_store.dll"
    : process.platform === "darwin"
      ? "libopenbot_workflow_store.dylib"
      : "libopenbot_workflow_store.so";
const libraryPath =
  process.env.OPENBOT_WORKFLOW_STORE_PATH ?? resolve(import.meta.dirname, "../native/target/release", libraryFile);
assert.ok(existsSync(libraryPath), `workflow store library not found at ${libraryPath}`);

const checks: string[] = [];
const check = (name: string, ok: boolean, detail?: unknown): void => {
  assert.ok(ok, `${name}${detail === undefined ? "" : `: ${JSON.stringify(detail)}`}`);
  checks.push(name);
};
const at = { x: 0, y: 0 };
const daily: RoutineSchedule = { kind: "daily", time: "09:00" };
const graphOf = (
  options: {
    trigger?: string;
    schedule?: RoutineSchedule;
    task?: string;
    extra?: Record<string, string | number | boolean>;
  } = {},
): WorkflowGraph => ({
  nodes: [
    {
      id: "trigger",
      kind: "trigger",
      at,
      fields: { trigger: options.trigger ?? "schedule", timezone: "UTC" },
      ...(options.schedule === undefined ? { schedule: daily } : { schedule: options.schedule }),
    },
    {
      id: "agent",
      kind: "agent",
      at: { x: 300, y: 0 },
      fields: { agentId: "agent-1", task: options.task ?? "Write", ...(options.extra ?? {}) },
    },
  ],
  edges: [{ id: "edge", from: "trigger", to: "agent", type: "text" }],
  strokes: [],
});
const nodeAt = (index: number): WorkflowGraph["nodes"][number] => {
  const node = graphOf().nodes[index];
  assert.ok(node, `graph node ${index}`);
  return node;
};
const directory = await mkdtemp(join(tmpdir(), "openbot-workflow-store-focused-"));
const database = new OpenBotDatabase(directory);
const calls: { schedule: RoutineSchedule; timezone: string | null; now: Date }[] = [];
let idCounter = 0;
const store = new WorkflowStore({
  database,
  createId: () => `id-${++idCounter}`,
  nextDueAt: (schedule, timezone, now) => {
    calls.push({ schedule, timezone, now });
    return schedule.kind === "daily" ? "2026-01-02T09:00:00.000Z" : "2026-01-03T09:00:00.000Z";
  },
});
type RefusedKey =
  | "error.workflow.annotation"
  | "error.workflow.branch"
  | "error.workflow.conditionBranch"
  | "error.workflow.duplicateEdge"
  | "error.workflow.newerSteps"
  | "error.workflow.port"
  | "error.workflow.unknownValue";
const failureOf = (work: () => void): Error | null => {
  try {
    work();
    return null;
  } catch (error) {
    return error instanceof Error ? error : new Error(String(error));
  }
};
const refused = (name: string, key: RefusedKey, work: () => void): void => {
  const error = failureOf(work);
  check(
    name,
    error instanceof WorkflowStoreError && error.code === "refused" && error.message === sourceText(key),
    error,
  );
};
let passed = false;
let failure: string | undefined;
try {
  await Effect.runPromise(database.initialize());
  refused("annotation edge refused", "error.workflow.annotation", () =>
    store.create({
      title: "bad",
      graph: {
        nodes: [
          { id: "trigger", kind: "trigger", at, fields: { trigger: "manual" } },
          { id: "note", kind: "note", at, fields: {} },
        ],
        edges: [{ id: "e", from: "trigger", to: "note", type: "text" }],
        strokes: [],
      },
    }),
  );
  refused("port edge refused", "error.workflow.port", () =>
    store.create({
      title: "bad",
      graph: {
        nodes: [nodeAt(0), nodeAt(1)],
        edges: [{ id: "e", from: "trigger", to: "agent", type: "image" }],
        strokes: [],
      },
    }),
  );
  refused("branch edge refused", "error.workflow.branch", () =>
    store.create({
      title: "bad",
      graph: {
        nodes: [nodeAt(0), { id: "ask", kind: "condition", at, fields: {} }, nodeAt(1)],
        edges: [
          { id: "e1", from: "trigger", to: "ask", type: "text", branch: "yes" },
          { id: "e2", from: "ask", to: "agent", type: "text", branch: "yes" },
        ],
        strokes: [],
      },
    }),
  );
  refused("condition branch edge refused", "error.workflow.conditionBranch", () =>
    store.create({
      title: "bad",
      graph: {
        nodes: [nodeAt(0), { id: "ask", kind: "condition", at, fields: {} }, nodeAt(1)],
        edges: [
          { id: "e1", from: "trigger", to: "ask", type: "text" },
          { id: "e2", from: "ask", to: "agent", type: "text" },
        ],
        strokes: [],
      },
    }),
  );
  refused("duplicate edge refused", "error.workflow.duplicateEdge", () =>
    store.create({
      title: "bad",
      graph: {
        nodes: graphOf().nodes,
        edges: [
          { id: "e1", from: "trigger", to: "agent", type: "text" },
          { id: "e2", from: "trigger", to: "agent", type: "text" },
        ],
        strokes: [],
      },
    }),
  );
  const unknownGraph = (trigger: string): WorkflowGraph => ({
    nodes: [{ id: "trigger", kind: "trigger", at, fields: { trigger } }],
    edges: [],
    strokes: [],
  });
  refused("unknown value refused", "error.workflow.unknownValue", () =>
    store.create({ title: "bad", graph: unknownGraph("bogus") }),
  );

  const now0 = new Date("2026-01-01T00:00:00.000Z");
  const created = store.create({ title: "  Daily  ", graph: graphOf() }, now0);
  const workflowId = created.summary.id;
  check(
    "create summary",
    created.summary.id === workflowId &&
      created.summary.title === "Daily" &&
      created.summary.steps === 2 &&
      created.summary.paused === undefined &&
      created.summary.lastRun === null,
    created.summary,
  );
  check(
    "create graph",
    created.graph.nodes.length === 2 &&
      created.graph.edges.length === 1 &&
      created.graph.strokes.length === 0 &&
      created.graph.nodes[0]?.schedule?.kind === "daily",
    created.graph,
  );
  check(
    "create triggers",
    created.triggers.length === 1 &&
      created.triggers[0]?.nodeId === "trigger" &&
      created.triggers[0]?.type === "schedule" &&
      created.triggers[0]?.nextDueAt === "2026-01-02T09:00:00.000Z" &&
      created.triggers[0]?.webhookUrl === null,
    created.triggers,
  );
  check(
    "create revision and formats",
    created.revision === 0 && typeof created.format === "number" && created.hostFormat === 4,
    { revision: created.revision, format: created.format, hostFormat: created.hostFormat },
  );
  check(
    "create planned schedule",
    calls.length === 1 && calls[0]?.timezone === "UTC" && calls[0]?.schedule.kind === "daily" && calls[0]?.now === now0,
    calls,
  );
  check(
    "list",
    store.list().some((row) => row.id === workflowId && row.title === "Daily"),
  );
  const listed = store.listWithGraphs();
  check(
    "listWithGraphs",
    listed.length === 1 &&
      listed[0]?.summary.id === workflowId &&
      listed[0]?.graph.nodes.length === 2 &&
      listed[0]?.needsNewerApp === undefined,
    listed,
  );
  check(
    "workflowsOfAgent",
    store.workflowsOfAgent("agent-1").includes(workflowId) && store.workflowsOfAgent("other").length === 0,
    store.workflowsOfAgent("agent-1"),
  );
  check("rename", store.rename(workflowId, "  Renamed ", now0).title === "Renamed");
  const missingRename = failureOf(() => store.rename("missing", "X", now0));
  check(
    "rename missing",
    missingRename instanceof WorkflowStoreError &&
      missingRename.code === "missing" &&
      missingRename.message === sourceText("error.workflow.missing"),
    missingRename,
  );

  const conflict = store.saveGraph(workflowId, 9, graphOf({ task: "Changed" }), new Date("2026-01-01T00:01:00.000Z"));
  check(
    "saveGraph conflict",
    conflict.ok === false && conflict.conflict.summary.id === workflowId && conflict.conflict.revision === 0,
    conflict,
  );
  check("conflict adds no version", store.versions(workflowId).length === 0, store.versions(workflowId));
  const saved1 = store.saveGraph(workflowId, 0, graphOf({ task: "Changed" }), new Date("2026-01-01T00:01:00.000Z"));
  check("saveGraph ok", saved1.ok === true && saved1.revision === 1, saved1);
  check("unchanged trigger skips callback", calls.length === 1, calls.length);
  const versions1 = store.versions(workflowId);
  check(
    "auto version added",
    versions1.length === 1 && versions1[0]?.kind === "auto" && versions1[0]?.revision === 1,
    versions1,
  );
  const firstVersionId = versions1[0]?.id ?? "";
  check(
    "graph saved",
    store.detail(workflowId)?.graph.nodes.find((node) => node.id === "agent")?.fields.task === "Changed",
  );
  const saved2 = store.saveGraph(workflowId, 1, graphOf({ task: "Changed 2" }), new Date("2026-01-01T00:02:00.000Z"));
  check(
    "saveGraph throttles auto version",
    saved2.ok === true && saved2.revision === 2 && store.versions(workflowId).length === 1,
    { saved2, versions: store.versions(workflowId) },
  );
  const saved3 = store.saveGraph(workflowId, 2, graphOf({ task: "Changed 3" }), new Date("2026-01-01T00:07:00.000Z"));
  check(
    "saveGraph adds later auto version",
    saved3.ok === true && saved3.revision === 3 && store.versions(workflowId).length === 2,
    { saved3, versions: store.versions(workflowId) },
  );
  const oldGraph = store.versionGraph(workflowId, firstVersionId);
  check("versionGraph", oldGraph?.nodes.find((node) => node.id === "agent")?.fields.task === "Changed", oldGraph);
  const restored = store.restoreVersion(workflowId, firstVersionId, new Date("2026-01-01T00:08:00.000Z"));
  check(
    "restoreVersion restores graph and revision",
    restored.revision === 4 &&
      restored.graph.nodes.find((node) => node.id === "agent")?.fields.task === "Changed" &&
      restored.summary.title === "Renamed",
    { revision: restored.revision, title: restored.summary.title },
  );
  const afterRestore = store.versions(workflowId);
  check(
    "restoreVersion adds restore version",
    afterRestore.length === 3 && afterRestore[0]?.kind === "restore" && afterRestore[0]?.revision === 3,
    afterRestore,
  );
  const missingRestore = failureOf(() =>
    store.restoreVersion(workflowId, "missing-version", new Date("2026-01-01T00:09:00.000Z")),
  );
  check(
    "restore missing version",
    missingRestore instanceof WorkflowStoreError &&
      missingRestore.code === "missing" &&
      missingRestore.message === sourceText("error.workflow.versionMissing"),
    missingRestore,
  );

  const placeholderGraph: WorkflowGraph = {
    nodes: [{ id: "agent", kind: "note", at: { x: 300, y: 0 }, locked: true, fields: {} }],
    edges: [],
    strokes: [],
  };
  refused("placeholder refusal", "error.workflow.newerSteps", () =>
    store.saveGraph(workflowId, 4, placeholderGraph, new Date("2026-01-01T00:10:00.000Z")),
  );

  const savedUnknown = store.create({ title: "Saved unknown", graph: unknownGraph("bogus") }, now0, "saved");
  const unchangedUnknown = store.saveGraph(
    savedUnknown.summary.id,
    0,
    unknownGraph("bogus"),
    new Date("2026-01-01T00:11:00.000Z"),
  );
  check("saved unknown value unchanged allowed", unchangedUnknown.ok === true, unchangedUnknown);
  refused("saved unknown value changed refused", "error.workflow.unknownValue", () =>
    store.saveGraph(savedUnknown.summary.id, 1, unknownGraph("bogus2"), new Date("2026-01-01T00:12:00.000Z")),
  );

  const pausedNow = new Date("2026-01-01T01:00:00.000Z");
  const paused = store.setPaused(workflowId, true, pausedNow);
  check("setPaused true", paused.paused === true, paused);
  const pausedDetail = store.detail(workflowId);
  check("paused trigger hides next due", pausedDetail?.triggers[0]?.nextDueAt === null, pausedDetail?.triggers);
  check("paused nextTriggerDueAt null", store.nextTriggerDueAt() === null, store.nextTriggerDueAt());
  check("paused dueTriggers empty", store.dueTriggers(new Date("2026-01-03T00:00:00.000Z")).length === 0);
  const callsBeforeResume = calls.length;
  const resumed = store.setPaused(workflowId, false, new Date("2026-01-01T01:05:00.000Z"));
  check(
    "setPaused false plans schedules",
    resumed.paused === undefined &&
      calls.length === callsBeforeResume + 1 &&
      store.detail(workflowId)?.triggers[0]?.nextDueAt === "2026-01-02T09:00:00.000Z",
    { resumed, calls: calls.length - callsBeforeResume },
  );
  const dueAt = "2026-01-02T09:00:00.000Z";
  check("nextTriggerDueAt", store.nextTriggerDueAt() === dueAt, store.nextTriggerDueAt());
  const dueNow = new Date("2026-01-02T09:00:01.000Z");
  const due = store.dueTriggers(dueNow);
  const firstDue = due[0];
  assert.ok(firstDue, "due trigger");
  check(
    "dueTriggers",
    due.length === 1 &&
      due[0]?.workflowId === workflowId &&
      due[0]?.nodeId === "trigger" &&
      due[0]?.dueAt === dueAt &&
      due[0]?.timezone === "UTC" &&
      due[0]?.schedule.kind === "daily",
    due,
  );
  const nextDue = "2026-01-03T09:00:00.000Z";
  check(
    "advanceTrigger updates due",
    store.advanceTrigger(firstDue, nextDue, dueNow) === true && store.nextTriggerDueAt() === nextDue,
    store.nextTriggerDueAt(),
  );
  check("advanceTrigger stale false", store.advanceTrigger(firstDue, "2026-01-04T09:00:00.000Z", dueNow) === false);

  const webhookCreated = store.create({ title: "Webhook", graph: graphOf({ trigger: "webhook" }) }, now0);
  const webhookId = webhookCreated.summary.id;
  check(
    "webhook trigger state",
    webhookCreated.triggers[0]?.type === "webhook" && webhookCreated.triggers[0]?.webhookUrl === null,
    webhookCreated.triggers,
  );
  database.connection
    .prepare(
      "INSERT INTO workflow_trigger_webhooks (workflow_id, node_id, route_id, secret_ciphertext, url, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .run(
      webhookId,
      "trigger",
      "route-1",
      "secret",
      "https://example.test/hook",
      "2026-01-01T00:00:00.000Z",
      "2026-01-01T00:00:00.000Z",
    );
  check(
    "webhook url shown",
    store.detail(webhookId)?.triggers[0]?.webhookUrl === "https://example.test/hook",
    store.detail(webhookId)?.triggers,
  );
  const empty = store.saveGraph(
    webhookId,
    0,
    { nodes: [], edges: [], strokes: [] },
    new Date("2026-01-01T00:13:00.000Z"),
  );
  check(
    "removing webhook trigger",
    empty.ok === true &&
      store.detail(webhookId)?.graph.nodes.length === 0 &&
      store.detail(webhookId)?.triggers.length === 0,
    empty,
  );
  const revoked = database.connection
    .prepare("SELECT route_id FROM projection_webhook_route_revocations WHERE route_id = ?")
    .get("route-1");
  check("removed webhook route is revoked", revoked !== undefined, revoked);

  check(
    "remove workflow",
    store.remove(workflowId, new Date("2026-01-01T02:00:00.000Z")) === true &&
      store.detail(workflowId) === null &&
      store.list().every((row) => row.id !== workflowId),
  );
  check("remove missing false", store.remove(workflowId) === false);
  passed = true;
} catch (error) {
  failure = error instanceof Error ? error.message : String(error);
} finally {
  database.close();
  await rm(directory, { recursive: true, force: true });
  mkdirSync(OUT, { recursive: true });
  const report = { passed, failure, libraryPath, checks };
  writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ passed, failed: passed ? 0 : 1, checks: checks.length, failure })}\n`);
  if (!passed) process.exitCode = 1;
}
