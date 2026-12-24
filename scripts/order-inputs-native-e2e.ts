import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const { readOrderInputsNative } = nativeAdapter("database/thread-message-order").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "order-inputs-native-e2e");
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
  readOrderInputsNative([
    { messageId: "m1", turn: "t1", inputs: "a", keyed: 1 },
    { messageId: "m1", turn: "t1", inputs: "dup", keyed: 0 },
    { messageId: "m2", turn: null, inputs: "b", keyed: 0 },
  ]),
);
results.push({
  name: "order-inputs",
  pass:
    Array.isArray(native) &&
    native.length === 2 &&
    Array.isArray(native[0]) &&
    native[0][0] === "m1" &&
    isDynamicRecord(native[0][1]) &&
    native[0][1].keyed === true &&
    native[0][1].inputs === "a",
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
  throw new Error(`${report.failed} order inputs case(s) differ. See ${join(outDir, "report.json")}`);
}
