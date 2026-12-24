import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowNode } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeAdapter } from "../src/backend/native-request";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const callNative = nativeAdapter("workflows/workflow-layout");
function arrangeInsertedNative(
  start: readonly unknown[],
  edges: readonly unknown[],
  placed: readonly { readonly id: string; readonly withFrom: boolean }[],
  pinned: readonly string[],
): string | undefined {
  return callNative.select("text", {
    op: "arrangeInserted",
    start: [...start],
    edges: [...edges],
    placed: placed.map((item) => ({ id: item.id, withFrom: item.withFrom })),
    pinned: [...pinned],
  });
}
function newEdgeNative(fields: NativeRecord<"NewEdgeInput">): string | undefined {
  return callNative.select("text", {
    op: "newEdge",
    from: fields.from,
    to: fields.to,
    edgeType: fields.edgeType,
    branch: fields.branch,
    opCode: fields.op,
    portsOut: [...fields.portsOut],
    portsIn: [...fields.portsIn],
  });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-7-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => canonical(entry)).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}
function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function node(id: string, kind: WorkflowNode["kind"], x: number, y: number): WorkflowNode {
  return { id, kind, at: { x, y }, fields: {} };
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({ name, pass: canonical(native) === canonical(expected), nativeUsed: native !== undefined });
}
check("card-size-agent", parseNative(workflowLayoutOps.cardSizeNative(node("a", "agent", 0, 0))), {
  width: 350,
  height: 230,
});
check(
  "card-size-sized",
  parseNative(workflowLayoutOps.cardSizeNative({ ...node("a", "agent", 0, 0), size: { width: 111, height: 55 } })),
  { width: 111, height: 55 },
);
check(
  "crowds-near",
  workflowLayoutOps.crowdsNative(node("a", "agent", 0, 0), { x: 10, y: 10 }, node("b", "agent", 400, 0)),
  true,
);
check(
  "crowds-far",
  workflowLayoutOps.crowdsNative(node("a", "agent", 0, 0), { x: 0, y: 0 }, node("b", "agent", 900, 900)),
  false,
);
check(
  "free-place-far",
  parseNative(
    workflowLayoutOps.freePlaceNative(node("a", "agent", 0, 0), { x: 500, y: 600 }, [node("b", "agent", 900, 900)]),
  ),
  { x: 500, y: 600 },
);
check(
  "free-place-pushes-down",
  parseNative(workflowLayoutOps.freePlaceNative(node("a", "agent", 0, 0), { x: 0, y: 0 }, [node("b", "agent", 0, 0)])),
  { x: 0, y: 294 },
);
check(
  "place-node-upstream",
  parseNative(
    workflowLayoutOps.placeNodeNative(
      [node("u", "agent", 100, 50), node("n", "agent", 0, 0)],
      node("n", "agent", 0, 0),
      node("u", "agent", 100, 50),
      null,
    ),
  ),
  { x: 570, y: 50 },
);
check(
  "place-node-branch-no",
  parseNative(
    workflowLayoutOps.placeNodeNative(
      [node("u", "condition", 0, 10), node("n", "agent", 0, 0)],
      node("n", "agent", 0, 0),
      node("u", "condition", 0, 10),
      "no",
    ),
  ),
  { x: 420, y: 304 },
);
const arrangeStart = [node("u", "agent", 0, 0), node("n", "agent", 10, 10), node("d", "agent", 2000, 0)];
const arrangeEdges = [
  { from: "u", to: "n", type: "text" },
  { from: "n", to: "d", type: "text" },
];
const arrangedRaw = parseNative(arrangeInsertedNative(arrangeStart, arrangeEdges, [{ id: "n", withFrom: true }], []));
const arranged = Array.isArray(arrangedRaw) ? arrangedRaw : undefined;
function arrangedAt(index: number): DynamicRecord | undefined {
  const entry = arranged?.[index];
  return isDynamicRecord(entry) && isDynamicRecord(entry.at) ? entry.at : undefined;
}
results.push({
  name: "arrange-inserted",
  pass:
    arranged !== undefined &&
    arranged.length === 3 &&
    arrangedAt(1)?.x === 470 &&
    arrangedAt(1)?.y === 0 &&
    arrangedAt(2)?.x === 2000,
  nativeUsed: arranged !== undefined,
});
check(
  "new-edge-self",
  parseNative(
    newEdgeNative({
      from: { id: "a", kind: "agent" },
      to: { id: "a", kind: "agent" },
      edgeType: null,
      branch: null,
      op: 2,
      portsOut: ["text"],
      portsIn: ["text"],
    }),
  ),
  { refusal: "Op 2: a node cannot connect to itself." },
);
check(
  "new-edge-port",
  parseNative(
    newEdgeNative({
      from: { id: "a", kind: "agent" },
      to: { id: "b", kind: "output" },
      edgeType: null,
      branch: "yes",
      op: 1,
      portsOut: ["plain", "text"],
      portsIn: ["text"],
    }),
  ),
  { edge: { id: "a.yes>b:text", from: "a", to: "b", type: "text", branch: "yes" } },
);
check(
  "new-edge-none",
  parseNative(
    newEdgeNative({
      from: { id: "a", kind: "agent" },
      to: { id: "b", kind: "output" },
      edgeType: null,
      branch: null,
      op: 3,
      portsOut: ["plain"],
      portsIn: ["text"],
    }),
  ),
  { refusal: "Op 3: agent cannot connect to output." },
);
check(
  "compact-step",
  parseNative(
    workflowLayoutOps.compactStepNative(
      {
        id: "s1",
        nodeId: "n1",
        status: "done",
        waiting: true,
        branch: "yes",
        error: "boom",
        output: "out",
        hasOutput: true,
      },
      { kind: "agent", label: "My step" },
      "out",
      { settings: { prompt: "hi" } },
    ),
  ),
  {
    stepId: "s1",
    nodeId: "n1",
    kind: "agent",
    label: "My step",
    status: "done",
    waitsInAgentQueue: true,
    branch: "yes",
    error: "boom",
    output: "out",
    settings: { prompt: "hi" },
  },
);
check(
  "compact-run",
  parseNative(
    workflowLayoutOps.compactRunNative(
      { id: "r1", number: 7, status: "failed", error: "bad", startedAt: "2026-01-01T00:00:00Z" },
      [{ stepId: "s1" }],
    ),
  ),
  {
    runId: "r1",
    number: 7,
    status: "failed",
    error: "bad",
    startedAt: "2026-01-01T00:00:00Z",
    steps: [{ stepId: "s1" }],
  },
);
check(
  "graph-problem-invalid",
  workflowLayoutOps.graphProblemNative(false, null, null),
  "The workflow is over a limit or has an invalid node or field.",
);
check("graph-problem-none", workflowLayoutOps.graphProblemNative(true, null, null), "");
check(
  "graph-problem-found",
  workflowLayoutOps.graphProblemNative(
    true,
    { edge: { from: "a", to: "b" }, problem: "port" },
    "the nodes have no matching port of this type",
  ),
  "Edge a -> b: the nodes have no matching port of this type.",
);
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
  throw new Error(`${report.failed} workflow layout 7 case(s) differ. See ${join(outDir, "report.json")}`);
}
