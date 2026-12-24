import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowGraph } from "@openbot/contracts/ipc";
import { workflowChangeNeedsAdmin } from "../src/backend/workflows/workflow-access";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-access-builders-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

type NodeInput = WorkflowGraph["nodes"][number];

function node(id: string, kind: NodeInput["kind"], fields: NodeInput["fields"]): NodeInput {
  return { id, kind, at: { x: 0, y: 0 }, fields };
}

function graph(nodes: NodeInput[]): WorkflowGraph {
  return { nodes, edges: [], strokes: [] };
}

const before = graph([
  node("out1", "output", { target: "channel", connectionId: "c1", placeId: "p1" }),
  node("agent1", "agent", { prompt: "hi" }),
]);
const afterPlace = graph([
  node("out1", "output", { target: "channel", connectionId: "c1", placeId: "p2" }),
  node("agent1", "agent", { prompt: "hi" }),
]);
const afterPrompt = graph([
  node("out1", "output", { target: "channel", connectionId: "c1", placeId: "p1" }),
  node("agent1", "agent", { prompt: "Año “nuevo” 😀" }),
]);
const results: CaseResult[] = [];
function fails(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

function runCase(name: string, graphAfter: WorkflowGraph, expected: boolean): void {
  results.push({ name, pass: workflowChangeNeedsAdmin(before, graphAfter) === expected, nativeUsed: true });
}
runCase("place-changed", afterPlace, true);
runCase("prompt-changed", afterPrompt, false);
runCase("identical", before, false);
process.env.OPENBOT_WORKFLOW_ACCESS_BUILDERS_DISABLED = "1";
results.push({
  name: "disabled-throws",
  pass: fails(() => workflowChangeNeedsAdmin(before, afterPlace)),
  nativeUsed: false,
});
delete process.env.OPENBOT_WORKFLOW_ACCESS_BUILDERS_DISABLED;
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
  throw new Error(`${report.failed} workflow access builders case(s) differ. See ${join(outDir, "report.json")}`);
}
