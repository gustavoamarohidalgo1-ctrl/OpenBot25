import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowGraph } from "@openbot/contracts/ipc";
import type { WorkflowOp } from "../src/backend/workflows/workflow-tools";
import { applyWorkflowOps } from "../src/backend/workflows/workflow-tools";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-apply-ops-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function normalized(value: unknown): string {
  return JSON.stringify(value).replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gu, "UUID");
}

const results: CaseResult[] = [];

const graph: WorkflowGraph = {
  nodes: [{ id: "t1", kind: "trigger", at: { x: 0, y: 0 }, fields: { trigger: "manual" } }],
  edges: [],
  strokes: [],
};
const agents = new Set(["agent-1"]);

function runCase(
  name: string,
  ops: WorkflowOp[],
  tidy: boolean,
  check: (text: string, error: string) => string | boolean,
): void {
  let nativeText = "";
  let nativeError = "";
  try {
    nativeText = normalized(applyWorkflowOps(graph, ops, agents, tidy, undefined));
  } catch (error) {
    nativeError = error instanceof Error ? error.message : String(error);
  }
  const verdict = check(nativeText, nativeError);
  results.push({ name, pass: verdict === true, nativeUsed: nativeError.length === 0 });
}

runCase(
  "add-connect",
  [
    { op: "add", kind: "agent", ref: "a1", fields: { agentId: "agent-1" }, at: { x: 400, y: 100 } },
    { op: "connect", from: "t1", to: "a1" },
  ],
  false,
  (text) => text.includes('"kind":"agent"') && text.includes('"agentId":"agent-1"') && text.includes('"from":"t1"'),
);
runCase("update-fields", [{ op: "update", node: "t1", fields: { trigger: "schedule" } }], false, (text) =>
  text.includes('"trigger":"schedule"'),
);
runCase(
  "add-then-remove",
  [
    { op: "add", kind: "note", ref: "n1", fields: {}, at: { x: 10, y: 10 } },
    { op: "remove", node: "n1" },
  ],
  true,
  (text) => !text.includes('"kind":"note"'),
);
runCase(
  "add-unknown-agent",
  [{ op: "add", kind: "agent", fields: { agentId: "ghost" } }],
  false,
  (_text, error) => error.length > 0,
);
runCase("disconnect-missing", [{ op: "disconnect", from: "t1", to: "t1" }], false, (_text, error) => error.length > 0);
runCase(
  "move-node",
  [{ op: "move", node: "t1", at: { x: 99999, y: -5 } }],
  false,
  (text) => text.includes('"x":99999') && text.includes('"y":-5'),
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
  throw new Error(`${report.failed} workflow apply ops case(s) differ. See ${join(outDir, "report.json")}`);
}
