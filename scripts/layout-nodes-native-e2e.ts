import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const callNative16 = nativeAdapter("workflows/layout-nodes");
const { layoutNodesAllNative } = callNative16.api;

const COLUMN_GAP = 120;

import { WORKFLOW_MAX_COORDINATE, type WorkflowEdge, type WorkflowNode } from "@openbot/contracts/ipc";

const ROW_GAP = 64;

function layoutNodesDecision(
  nodes: readonly WorkflowNode[],
  edges: readonly WorkflowEdge[],
  moving: ReadonlySet<string>,
): WorkflowNode[] {
  const native = layoutNodesAllNative({
    nodes,
    edges,
    moving: [...moving],
    columnGap: COLUMN_GAP,
    rowGap: ROW_GAP,
    maxCoordinate: WORKFLOW_MAX_COORDINATE,
    returnNodes: true,
  });
  if (native?.length === nodes.length) {
    const parsed: WorkflowNode[] = JSON.parse(JSON.stringify(native));
    return parsed;
  }
  throw new Error("Native operation is unavailable.");
}

interface LayoutTestNode {
  readonly id: string;
  readonly kind: string;
  readonly at: { x: number; y: number };
  readonly size: { width: number; height: number };
}

function withPositions(
  nodes: LayoutTestNode[],
  positions: readonly DynamicRecord[] | undefined,
): LayoutTestNode[] | undefined {
  if (positions === undefined) return undefined;
  const byId = new Map<string, { x: number; y: number }>();
  for (const entry of positions) {
    const id = entry.id;
    const x = entry.x;
    const y = entry.y;
    if (typeof id !== "string" || typeof x !== "number" || typeof y !== "number") return undefined;
    byId.set(id, { x, y });
  }
  return nodes.map((node) => {
    const at = byId.get(node.id);
    return at ? { ...node, at: { x: at.x, y: at.y } } : node;
  });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "layout-nodes-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "layout-chain",
    run: () =>
      layoutNodesDecision(
        JSON.parse(
          JSON.stringify([
            { id: "a", kind: "agent", at: { x: 0, y: 0 }, size: { width: 100, height: 50 } },
            { id: "b", kind: "agent", at: { x: 0, y: 0 }, size: { width: 100, height: 50 } },
          ]),
        ),
        JSON.parse(JSON.stringify([{ id: "e1", from: "a", to: "b" }])),
        new Set(["a", "b"]),
      ),
    native: () =>
      withPositions(
        [
          { id: "a", kind: "agent", at: { x: 0, y: 0 }, size: { width: 100, height: 50 } },
          { id: "b", kind: "agent", at: { x: 0, y: 0 }, size: { width: 100, height: 50 } },
        ],
        layoutNodesAllNative({
          nodes: [
            { id: "a", kind: "agent", x: 0, y: 0, width: 100, height: 50 },
            { id: "b", kind: "agent", x: 0, y: 0, width: 100, height: 50 },
          ],
          edges: [{ from: "a", to: "b", branch: null }],
          moving: ["a", "b"],
          columnGap: 120,
          rowGap: 64,
          maxCoordinate: 1000000,
        }),
      ),
  },
  {
    name: "layout-no-moving",
    run: () =>
      layoutNodesDecision(
        JSON.parse(JSON.stringify([{ id: "a", kind: "agent", at: { x: 5, y: 7 }, size: { width: 10, height: 10 } }])),
        JSON.parse("[]"),
        new Set(),
      ),
    native: () =>
      withPositions(
        [{ id: "a", kind: "agent", at: { x: 5, y: 7 }, size: { width: 10, height: 10 } }],
        layoutNodesAllNative({
          nodes: [{ id: "a", kind: "agent", x: 5, y: 7, width: 10, height: 10 }],
          edges: [],
          moving: [],
          columnGap: 120,
          rowGap: 64,
          maxCoordinate: 1000000,
        }),
      ),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = entry.native();
  const wired = entry.run();
  const pass = matches(wired, expected);
  results.push({ name: entry.name, pass, nativeUsed: expected !== undefined });
}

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
  throw new Error(`${report.failed} layout-nodes-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
