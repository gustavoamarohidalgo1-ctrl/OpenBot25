import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";

const { readColumnConstraintsNative } = harnessOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "migration-harness-native-e2e");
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
  readColumnConstraintsNative(
    "CREATE TABLE t (status TEXT CHECK (status IN ('a', 'b''c', 3)), code TEXT CHECK (length(code) = 4), name TEXT CHECK (length(name) <= 20), data TEXT CHECK (json_valid(data)))",
  ),
);
const status = isDynamicRecord(native) && isDynamicRecord(native.status) ? native.status : undefined;
const code = isDynamicRecord(native) && isDynamicRecord(native.code) ? native.code : undefined;
const name = isDynamicRecord(native) && isDynamicRecord(native.name) ? native.name : undefined;
const data = isDynamicRecord(native) && isDynamicRecord(native.data) ? native.data : undefined;
results.push({
  name: "column-constraints",
  pass:
    Array.isArray(status?.enumValues) &&
    status.enumValues.join("|") === "a|b'c|3" &&
    code?.exactLength === 4 &&
    name?.maxLength === 20 &&
    data?.json === true,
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
  throw new Error(`${report.failed} migration harness case(s) differ. See ${join(outDir, "report.json")}`);
}
