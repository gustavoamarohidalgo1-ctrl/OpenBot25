import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("tokenize-sql");
function withoutIfNotExistsNative(tokens: readonly string[]): string[] | undefined {
  const text = callNative.select("text", { op: "withoutIfNotExists", tokens: [...tokens] });
  if (text === undefined) return undefined;
  try {
    const parsed = JSON.parse(text);
    return Array.isArray(parsed) && parsed.every((entry) => isString(entry)) ? parsed : undefined;
  } catch {
    return undefined;
  }
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "tokenize-sql-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; tokens: string[]; expected: string[] }[] = [
  {
    name: "drop-if-not-exists",
    tokens: ["DROP", "TABLE", "IF", "NOT", "EXISTS", "T"],
    expected: ["DROP", "TABLE", "T"],
  },
  { name: "plain", tokens: ["SELECT", "A"], expected: ["SELECT", "A"] },
  { name: "partial", tokens: ["IF", "NOT", "T"], expected: ["IF", "NOT", "T"] },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = withoutIfNotExistsNative(entry.tokens);
  results.push({
    name: entry.name,
    pass: JSON.stringify(native) === JSON.stringify(entry.expected),
    nativeUsed: native !== undefined,
  });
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
  throw new Error(`${report.failed} tokenize sql 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
