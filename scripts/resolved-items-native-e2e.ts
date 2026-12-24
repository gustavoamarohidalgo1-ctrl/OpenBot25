import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const conversationSnapshotsOps = nativeInlineAdapter("conversation-snapshots", "openbot_native_conversation_snapshots_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "resolved-items-native-e2e");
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
  conversationSnapshotsOps.resolvedThreadItemsNative({
    items: [
      {
        item: { id: "m1", type: "userMessage", content: [{ type: "text", text: "hello" }] },
        delivery: null,
        teammates: [{ teammate: { messageId: "x1" }, found: null, promptOf: false }],
        foundDelivery: null,
        rebuild: true,
      },
      {
        item: { id: "m2", type: "agentMessage", content: [] },
        delivery: { id: "d2" },
        teammates: [],
        foundDelivery: null,
        rebuild: false,
      },
    ],
    baseMs: 1704067200000,
    realtimePrefix: "<realtime_delegation>",
  }),
);
const resolvedFirst = Array.isArray(native) && isDynamicRecord(native[0]) ? native[0] : undefined;
const resolvedSecond = Array.isArray(native) && isDynamicRecord(native[1]) ? native[1] : undefined;
results.push({
  name: "resolved-items",
  pass:
    resolvedFirst?.createdAt === "2024-01-01T00:00:00.000Z" &&
    resolvedSecond?.createdAt === "2024-01-01T00:00:00.001Z" &&
    resolvedSecond?.delivery !== null,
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
  throw new Error(`${report.failed} resolved items case(s) differ. See ${join(outDir, "report.json")}`);
}
