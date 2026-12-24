import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as channelHistoryOps } from "../src/backend/channel-history-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "task-messages-native-e2e");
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
  channelHistoryOps.taskMessagesNative({
    request: { id: "m2", sequence: 2 },
    origin: { id: "m1", sequence: 1 },
    sources: ["m1", "m2"],
    sourceMessages: [
      { id: "m2", sequence: 2 },
      { id: "m1", sequence: 1 },
    ],
  }),
);
const sourceMessages =
  isDynamicRecord(native) && Array.isArray(native.sourceMessages) ? native.sourceMessages : undefined;
results.push({
  name: "task-messages",
  pass:
    sourceMessages?.length === 2 &&
    isDynamicRecord(sourceMessages[0]) &&
    sourceMessages[0].id === "m1" &&
    isDynamicRecord(native) &&
    isDynamicRecord(native.request) &&
    native.request.id === "m2",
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
  throw new Error(`${report.failed} task messages case(s) differ. See ${join(outDir, "report.json")}`);
}
