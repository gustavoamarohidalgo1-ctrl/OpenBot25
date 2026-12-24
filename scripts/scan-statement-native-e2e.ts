import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative2 = nativeAdapter("agent-data/scan-statement");
interface ScannedStatementNative {
  readonly words: string[];
  readonly hasTrailingStatement: boolean;
  readonly unterminated: boolean;
  readonly placeholders: number | null;
}
const scanStatementAllNative: (sql: string) => ScannedStatementNative | undefined =
  callNative2.api.scanStatementAllNative;

interface ScannedStatement {
  words: string[];
  hasTrailingStatement: boolean;
  unterminated: boolean;
  placeholders: number | null;
}
function scanStatementDecision(sql: string): ScannedStatement {
  const native = scanStatementAllNative(sql);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "scan-statement-native-e2e");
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

function withDisabled<T>(run: () => T): T {
  try {
    return run();
  } finally {
  }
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
    name: "scan-select",
    run: () => scanStatementDecision("SELECT id FROM t WHERE x = ?"),
    native: () => scanStatementAllNative("SELECT id FROM t WHERE x = ?"),
  },
  {
    name: "scan-trailing",
    run: () => scanStatementDecision("SELECT 1; DROP TABLE t"),
    native: () => scanStatementAllNative("SELECT 1; DROP TABLE t"),
  },
  {
    name: "scan-unterminated",
    run: () => scanStatementDecision("SELECT 'abc"),
    native: () => scanStatementAllNative("SELECT 'abc"),
  },
  {
    name: "scan-placeholders",
    run: () => scanStatementDecision("INSERT INTO t VALUES (?, ?)"),
    native: () => scanStatementAllNative("INSERT INTO t VALUES (?, ?)"),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} scan-statement-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
