import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { processGroupEnabledNative, shouldTrackGroupNative } = nativeAdapter("provider-process-group").api;


const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-process-group-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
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
  { name: "enabled-darwin", run: () => processGroupEnabledNative("darwin"), expected: true },
  { name: "enabled-win32", run: () => processGroupEnabledNative("win32"), expected: false },
  { name: "track-both", run: () => shouldTrackGroupNative(true, true), expected: true },
  { name: "track-no-pid", run: () => shouldTrackGroupNative(true, false), expected: false },
  { name: "track-disabled", run: () => shouldTrackGroupNative(false, true), expected: false },
];

const results: CaseResult[] = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: matches(actual, expected), nativeUsed: actual !== undefined };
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
  throw new Error(`${report.failed} provider-process-group case(s) differ. See ${join(outDir, "report.json")}`);
}
