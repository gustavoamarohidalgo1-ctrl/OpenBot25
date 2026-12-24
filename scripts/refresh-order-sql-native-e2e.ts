import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { refreshOrderSqlNative } = nativeAdapter("database/thread-message-order").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "refresh-order-sql-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native = refreshOrderSqlNative("AND deleted = 0");
results.push({
  name: "refresh-order-sql",
  pass:
    native !== undefined &&
    native.includes("WITH ranked AS") &&
    native.includes("AND deleted = 0") &&
    native.includes("UPDATE projection_thread_messages"),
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
  throw new Error(`${report.failed} refresh order sql case(s) differ. See ${join(outDir, "report.json")}`);
}
