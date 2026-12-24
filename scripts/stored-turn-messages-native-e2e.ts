import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as providerHistoryStoreOps } from "../src/backend/database/provider-history-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "stored-turn-messages-native-e2e");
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
  providerHistoryStoreOps.readStoredTurnMessagesNative({
    turnId: "turn-1",
    identityIds: ["turn-1:narration:abc"],
    importedIds: ["m1"],
    decoded: [
      { id: "m1", text: "first" },
      { id: "m1", text: "second" },
    ],
  }),
);
const messages = isDynamicRecord(native) && Array.isArray(native.messages) ? native.messages : undefined;
results.push({
  name: "stored-turn-messages",
  pass:
    messages?.length === 1 &&
    isDynamicRecord(messages[0]) &&
    messages[0].text === "second" &&
    isDynamicRecord(native) &&
    Array.isArray(native.ids) &&
    native.ids.includes("turn-1:assistant"),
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
  throw new Error(`${report.failed} stored turn messages case(s) differ. See ${join(outDir, "report.json")}`);
}
