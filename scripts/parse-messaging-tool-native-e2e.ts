import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { Schema } from "effect";
import { nativeInlineAdapter } from "../src/backend/native-request";

const messagingToolsOps = nativeInlineAdapter("messaging/messaging-tools","openbot_native_messaging_tools_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "parse-messaging-tool-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): Schema.Json | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  messagingToolsOps.parseMessagingToolNative({
    tool: "messaging_remember",
    error: null,
    data: { text: "likes tea", memoryId: null },
    historyDefault: 20,
    filter: null,
  }),
);
results.push({
  name: "parse-remember",
  pass: isDynamicRecord(native) && native.tool === "messaging_remember" && native.text === "likes tea",
  nativeUsed: native !== undefined,
});
const history = parseNative(
  messagingToolsOps.parseMessagingToolNative({
    tool: "messaging_history",
    error: null,
    data: { scope: null, limit: null },
    historyDefault: 20,
    filter: { query: "tea" },
  }),
);
results.push({
  name: "parse-history",
  pass:
    isDynamicRecord(history) && history.scope === "channel" && history.limit === 20 && isDynamicRecord(history.filter),
  nativeUsed: history !== undefined,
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
  throw new Error(`${report.failed} parse messaging tool case(s) differ. See ${join(outDir, "report.json")}`);
}
