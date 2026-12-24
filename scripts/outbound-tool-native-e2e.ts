import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { Schema } from "effect";
import { nativeInlineAdapter } from "../src/backend/native-request";

const messagingToolsOps = nativeInlineAdapter("messaging/messaging-tools","openbot_native_messaging_tools_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "outbound-tool-native-e2e");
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
  messagingToolsOps.parseMessagingOutboundToolNative({
    tool: "messaging_post",
    error: null,
    data: { connection: "c1", place: "p1", text: "hi" },
    historyDefault: 20,
    filter: null,
  }),
);
results.push({
  name: "outbound-post",
  pass:
    isDynamicRecord(native) &&
    native.tool === "messaging_post" &&
    native.connection === "c1" &&
    native.replyTo === null &&
    Array.isArray(native.files) &&
    native.files.length === 0,
  nativeUsed: native !== undefined,
});
const unknown = parseNative(
  messagingToolsOps.parseMessagingOutboundToolNative({
    tool: "messaging_nope",
    error: null,
    data: null,
    historyDefault: 20,
    filter: null,
  }),
);
results.push({
  name: "outbound-unknown",
  pass:
    isDynamicRecord(unknown) && typeof unknown.error === "string" && unknown.error.includes("Unknown messaging tool"),
  nativeUsed: unknown !== undefined,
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
  throw new Error(`${report.failed} outbound tool case(s) differ. See ${join(outDir, "report.json")}`);
}
