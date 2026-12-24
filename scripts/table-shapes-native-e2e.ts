import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";

const { readTableShapesNative } = harnessOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "table-shapes-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  readTableShapesNative([
    {
      name: "notes",
      columns: [{ name: "id", type: "INTEGER", notnull: 0, dflt_value: null, pk: 1 }],
      indexes: [
        {
          name: "idx_b",
          unique: 0,
          origin: "c",
          partial: 0,
          xinfo: [{ name: "body", desc: 1, key: 0 }],
        },
        {
          name: "idx_a",
          unique: 1,
          origin: "c",
          partial: 0,
          xinfo: [{ name: "id", desc: 0, key: 1 }],
        },
      ],
      foreignKeys: [{ table: "parents", from: "pid", to: "id", on_update: "NO ACTION", on_delete: "CASCADE" }],
    },
  ]),
);
const notes = isDynamicRecord(native) && isDynamicRecord(native.notes) ? native.notes : undefined;
const indexes = Array.isArray(notes?.indexes) ? notes.indexes : undefined;
const firstIndex = isDynamicRecord(indexes?.[0]) ? indexes[0] : undefined;
results.push({
  name: "table-shapes",
  pass:
    firstIndex?.name === "idx_a" &&
    isDynamicRecord(notes?.columns) === false &&
    Array.isArray(notes?.columns) &&
    Array.isArray(notes?.foreignKeys) &&
    notes.foreignKeys.length === 1 &&
    isDynamicRecord(notes.foreignKeys[0]) &&
    notes.foreignKeys[0].onDelete === "CASCADE",
  nativeUsed: native !== undefined,
});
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
  throw new Error(`${report.failed} table shapes case(s) differ. See ${join(outDir, "report.json")}`);
}
