import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { Schema } from "effect";
import { operations as conversationWriterKeysOps } from "../src/backend/database/conversation-writer-keys-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "supersede-update-native-e2e");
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
const commandId = "conversation:conversation.snapshot-updated:12345678-1234-1234-1234-123456789012";
const native = parseNative(
  conversationWriterKeysOps.supersedeUpdateNative({
    eventType: "conversation.snapshot-updated",
    commandId,
    sequence: 9,
    payload: {
      activeTurnId: "t1",
      removedMessageIds: [],
      changedMessages: [{ id: "m1", author: "assistant", createdAt: "2026-01-01T00:00:00.000Z" }],
    },
    changedMessages: [{ id: "m1", author: "assistant", createdAt: "2026-01-01T00:00:00.000Z", text: "hi" }],
    activeTurnId: "t1",
    updatedConstant: "conversation.snapshot-updated",
  }),
);
results.push({
  name: "supersede-delete",
  pass: isDynamicRecord(native) && native.action === "delete" && native.sequence === 9,
  nativeUsed: native !== undefined,
});
const noop = parseNative(
  conversationWriterKeysOps.supersedeUpdateNative({
    eventType: "conversation.snapshot-updated",
    commandId,
    sequence: 9,
    payload: { activeTurnId: "other", removedMessageIds: [], changedMessages: [] },
    changedMessages: [],
    activeTurnId: "t1",
    updatedConstant: "conversation.snapshot-updated",
  }),
);
results.push({
  name: "supersede-noop",
  pass: isDynamicRecord(noop) && noop.action === "noop",
  nativeUsed: noop !== undefined,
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
  throw new Error(`${report.failed} supersede update case(s) differ. See ${join(outDir, "report.json")}`);
}
