import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentAccessLevel, WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import {
  memberCanUseWorkflow,
  memberSeesWorkflow,
  type WorkflowMemberAccess,
  workflowChangeNeedsAdmin,
} from "../src/backend/workflows/workflow-access";
import { nativeLibrary } from "../src/backend/native-request";

const { select } = nativeLibrary("workflows/workflow-access");
const workflowChangedNative = (before: ReadonlyMap<string, string>, after: ReadonlyMap<string, string>) =>
  select("boolean", { op: "changed", before: [...before], after: [...after] }, "changed");
const workflowSeesNative = (admin: boolean, entries: readonly object[]) =>
  select("boolean", { op: "sees", admin, entries }, "sees");
const workflowCanUseNative = (requiredRank: number, ranks: readonly number[]) =>
  select("boolean", { op: "canUse", requiredRank, entries: ranks.map((rank) => ({ rank })) }, "canUse");

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-access-native-e2e");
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

const changedCases: Array<{
  name: string;
  before: Map<string, string>;
  after: Map<string, string>;
  expected: boolean;
}> = [
  { name: "same", before: new Map([["a", "1"]]), after: new Map([["a", "1"]]), expected: false },
  { name: "diff-value", before: new Map([["a", "1"]]), after: new Map([["a", "2"]]), expected: true },
  { name: "new-key", before: new Map([["a", "1"]]), after: new Map([["b", "1"]]), expected: true },
  {
    name: "removed-only",
    before: new Map([
      ["a", "1"],
      ["b", "2"],
    ]),
    after: new Map([["a", "1"]]),
    expected: false,
  },
  { name: "empty-after", before: new Map([["a", "1"]]), after: new Map(), expected: false },
  { name: "unicode-same", before: new Map([["año", "¿“ñ”? 😀"]]), after: new Map([["año", "¿“ñ”? 😀"]]), expected: false },
  { name: "unicode-diff", before: new Map([["año", "é"]]), after: new Map([["año", "e\u0301"]]), expected: true },
  { name: "both-empty", before: new Map(), after: new Map(), expected: false },
];

for (const entry of changedCases) {
  const native = workflowChangedNative(entry.before, entry.after);
  record(`changed:${entry.name}`, native === entry.expected, native !== undefined);
}

const seesCases: Array<{
  name: string;
  admin: boolean;
  entries: Array<{ levelNone: boolean; known: boolean }>;
  expected: boolean;
}> = [
  { name: "empty", admin: false, entries: [], expected: true },
  { name: "admin-any-known", admin: true, entries: [{ levelNone: false, known: false }], expected: true },
  { name: "known-viewer", admin: false, entries: [{ levelNone: false, known: true }], expected: true },
  { name: "unknown-viewer", admin: false, entries: [{ levelNone: false, known: false }], expected: false },
  { name: "none-level", admin: true, entries: [{ levelNone: true, known: true }], expected: false },
  {
    name: "second-fails",
    admin: false,
    entries: [
      { levelNone: false, known: true },
      { levelNone: false, known: false },
    ],
    expected: false,
  },
];

for (const entry of seesCases) {
  const native = workflowSeesNative(entry.admin, entry.entries);
  record(`sees:${entry.name}`, native === entry.expected, native !== undefined);
}

const canUseCases: Array<{ name: string; required: number; ranks: number[]; expected: boolean }> = [
  { name: "empty", required: 2, ranks: [], expected: true },
  { name: "equal", required: 2, ranks: [2, 3], expected: true },
  { name: "below", required: 2, ranks: [3, 1], expected: false },
  { name: "none", required: 0, ranks: [0], expected: true },
];

for (const entry of canUseCases) {
  const native = workflowCanUseNative(entry.required, entry.ranks);
  record(`can-use:${entry.name}`, native === entry.expected, native !== undefined);
}

function nodeOf(id: string, kind: WorkflowNode["kind"], fields: WorkflowNode["fields"]): WorkflowNode {
  return { id, kind, at: { x: 0, y: 0 }, fields };
}

function graphOf(nodes: WorkflowNode[]): WorkflowGraph {
  return { nodes, edges: [], strokes: [] };
}

function agentGraph(ids: string[]): WorkflowGraph {
  return graphOf(ids.map((agentId, index) => nodeOf(`a${index}`, "agent", { agentId })));
}

function channelGraph(connectionId: string, placeId: string): WorkflowGraph {
  return graphOf([nodeOf("out1", "output", { target: "channel", connectionId, placeId })]);
}

function triggerGraph(extra: string): WorkflowGraph {
  return graphOf([nodeOf("tr1", "trigger", { trigger: "discord", extra })]);
}

const levels: Record<string, AgentAccessLevel> = {
  "agent-1": "view",
  "agent-2": "chat",
  "agent-3": "manage",
  "agent-4": "none",
};

function accessOf(admin: boolean): WorkflowMemberAccess {
  return {
    admin,
    agentLevel: (agentId) => levels[agentId] ?? "none",
  };
}

interface WiredOutcome {
  samePlace: boolean;
  placeConnChanged: boolean;
  placeIdChanged: boolean;
  adminSame: boolean;
  adminChanged: boolean;
  adminRemoved: boolean;
  seesKnown: boolean;
  seesUnknown: boolean;
  seesAdmin: boolean;
  seesNone: boolean;
  seesEmpty: boolean;
  canChat: boolean;
  canManage: boolean;
  canView: boolean;
}

function wiredRun(): WiredOutcome {
  const known = new Set(["agent-1", "agent-2"]);
  return {
    samePlace: workflowChangeNeedsAdmin(channelGraph("c1", "p1"), channelGraph("c1", "p1")),
    placeConnChanged: workflowChangeNeedsAdmin(channelGraph("c1", "p1"), channelGraph("c2", "p1")),
    placeIdChanged: workflowChangeNeedsAdmin(channelGraph("c1", "p1"), channelGraph("c1", "p2")),
    adminSame: workflowChangeNeedsAdmin(triggerGraph("Año “ñ” 😀"), triggerGraph("Año “ñ” 😀")),
    adminChanged: workflowChangeNeedsAdmin(triggerGraph("canción"), triggerGraph("cancion")),
    adminRemoved: workflowChangeNeedsAdmin(triggerGraph("a"), graphOf([])),
    seesKnown: memberSeesWorkflow(accessOf(false), agentGraph(["agent-1", "agent-2"]), known),
    seesUnknown: memberSeesWorkflow(accessOf(false), agentGraph(["agent-1", "agent-3"]), known),
    seesAdmin: memberSeesWorkflow(accessOf(true), agentGraph(["agent-1", "agent-3"]), known),
    seesNone: memberSeesWorkflow(accessOf(true), agentGraph(["agent-4"]), known),
    seesEmpty: memberSeesWorkflow(accessOf(false), agentGraph([]), known),
    canChat: memberCanUseWorkflow(accessOf(false), agentGraph(["agent-2", "agent-3"]), "chat"),
    canManage: memberCanUseWorkflow(accessOf(false), agentGraph(["agent-2", "agent-3"]), "manage"),
    canView: memberCanUseWorkflow(accessOf(false), agentGraph(["agent-1", "agent-4"]), "view"),
  };
}

const wiredActual = wiredRun();
record(
  "wired:access",
  same(wiredActual, {
      samePlace: false,
      placeConnChanged: true,
      placeIdChanged: true,
      adminSame: false,
      adminChanged: true,
      adminRemoved: false,
      seesKnown: true,
      seesUnknown: false,
      seesAdmin: true,
      seesNone: false,
      seesEmpty: true,
      canChat: true,
      canManage: false,
      canView: false,
    }),
  true,
);

function fails(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

process.env.OPENBOT_WORKFLOW_ACCESS_DISABLED = "1";
record(
  "disabled:throws",
  fails(() => workflowChangeNeedsAdmin(channelGraph("c1", "p1"), channelGraph("c2", "p1"))),
  false,
);
delete process.env.OPENBOT_WORKFLOW_ACCESS_DISABLED;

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
  throw new Error(`${report.failed} workflow access case(s) differ. See ${join(outDir, "report.json")}`);
}
