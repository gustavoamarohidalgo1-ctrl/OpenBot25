import { attemptNative, nativeLibrary } from "../src/backend/native-request";
import { isString } from "@openbot/contracts/runtime-values";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const callNative = nativeLibrary("tokenize-sql");
const stringValue = (request: unknown): string | undefined => callNative.select("text", request);
function tokenizeSqlNative(sql: string): string[] | undefined { const text = stringValue({ op: "tokenize", sql }); if (text === undefined)
    return undefined; return attemptNative(() => { const parsed = JSON.parse(text); return Array.isArray(parsed) && parsed.every((entry) => isString(entry)) ? parsed : undefined; }); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "tokenize-sql-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; sql: string; expected: string[] }[] = [
  {
    name: "basic",
    sql: "SELECT id FROM t WHERE x <= 10",
    expected: ["SELECT", "ID", "FROM", "T", "WHERE", "X", "<=", "10"],
  },
  { name: "quoted-name", sql: 'select "user name" from t', expected: ["SELECT", "USER NAME", "FROM", "T"] },
  { name: "bracket-name", sql: "select [my col] from t", expected: ["SELECT", "MY COL", "FROM", "T"] },
  { name: "string-literal", sql: "select 'it''s', 3.14", expected: ["SELECT", "'it''s'", ",", "3.14"] },
  { name: "line-comment", sql: "select a -- trailing\nfrom t", expected: ["SELECT", "A", "FROM", "T"] },
  { name: "block-comment", sql: "select /* mid */ a", expected: ["SELECT", "A"] },
  { name: "drop-if-not-exists", sql: "DROP TABLE IF NOT EXISTS t", expected: ["DROP", "TABLE", "T"] },
  { name: "unterminated", sql: "select 'abc", expected: ["SELECT", "'abc"] },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = tokenizeSqlNative(entry.sql);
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
  throw new Error(`${report.failed} tokenize sql case(s) differ. See ${join(outDir, "report.json")}`);
}
