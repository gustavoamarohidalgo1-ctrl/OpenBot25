import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { longestSpacedValue } from "../src/backend/mcp-redaction";
import { nativeAdapter } from "../src/backend/native-request";
const { longestSpacedValueNative } = nativeAdapter("mcp-mask-holdback").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "mcp-mask-holdback-native-e2e");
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
  { name: "spaced-secret", native: () => longestSpacedValueNative(["plain", "two words here"]), expected: 14 },
  { name: "no-spaces", native: () => longestSpacedValueNative(["abc", "contraseña"]), expected: 0 },
  { name: "empty-list", native: () => longestSpacedValueNative([]), expected: 0 },
  { name: "wired-ascii", native: () => longestSpacedValue(["plain", "two words here"]), expected: 14 },
  ...["contraseña muy larga 😀", "contraseña\u00a0larga", "contraseña\ufefflarga"].flatMap((secret, index): Case[] => [
    { name: `spanish-${index}`, native: () => longestSpacedValueNative([secret]), expected: secret.length },
    { name: `wired-spanish-${index}`, native: () => longestSpacedValue([secret]), expected: secret.length },
  ]),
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
  throw new Error(`${report.failed} mcp-mask-holdback case(s) differ. See ${join(outDir, "report.json")}`);
}
