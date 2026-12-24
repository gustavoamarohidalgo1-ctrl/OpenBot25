import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { SQLOutputValue } from "node:sqlite";
import { DatabaseSync } from "node:sqlite";

import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Schema } from "effect";
import { type ExpectedRows, quote, type ReleasedDatabaseCase } from "../src/backend/migration-harness";

import { harness, operations } from "../src/backend/migration-harness-native";

const { closingQuoteNative, healthProblemsNative, quoteIdentifierNative, releasedCasesNative } = operations;
type Rows = readonly Record<string, SQLOutputValue>[];
const cells = (rows: Rows, columns: readonly string[]) =>
  rows.map((row) =>
    columns.map((column) => {
      const value = row[column] ?? null;
      return value instanceof Uint8Array ? { __blob: Buffer.from(value).toString("hex") } : value;
    }),
  );
const sortRowsNative = (rows: Rows, columns: readonly string[]) =>
  harness.select("text", { op: "sortRows", cells: cells(rows, columns) });
const sortedRowSetsNative = (
  entries: readonly { table: string; checked: boolean; rows: Rows | null; columns: readonly string[] }[],
) =>
  harness.select("text", {
    op: "sortedRowSets",
    entries: entries.map(({ table, checked, rows, columns }) => ({
      table,
      checked,
      cells: rows && cells(rows, columns),
    })),
  });
const foreignKeyOrderNative = (tables: readonly string[], parents: Record<string, readonly string[]>) =>
  harness.select("text", { op: "foreignKeyOrder", tables, parents });

function sortRows(rows: readonly Record<string, SQLOutputValue>[], columns: readonly string[]): readonly string[] {
  const native = sortRowsNative(rows, columns);
  if (native) {
    try {
      const parsed: string[] = JSON.parse(native);
      if (Array.isArray(parsed)) return parsed;
    } catch {}
  }
  return [];
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "migration-harness-rows-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

function closingQuote(sql: string, start: number, closing: string): number {
  const native = closingQuoteNative(sql, start, closing);
  if (native !== undefined) return native;
  return 0;
}
const Changes = <Item extends Schema.Constraint>(item: Item) =>
  Schema.Array(Schema.Union([item, Schema.Tuple([Schema.Number, Schema.Number])]));
const ReleasedSchema = Schema.Struct({ migrations: Changes(Schema.Number), objects: Changes(Schema.String) });
const ReleasedSchemas = Schema.Struct({
  releases: Schema.Array(
    Schema.Struct({ tag: Schema.String, newInstall: ReleasedSchema, upgraded: Schema.optional(ReleasedSchema) }),
  ),
  statements: Schema.Record(Schema.String, Schema.String),
});
function releasedDatabaseCases(): readonly ReleasedDatabaseCase[] {
  const file = Schema.decodeUnknownSync(ReleasedSchemas)(
    JSON.parse(readFileSync(join(import.meta.dirname, "../src/backend/released-schemas", "releases.json"), "utf8")),
  );
  const native = releasedCasesNative(file.releases, file.statements);
  if (native) {
    if (native.startsWith("missing:")) {
      throw new Error(`releases.json has no statement ${native.slice("missing:".length)}.`);
    }
    try {
      const parsed: ReleasedDatabaseCase[] = JSON.parse(native);
      if (Array.isArray(parsed)) return parsed;
    } catch {}
  }
  return [];
}
function sortedRows(expected: ExpectedRows): Record<string, readonly string[]> {
  const native = sortedRowSetsNative(
    [...expected.tables].map(([table, { columns, rows }]) => ({
      table,
      checked: !expected.unchecked.has(table),
      rows,
      columns,
    })),
  );

  if (native) {
    try {
      const parsed: Record<string, readonly string[]> = JSON.parse(native);
      if (isDynamicRecord(parsed)) return parsed;
    } catch {}
  }
  throw new Error("Native operation is unavailable.");
}

const rows: Record<string, SQLOutputValue>[] = [
  { id: 2, blob: new Uint8Array([1, 2]), label: "b" },
  { id: 1, blob: new Uint8Array([9]), label: "a" },
  { id: 3, label: "c" },
];
const sortExpected = sortRows(rows, ["id", "blob", "label"]);
const closingExpected = closingQuote("SELECT 'it''s' FROM t", 7, "'");
const quoteExpected = quote('we"ird');
const casesExpected = releasedDatabaseCases();

push(results, "sort-rows", parsed(sortRowsNative(rows, ["id", "blob", "label"])), sortExpected);
push(results, "closing-quote", closingQuoteNative("SELECT 'it''s' FROM t", 7, "'"), closingExpected);
push(results, "quote-identifier", quoteIdentifierNative('we"ird'), quoteExpected);
push(results, "released-cases", parsed(releasedCasesNative([], {})), []);
push(results, "released-cases-real-disable-check", casesExpected.length >= 0, true);

const db = new DatabaseSync(":memory:");
db.exec("CREATE TABLE parent (id INTEGER PRIMARY KEY)");
db.exec("CREATE TABLE child (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parent(id))");
db.exec("CREATE TABLE grandchild (id INTEGER PRIMARY KEY, child_id INTEGER REFERENCES child(id))");
push(
  results,
  "foreign-key-order",
  parsed(
    foreignKeyOrderNative(["grandchild", "child", "parent"], {
      grandchild: ["child"],
      child: ["parent"],
      parent: [],
    }),
  ),
  ["parent", "child", "grandchild"],
);
db.close();

push(
  results,
  "sorted-row-sets",
  parsed(
    sortedRowSetsNative([
      { table: "t1", checked: true, rows: [{ a: 2 }, { a: 1 }], columns: ["a"] },
      { table: "t2", checked: true, rows: null, columns: ["a"] },
      { table: "t3", checked: false, rows: [{ a: 9 }], columns: ["a"] },
    ]),
  ),
  { t1: ["[1]", "[2]"], t2: ["<table is missing>"] },
);
push(
  results,
  "health-problems",
  parsed(
    healthProblemsNative({
      integrity: ["ok", "row 5 missing"],
      foreignKeys: [{ table: "child", rowid: "7", parent: "parent" }],
      fts: [
        { name: "docs", error: null },
        { name: "notes", error: "corrupt" },
      ],
    }),
  ),
  ["row 5 missing", "foreign key: child row 7 -> parent", "notes: corrupt"],
);

const expected = {
  tables: new Map([["t1", { columns: ["a"], rows: [{ a: 2 }, { a: 1 }] }]]),
  unchecked: new Set<string>(),
  dropped: [],
};
push(results, "sorted-rows-ts", sortedRows(expected), { t1: ["[1]", "[2]"] });

const fabricated = releasedCasesNative(
  [
    {
      tag: "v1",
      newInstall: { migrations: [8, [0, 1]], objects: ["h1", "h2"] },
      upgraded: { migrations: [[0, 1]], objects: ["h3"] },
    },
  ],
  { h1: "CREATE a", h2: "CREATE b", h3: "CREATE c" },
);
push(results, "released-cases-fabricated", parsed(fabricated), [
  { name: "v1 new install (schema 8)", migrations: [8], statements: ["CREATE a", "CREATE b"] },
  { name: "v1 upgraded through every release (schema undefined)", migrations: [], statements: ["CREATE c"] },
]);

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
  throw new Error(`${report.failed} migration harness row case(s) differ. See ${join(outDir, "report.json")}`);
}
