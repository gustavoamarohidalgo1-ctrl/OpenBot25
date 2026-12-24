import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as channelHistoryOps } from "../src/backend/channel-history-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "in-conversation-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function message(id: string, sequence: number) {
  return { id, sequence, message: { text: id } };
}
const results: CaseResult[] = [];
const native = parseNative(
  channelHistoryOps.inConversationNative({
    candidates: [message("m2", 2), message("m1", 1), message("m0", 0), message("m3", 3)],
    reset: 0,
    flags: [
      { show: true, answeredTurn: null, turnOf: "turn-a" },
      { show: true, answeredTurn: "turn-a", turnOf: null },
      { show: true, answeredTurn: null, turnOf: null },
      { show: false, answeredTurn: null, turnOf: null },
    ],
    mentionedAnsweredTurns: [],
  }),
);
const list = Array.isArray(native) ? native : undefined;
const ids = list?.map((entry) => (isDynamicRecord(entry) ? entry.id : undefined)) ?? [];
results.push({
  name: "in-conversation",
  pass: ids.length === 1 && ids[0] === "m1",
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
  throw new Error(`${report.failed} in conversation case(s) differ. See ${join(outDir, "report.json")}`);
}
