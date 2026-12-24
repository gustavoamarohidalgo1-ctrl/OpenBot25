import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeInlineAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";

const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eightynine-native-e2e");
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
  "handoff-counts",
  turnLifecycleOps.handoffCountsNative({
    turns: [
      {
        turnId: "t1",
        threadMatches: true,
        clientMatches: true,
        isCompactionTurn: false,
        toolsSinceSize: 10,
        handoffCompactions: 0,
      },
      {
        turnId: "t2",
        threadMatches: false,
        clientMatches: true,
        isCompactionTurn: false,
        toolsSinceSize: 0,
        handoffCompactions: 2,
      },
    ],
    progressThreshold: 5,
    compactionLimit: 3,
  }),
  {
    actions: [{ turnId: "t1", newCount: 1, stopLoop: false }, null],
  },
);

push(
  results,
  "unchanged-wake-cli",
  providerRuntimeOps.unchangedWakeDecisionNative({
    savedFound: true,
    savedIncomplete: false,
    bundledMatches: true,
    installedChosenMatches: true,
    preferInstalledMatches: true,
    cliSame: true,
    fileVersion: "1.0",
    savedFileVersion: "1.0",
  }),
  { useSaved: true },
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
  throw new Error(`${report.failed} misc sweep eightynine case(s) differ. See ${join(outDir, "report.json")}`);
}
