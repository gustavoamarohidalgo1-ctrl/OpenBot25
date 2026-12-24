import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { toStepNative } from "../src/backend/workflows/workflow-run-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "to-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): unknown {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  toStepNative({
    row: {
      step_id: "s1",
      workflow_id: "w1",
      run_id: null,
      node_id: "n1",
      attempt: 2,
      kind: "trigger",
      agent_id: null,
      status: "done",
      delivery_id: null,
      turn_id: "t1",
      input: "hello",
      output: "out",
      branch: null,
      error: null,
      started_at: null,
      ended_at: null,
      created_at: "2026-01-01T00:00:00.000Z",
      sequence: 7,
    },
    settings: null,
    sources: null,
    branch: null,
    kinds: ["trigger", "llm"],
    statuses: ["done", "running"],
  }),
);
results.push({
  name: "to-step",
  pass:
    isDynamicRecord(native) &&
    native.id === "s1" &&
    native.kind === "trigger" &&
    native.attempt === 2 &&
    native.sequence === 7 &&
    native.runId === null,
  nativeUsed: native !== undefined,
});
const bad = toStepNative({
  row: { step_id: "s1" },
  settings: null,
  sources: null,
  branch: null,
  kinds: ["trigger"],
  statuses: ["done"],
});
results.push({
  name: "to-step-invalid",
  pass: bad === undefined,
  nativeUsed: bad !== undefined,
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
  throw new Error(`${report.failed} to step case(s) differ. See ${join(outDir, "report.json")}`);
}
