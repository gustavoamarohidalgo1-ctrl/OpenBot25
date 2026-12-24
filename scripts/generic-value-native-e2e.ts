import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";

const { genericValueNative } = harnessOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "generic-value-native-e2e");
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
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const intValue = parseNative(
  genericValueNative({ name: "id", type: "INTEGER", row: 2, enumShift: 0, constraint: null }),
);
check(
  "int-value",
  typeof intValue === "object" && intValue !== null && "value" in intValue && intValue.value === 3,
  intValue,
);
const enumValue = parseNative(
  genericValueNative({
    name: "status",
    type: "TEXT",
    row: 1,
    enumShift: 1,
    constraint: { enumValues: ["a", "b", "c"] },
  }),
);
check(
  "enum-value",
  typeof enumValue === "object" && enumValue !== null && "value" in enumValue && enumValue.value === "c",
  enumValue,
);
const blobValue = parseNative(
  genericValueNative({ name: "data", type: "BLOB", row: 5, enumShift: 0, constraint: null }),
);
check(
  "blob-value",
  typeof blobValue === "object" && blobValue !== null && "bytes" in blobValue && Array.isArray(blobValue.bytes),
  blobValue,
);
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
  throw new Error(`${report.failed} generic value case(s) differ. See ${join(outDir, "report.json")}`);
}
