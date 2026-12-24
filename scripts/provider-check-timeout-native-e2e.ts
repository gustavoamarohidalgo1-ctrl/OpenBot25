import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { providerCheckTimeoutMs, setDiskRestoreProbe } from "../src/backend/disk-restore";
import { nativeAdapter } from "../src/backend/native-request";

const { providerCheckTimeoutNative } = nativeAdapter("provider-check-timeout").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-check-timeout-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
  readonly expected: number;
  readonly actual: number;
}

interface Case {
  readonly name: string;
  readonly restoring: boolean;
  readonly timeoutMs: number;
}

const cases: Case[] = [
  { name: "idle-zero", restoring: false, timeoutMs: 0 },
  { name: "idle-small", restoring: false, timeoutMs: 1000 },
  { name: "cli-version", restoring: false, timeoutMs: 10000 },
  { name: "idle-large", restoring: false, timeoutMs: 300000 },
  { name: "restoring-zero", restoring: true, timeoutMs: 0 },
  { name: "restoring-small", restoring: true, timeoutMs: 1000 },
  { name: "restoring-cli-version", restoring: true, timeoutMs: 10000 },
  { name: "restoring-exact", restoring: true, timeoutMs: 120000 },
  { name: "restoring-large", restoring: true, timeoutMs: 300000 },
  { name: "cli-version-after-restore", restoring: false, timeoutMs: 10000 },
];
const results: CaseResult[] = [];
try {
  for (const entry of cases) {
    setDiskRestoreProbe(() => entry.restoring);
    const expected = entry.restoring ? Math.max(entry.timeoutMs, 120000) : entry.timeoutMs;
    const native = providerCheckTimeoutNative(entry.restoring, entry.timeoutMs);
    const actual = providerCheckTimeoutMs(entry.timeoutMs);
    results.push({
      name: entry.name,
      pass: native === expected && actual === expected,
      nativeUsed: native !== undefined,
      expected,
      actual,
    });
  }
} finally {
  setDiskRestoreProbe(() => false);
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
  throw new Error(`${report.failed} provider check timeout case(s) differ. See ${join(outDir, "report.json")}`);
}
