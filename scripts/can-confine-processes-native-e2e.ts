import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { canConfineProcesses } from "../src/backend/process-confinement";
import { nativeAdapter } from "../src/backend/native-request";
const { canConfineProcessesNative } = nativeAdapter("can-confine-processes").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "can-confine-processes-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly platform: NodeJS.Platform;
  readonly expected: boolean;
}

const cases: Case[] = [
  { name: "darwin", platform: "darwin", expected: true },
  { name: "linux", platform: "linux", expected: false },
  { name: "win32", platform: "win32", expected: false },
  { name: "freebsd", platform: "freebsd", expected: false },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = canConfineProcessesNative(entry.platform);
  const wired = canConfineProcesses(entry.platform);
  const pass = wired === entry.expected && native === entry.expected;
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
  throw new Error(`${report.failed} can confine processes case(s) differ. See ${join(outDir, "report.json")}`);
}
