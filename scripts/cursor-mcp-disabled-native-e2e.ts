import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { keptDisabledNamesNative } = nativeAdapter("cursor-mcp-disabled").api;

function keptDisabledNames(disabled: readonly string[], names: readonly string[]): string[] {
  return keptDisabledNamesNative(disabled, names) ?? disabled.filter((name) => !names.includes(name));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "cursor-mcp-disabled-native-e2e");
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
  process.env.OPENBOT_CURSOR_MCP_DISABLED_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_CURSOR_MCP_DISABLED_DISABLED;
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
    name: "keeps-others",
    run: () => keptDisabledNames(["a", "b", "c"], ["b"]),
    native: () => keptDisabledNamesNative(["a", "b", "c"], ["b"]),
  },
  {
    name: "keeps-none",
    run: () => keptDisabledNames([], ["b"]),
    native: () => keptDisabledNamesNative([], ["b"]),
  },
  {
    name: "keeps-all",
    run: () => keptDisabledNames(["a"], []),
    native: () => keptDisabledNamesNative(["a"], []),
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
  throw new Error(`${report.failed} cursor-mcp-disabled-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
