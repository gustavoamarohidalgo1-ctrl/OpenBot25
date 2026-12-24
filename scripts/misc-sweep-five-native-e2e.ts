import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { prepareWorkflowSchedulesNative } from "../src/backend/routine-schedule-native";
import { nativeInlineAdapter } from "../src/backend/native-request";
const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-five-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];


push(
  results,
  "prepare-schedules",
  parsed(
    prepareWorkflowSchedulesNative({ nodes: [{ id: "n1", schedule: { kind: "daily" } }, { id: "n2" }] }, true, [
      { index: 0, schedule: { kind: "daily", time: "09:00" } },
    ]),
  ),
  { nodes: [{ id: "n1", schedule: { kind: "daily", time: "09:00" } }, { id: "n2" }] },
);
push(results, "prepare-schedules-none", parsed(prepareWorkflowSchedulesNative({ nodes: [{ id: "n2" }] }, false, [])), {
  nodes: [{ id: "n2" }],
});

push(results, "grok-layers-ok", grokClientOps.grokConfigLayersNative([{ a: 1 }, { b: 2 }], true), [{ a: 1 }, { b: 2 }]);
push(results, "grok-layers-bad", grokClientOps.grokConfigLayersNative([{ a: 1 }, "raw"], false), null);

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
  throw new Error(`${report.failed} misc sweep five case(s) differ. See ${join(outDir, "report.json")}`);
}
