import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { checkAgentParameters, checkAgentSql, schemaChange } from "../src/backend/agent-data/agent-database-rules";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "agent-sql-rules-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-sql-rules-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

interface SqlCase {
  readonly name: string;
  readonly sql: string;
  readonly mode: "read" | "write";
}

const exactLengthSql = `SELECT 1 /*${"x".repeat(20000 - "SELECT 1 /*".length - 2)}*/`;

const digested = (value: unknown): unknown => {
  const text = JSON.stringify(value);
  return text.length > 500 ? createHash("sha256").update(text).digest("hex") : value;
};

const sqlCases: SqlCase[] = [
  { name: "select-read", sql: "SELECT id FROM t", mode: "read" },
  { name: "select-write-mode", sql: "SELECT id FROM t", mode: "write" },
  { name: "insert-read", sql: "INSERT INTO t VALUES (1)", mode: "read" },
  { name: "insert-write", sql: "INSERT INTO t VALUES (1)", mode: "write" },
  { name: "update-write", sql: "UPDATE t SET x = 1", mode: "write" },
  { name: "delete-write", sql: "DELETE FROM t", mode: "write" },
  { name: "replace-write", sql: "REPLACE INTO t VALUES (1)", mode: "write" },
  { name: "create-write", sql: "CREATE TABLE t (id INTEGER)", mode: "write" },
  { name: "create-read", sql: "CREATE TABLE t (id INTEGER)", mode: "read" },
  { name: "drop-read", sql: "DROP TABLE t", mode: "read" },
  { name: "alter-write", sql: "ALTER TABLE t ADD COLUMN x TEXT", mode: "write" },
  { name: "explain-read", sql: "EXPLAIN SELECT 1", mode: "read" },
  { name: "explain-plan-read", sql: "EXPLAIN QUERY PLAN SELECT 1", mode: "read" },
  { name: "values-read", sql: "VALUES (1), (2)", mode: "read" },
  { name: "pragma-refusal", sql: "PRAGMA user_version", mode: "read" },
  { name: "attach-refusal", sql: "ATTACH DATABASE 'x.db' AS x", mode: "write" },
  { name: "detach-refusal", sql: "DETACH DATABASE x", mode: "write" },
  { name: "vacuum-refusal", sql: "VACUUM", mode: "write" },
  { name: "begin-refusal", sql: "BEGIN", mode: "write" },
  { name: "rollback-refusal", sql: "ROLLBACK", mode: "write" },
  { name: "empty", sql: "", mode: "read" },
  { name: "whitespace-only", sql: "  \n\t ", mode: "write" },
  { name: "too-long", sql: "A".repeat(20001), mode: "read" },
  { name: "exact-length", sql: exactLengthSql, mode: "read" },
  { name: "trailing-statement", sql: "SELECT 1; SELECT 2", mode: "read" },
  { name: "trailing-semicolon", sql: "SELECT 1;", mode: "read" },
  { name: "double-semicolon", sql: "SELECT 1;;", mode: "read" },
  { name: "semicolon-in-string", sql: "SELECT ';'", mode: "read" },
  { name: "semicolon-in-line-comment", sql: "SELECT 1 -- ;\n", mode: "read" },
  { name: "semicolon-in-block-comment", sql: "SELECT 1 /* ; */", mode: "read" },
  { name: "unterminated-string", sql: "SELECT 'abc", mode: "read" },
  { name: "unterminated-comment", sql: "SELECT /* abc", mode: "read" },
  { name: "unterminated-bracket", sql: "SELECT [abc", mode: "read" },
  { name: "escaped-quote", sql: "SELECT 'it''s ; fine'", mode: "read" },
  { name: "blob-literal", sql: "SELECT x'00;FF'", mode: "read" },
  { name: "double-quoted-semicolon", sql: 'SELECT "a;b"', mode: "read" },
  { name: "backtick-semicolon", sql: "SELECT `a;b`", mode: "read" },
  { name: "bracket-semicolon", sql: "SELECT [a;b]", mode: "read" },
  {
    name: "trigger-write",
    sql: "CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET x = 1; SELECT 2; END;",
    mode: "write",
  },
  {
    name: "trigger-trailing",
    sql: "CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET x = 1; END; SELECT 1",
    mode: "write",
  },
  {
    name: "create-temp-trigger",
    sql: "CREATE TEMP TRIGGER trg AFTER INSERT ON t BEGIN SELECT 1; END;",
    mode: "write",
  },
  {
    name: "with-select",
    sql: "WITH cte AS (SELECT 1) SELECT * FROM cte",
    mode: "read",
  },
  {
    name: "with-insert-write",
    sql: "WITH cte AS (SELECT 1) INSERT INTO t SELECT * FROM cte",
    mode: "write",
  },
  {
    name: "with-insert-read",
    sql: "WITH cte AS (SELECT 1) INSERT INTO t SELECT * FROM cte",
    mode: "read",
  },
  {
    name: "with-no-target",
    sql: "WITH cte AS (SELECT 1) TABLE t",
    mode: "read",
  },
  { name: "unknown-read", sql: "GRANT SELECT", mode: "read" },
  { name: "unknown-write", sql: "GRANT SELECT", mode: "write" },
  { name: "depth-words-hidden", sql: "(SELECT 1)", mode: "read" },
  { name: "line-comment-first", sql: "-- hello\nSELECT 1", mode: "read" },
  { name: "block-comment-first", sql: "/* hello */ INSERT INTO t VALUES (1)", mode: "write" },
  { name: "word-prefix", sql: "selectivity", mode: "read" },
  { name: "placeholder-read", sql: "SELECT ?", mode: "read" },
  { name: "nonascii", sql: "SELECT 'café'", mode: "read" },
];

for (const entry of sqlCases) {
  const name = `sql:${entry.name}`;
  record(name, matchesRecord(name, digested(checkAgentSql(entry.sql, entry.mode))));
}

const schemaCases = [
  { name: "create", sql: "CREATE TABLE t (id INTEGER)", expected: "create" },
  { name: "create-temp", sql: "CREATE TEMP TABLE t (id INTEGER)", expected: "create" },
  { name: "drop", sql: "DROP TABLE t", expected: "drop" },
  { name: "alter", sql: "ALTER TABLE t ADD COLUMN x TEXT", expected: "alter" },
  { name: "select", sql: "SELECT 1", expected: null },
  { name: "explain-create", sql: "EXPLAIN CREATE TABLE t (id INTEGER)", expected: null },
  { name: "empty", sql: "", expected: null },
  { name: "comment-create", sql: "-- hi\nCREATE TABLE t (id INTEGER)", expected: "create" },
];

for (const entry of schemaCases) {
  record(`schema:${entry.name}`, schemaChange(entry.sql) === entry.expected);
}

interface ParamCase {
  readonly name: string;
  readonly sql: string;
  readonly value: unknown;
  readonly jsonValue: boolean;
}

const paramCases: ParamCase[] = [
  { name: "null-no-placeholders", sql: "SELECT 1", value: null, jsonValue: true },
  { name: "null-one-placeholder", sql: "SELECT ?", value: null, jsonValue: true },
  { name: "undefined-value", sql: "SELECT ?", value: undefined, jsonValue: false },
  { name: "correct-values", sql: "SELECT ?, ?, ?, ?", value: [1, "a", true, null], jsonValue: true },
  { name: "too-few", sql: "SELECT ?, ?", value: [1], jsonValue: true },
  { name: "too-many", sql: "SELECT ?", value: [1, 2], jsonValue: true },
  { name: "named-placeholder", sql: "SELECT :name", value: [], jsonValue: true },
  { name: "numbered-placeholder", sql: "SELECT ?1", value: [], jsonValue: true },
  { name: "placeholder-in-string", sql: "SELECT '?', ?", value: [7], jsonValue: true },
  { name: "placeholder-in-comment", sql: "SELECT 1 -- ?\nWHERE 1 = ?", value: [3], jsonValue: true },
  { name: "placeholder-in-blob", sql: "SELECT x'?', ?", value: [1], jsonValue: true },
  { name: "non-array-string", sql: "SELECT 1", value: "x", jsonValue: true },
  { name: "non-array-object", sql: "SELECT 1", value: {}, jsonValue: true },
  { name: "object-entry", sql: "SELECT ?", value: [{}], jsonValue: true },
  { name: "array-entry", sql: "SELECT ?", value: [[1]], jsonValue: true },
  { name: "nan-entry", sql: "SELECT ?", value: [Number.NaN], jsonValue: false },
  { name: "infinity-entry", sql: "SELECT ?", value: [Number.POSITIVE_INFINITY], jsonValue: false },
  { name: "undefined-entry", sql: "SELECT ?", value: [undefined], jsonValue: false },
  {
    name: "too-many-parameters",
    sql: "SELECT 1",
    value: Array.from({ length: 101 }, () => 1),
    jsonValue: true,
  },
  {
    name: "exact-parameters",
    sql: `SELECT ${Array.from({ length: 100 }, () => "?").join(",")}`,
    value: Array.from({ length: 100 }, (_, index) => index + 1),
    jsonValue: true,
  },
  {
    name: "bytes-too-large",
    sql: "SELECT ?",
    value: ["x".repeat(1000001)],
    jsonValue: true,
  },
  {
    name: "bytes-exact",
    sql: "SELECT ?",
    value: ["x".repeat(1000000)],
    jsonValue: true,
  },
  { name: "bool-conversion", sql: "SELECT ?, ?", value: [true, false], jsonValue: true },
  { name: "float-values", sql: "SELECT ?, ?", value: [1.5, -2], jsonValue: true },
  { name: "unterminated-passthrough", sql: "SELECT 'abc", value: [1], jsonValue: true },
  { name: "trailing-passthrough", sql: "SELECT ?; SELECT ?", value: [1, 2], jsonValue: true },
  { name: "numbered-then-plain", sql: "SELECT ?1, ?", value: [9], jsonValue: true },
];

for (const entry of paramCases) {
  const name = `params:${entry.name}`;
  if (!entry.jsonValue) {
    assert.throws(() => checkAgentParameters(entry.value, entry.sql), { message: "Native operation is unavailable." });
    record(name, true);
  } else record(name, matchesRecord(name, digested(checkAgentParameters(entry.value, entry.sql))));
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} agent sql rule case(s) differ. See ${join(outDir, "report.json")}`);
}
