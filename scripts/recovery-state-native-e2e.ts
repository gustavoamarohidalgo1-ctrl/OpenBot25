import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as conversationWriterKeysOps } from "../src/backend/database/conversation-writer-keys-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "recovery-state-native-e2e");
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
  conversationWriterKeysOps.conversationRecoveryStateNative({
    rows: [
      { turn_id: "t1", provider_session_id: "s1" },
      { turn_id: "t2", provider_session_id: null },
    ],
    activeTurnId: "t3",
    activeSessionId: "s3",
  }),
);
const sessions =
  isDynamicRecord(native) && isDynamicRecord(native.turnProviderSessionIds) ? native.turnProviderSessionIds : undefined;
results.push({
  name: "recovery-state",
  pass: sessions?.t1 === "s1" && sessions?.t2 === null && sessions?.t3 === "s3",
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
  throw new Error(`${report.failed} recovery state case(s) differ. See ${join(outDir, "report.json")}`);
}
