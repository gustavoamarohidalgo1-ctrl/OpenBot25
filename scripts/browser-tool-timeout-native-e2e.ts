import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserToolTimeout } from "../src/backend/browser-tool-actions";
import { nativeAdapter } from "../src/backend/native-request";

const browserToolTimeoutNative = nativeAdapter("browser-tool-timeout").required.browserToolTimeoutNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-tool-timeout-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly timeoutMs: number | undefined;
  readonly expected: number;
}

const cases: Case[] = [
  { name: "undefined", timeoutMs: undefined, expected: 10_000 },
  { name: "zero", timeoutMs: 0, expected: 1 },
  { name: "one", timeoutMs: 1, expected: 1 },
  { name: "small", timeoutMs: 500, expected: 500 },
  { name: "negative", timeoutMs: -5, expected: 1 },
  { name: "default", timeoutMs: 10000, expected: 10_000 },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = browserToolTimeoutNative(entry.timeoutMs ?? null);
  const wired = browserToolTimeout(entry.timeoutMs);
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
  throw new Error(`${report.failed} browser tool timeout case(s) differ. See ${join(outDir, "report.json")}`);
}
