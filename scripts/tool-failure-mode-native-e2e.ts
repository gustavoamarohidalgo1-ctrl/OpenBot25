import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { toolFailureModeNative } = nativeAdapter("agent/tool-failure-mode").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "tool-failure-mode-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly native: () => unknown;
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
  { name: "failed-shell", native: () => toolFailureModeNative("failed", true), expected: "shell" },
  { name: "failed-reported", native: () => toolFailureModeNative("failed", false), expected: "reported" },
  { name: "not-failed", native: () => toolFailureModeNative("completed", true), expected: "none" },
  { name: "no-status", native: () => toolFailureModeNative(null, false), expected: "none" },
  { name: "spanish-status", native: () => toolFailureModeNative("falló 😀", true), expected: "none" },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  results.push({ name: entry.name, pass: matches(native, entry.expected), nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} tool-failure-mode-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
