import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftytwo-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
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
  "apply-subagents-track-only",
  turnLifecycleOps.applySubagentsDecisionNative({
    messageFound: false,
    runningHasTurn: false,
    storedPresent: false,
    noRunningForAgentThread: true,
    unreadCandidates: [],
    statesEqual: false,
  }),
  { action: "trackOnly", unreadKeys: [], statesEqual: false },
);
push(
  results,
  "apply-subagents-proceed",
  turnLifecycleOps.applySubagentsDecisionNative({
    messageFound: true,
    runningHasTurn: true,
    storedPresent: false,
    noRunningForAgentThread: true,
    unreadCandidates: [
      { subagentId: "s1", background: true, status: "completed", previousRunning: true },
      { subagentId: "s2", background: false, status: "completed", previousRunning: true },
    ],
    statesEqual: true,
  }),
  { action: "proceed", unreadKeys: ["s1"], statesEqual: true },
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
  throw new Error(`${report.failed} misc sweep fiftytwo case(s) differ. See ${join(outDir, "report.json")}`);
}
