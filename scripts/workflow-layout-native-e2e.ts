import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowEdge, WorkflowNode } from "@openbot/contracts/ipc";
import { nativeAdapter, nativeDocument } from "../src/backend/native-request";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const callNative = nativeAdapter("workflows/workflow-layout");
function stringValue(request: unknown): string | undefined {
  return callNative.select("text", request);
}
function layoutNodesNative(
  nodes: readonly unknown[],
  edges: readonly unknown[],
  moving: readonly string[],
): WorkflowNode[] | undefined {
  return nativeDocument(
    "array",
    stringValue({ op: "layoutNodes", nodes: [...nodes], edges: [...edges], moving: [...moving] }),
  );
}
function mergeFieldsNative(fields: WorkflowNode["fields"], patch: unknown): WorkflowNode["fields"] | undefined {
  return nativeDocument("json", stringValue({ op: "mergeFields", fields, patch: patch ?? null }));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function node(
  id: string,
  kind: WorkflowNode["kind"],
  x: number,
  y: number,
  fields: WorkflowNode["fields"] = {},
): WorkflowNode {
  return { id, kind, at: { x, y }, fields };
}

function edge(from: string, to: string, branch?: string): WorkflowEdge {
  return JSON.parse(
    JSON.stringify(branch === undefined ? { from, to, type: "text" } : { from, to, type: "text", branch }),
  );
}

const chainNodes = [node("a", "agent", 0, 0), node("b", "agent", 300, 10), node("c", "agent", 600, 20)];
const chainEdges = [edge("a", "b"), edge("b", "c")];
const results: CaseResult[] = [];
function checkLayout(name: string, nodes: WorkflowNode[], edges: WorkflowEdge[], moving: string[]): void {
  process.env.OPENBOT_WORKFLOW_LAYOUT_DISABLED = "1";
  const nativeDisabled = layoutNodesNative(nodes, edges, moving);
  delete process.env.OPENBOT_WORKFLOW_LAYOUT_DISABLED;
  const native = layoutNodesNative(nodes, edges, moving);
  const pass =
    native !== undefined &&
    nativeDisabled === undefined &&
    Array.isArray(native) &&
    native.length === nodes.length &&
    native.every(
      (entry, index) => entry.id === nodes[index]?.id && Number.isFinite(entry.at.x) && Number.isFinite(entry.at.y),
    );
  results.push({ name, pass, nativeUsed: native !== undefined });
}
checkLayout("chain", chainNodes, chainEdges, ["a", "b", "c"]);
checkLayout("none-moving", chainNodes, chainEdges, []);
checkLayout("single", [node("only", "trigger", 5, 5)], [], ["only"]);
const condNodes = [node("cond", "condition", 0, 0), node("yes", "agent", 300, 0), node("no", "agent", 300, 200)];
const condEdges = [edge("cond", "yes", "yes"), edge("cond", "no", "no")];
checkLayout("condition-branches", condNodes, condEdges, ["cond", "yes", "no"]);

const merged = mergeFieldsNative({ a: 1, b: 2 }, { b: null, c: 3 });
results.push({
  name: "merge-fields",
  pass: JSON.stringify(merged) === JSON.stringify({ a: 1, c: 3 }),
  nativeUsed: merged !== undefined,
});
results.push({
  name: "edge-id-plain",
  pass: workflowLayoutOps.edgeIdNative("a", "b", "plain", undefined) === "a>b:plain",
  nativeUsed: workflowLayoutOps.edgeIdNative("a", "b", "plain", undefined) !== undefined,
});
results.push({
  name: "edge-id-branch",
  pass: workflowLayoutOps.edgeIdNative("a", "b", "plain", "no") === "a.no>b:plain",
  nativeUsed: true,
});
const label = workflowLayoutOps.stepLabelNative("agent", "Field  Label", "  My   Step ");
results.push({
  name: "step-label",
  pass: label === "agent\0My Step",
  nativeUsed: label !== undefined,
});
results.push({
  name: "changes-trigger",
  pass:
    workflowLayoutOps.changesTriggerEventNative(true, false) === true &&
    workflowLayoutOps.changesTriggerEventNative(false, false) === false,
  nativeUsed: true,
});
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
  throw new Error(`${report.failed} workflow layout case(s) differ. See ${join(outDir, "report.json")}`);
}
