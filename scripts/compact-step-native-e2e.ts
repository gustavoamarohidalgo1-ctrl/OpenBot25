import { nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";

const callNative = nativeLibrary("thread-event-compaction-run");
const stringValue = (request: unknown): string | undefined => callNative.select("text", request);
function compactStepNative(result: unknown, batch: unknown): string | undefined { const value = stringValue({ op: "compactStep", result, batch }); return value === "" ? undefined : value; }

const outDir = join(import.meta.dir, "..", ".openbot-build", "compact-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native = compactStepNative(
  {
    threads: 1,
    events: 10,
    rewritten: 2,
    deleted: 1,
    bytesBefore: 100,
    bytesAfter: 90,
    batches: 1,
    failedThreads: { t1: 1 },
  },
  {
    done: false,
    events: 5,
    rewritten: 1,
    deleted: 0,
    bytesBefore: 50,
    bytesAfter: 40,
    completedThread: true,
    failedThread: "t1",
  },
);
const parsed = native === undefined ? undefined : JSON.parse(native);
const record = isDynamicRecord(parsed) ? parsed : undefined;
results.push({
  name: "compact-step",
  pass: record?.threads === 2 && record?.events === 15 && record?.batches === 2,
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
  throw new Error(`${report.failed} compact step case(s) differ. See ${join(outDir, "report.json")}`);
}
