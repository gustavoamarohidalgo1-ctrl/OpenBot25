import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { supersedeStreamedNative } from "../src/backend/database/conversation-writer-keys-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "supersede-streamed-native-e2e");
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
const present = parseNative(supersedeStreamedNative({ previousSequence: 42, previousCommandId: "cmd-1" }));
results.push({
  name: "supersede-present",
  pass:
    isDynamicRecord(present) && present.action === "delete" && present.sequence === 42 && present.commandId === "cmd-1",
  nativeUsed: present !== undefined,
});
const absent = parseNative(supersedeStreamedNative({ previousSequence: null, previousCommandId: null }));
results.push({
  name: "supersede-absent",
  pass: isDynamicRecord(absent) && absent.action === "noop",
  nativeUsed: absent !== undefined,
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
  throw new Error(`${report.failed} supersede streamed case(s) differ. See ${join(outDir, "report.json")}`);
}
