import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";

const { fillForeignKeyNative } = harnessOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "fill-foreign-key-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): unknown {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  fillForeignKeyNative({
    selfParent: false,
    parentColumns: ["id"],
    parents: [{ id: 10 }, { id: 20 }, { id: 30 }],
    from: ["parent_id"],
    values: {},
    columns: [{ name: "parent_id", notNull: true }],
    row: 4,
    filled: [],
  }),
);
const assignments = isDynamicRecord(native) && Array.isArray(native.assignments) ? native.assignments : undefined;
results.push({
  name: "fill-foreign-key",
  pass:
    assignments?.length === 1 &&
    Array.isArray(assignments[0]) &&
    assignments[0][0] === "parent_id" &&
    assignments[0][1] === 20,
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
  throw new Error(`${report.failed} fill foreign key case(s) differ. See ${join(outDir, "report.json")}`);
}
