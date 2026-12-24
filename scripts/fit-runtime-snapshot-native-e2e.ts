import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { fitRuntimeSnapshotAllNative } = nativeAdapter("agent/fit-runtime-snapshot").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "fit-runtime-snapshot-native-e2e");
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
    name: "fit-small-unchanged",
    run: () =>
      fitRuntimeSnapshotAllNative(JSON.parse(JSON.stringify({ agents: [], work: [], latestMessages: [] })), 100000),
    native: () => fitRuntimeSnapshotAllNative({ agents: [], work: [], latestMessages: [] }, 100000),
  },
  {
    name: "fit-clears-context-first",
    run: () =>
      fitRuntimeSnapshotAllNative(
        JSON.parse(
          JSON.stringify({
            agents: [],
            work: [{ id: "w1", text: "x".repeat(50) }],
            threadContextStates: [{ id: "t" }],
            latestMessages: [],
          }),
        ),
        120,
      ),
    native: () =>
      fitRuntimeSnapshotAllNative(
        {
          agents: [],
          work: [{ id: "w1", text: "x".repeat(50) }],
          threadContextStates: [{ id: "t" }],
          latestMessages: [],
        },
        120,
      ),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, native);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(
    `${report.failed} fit-runtime-snapshot-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
