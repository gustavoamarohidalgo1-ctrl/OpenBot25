import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { decodeDirectMessageNative } = nativeInlineAdapter("team-chat-store", "openbot_native_team_chat_store_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "decode-direct-message-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const good = decodeDirectMessageNative({
  id: "m1",
  threadId: "t1",
  senderMemberId: "u1",
  recipientMemberId: "u2",
  text: "hi",
  createdAt: "2026-01-01T00:00:00.000Z",
  sequence: 3,
});
results.push({
  name: "decode-good",
  pass: good?.id === "m1" && good?.sequence === 3,
  nativeUsed: good !== undefined,
});
const bad = decodeDirectMessageNative({ id: "m1" });
results.push({
  name: "decode-bad",
  pass: bad === undefined,
  nativeUsed: bad !== undefined,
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
  throw new Error(`${report.failed} decode direct message case(s) differ. See ${join(outDir, "report.json")}`);
}
