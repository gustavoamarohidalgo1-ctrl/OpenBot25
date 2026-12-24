import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { Schema } from "effect";
import { nativeAdapter } from "../src/backend/native-request";
const claudeHistoryOps = nativeAdapter("claude-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "emit-record-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): Schema.Json | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function baseFields(extra: Record<string, Schema.Json>) {
  return {
    seq: 1,
    isFirst: true,
    type: "user",
    uuid: "u1",
    text: "hello",
    toolResults: [],
    isTaskNotification: false,
    isInterrupt: false,
    isLocalCommand: false,
    taskTurnId: null,
    isNoResponsePlaceholder: false,
    apiMessageId: null,
    sessionId: null,
    wakeTurnId: null,
    thinking: "",
    beforeThinking: "",
    toolCalls: [],
    isFinalAnswer: false,
    liveTurnId: null,
    wakeWithoutRun: false,
    ...extra,
  };
}
const results: CaseResult[] = [];
const user = parseNative(claudeHistoryOps.emitRecordNative(baseFields({})));
const userItems = isDynamicRecord(user) && Array.isArray(user.items) ? user.items : undefined;
results.push({
  name: "emit-user",
  pass:
    userItems?.length === 1 &&
    isDynamicRecord(userItems[0]) &&
    userItems[0].type === "userMessage" &&
    userItems[0].clientId === "u1",
  nativeUsed: user !== undefined,
});
const assistant = parseNative(
  claudeHistoryOps.emitRecordNative(
    baseFields({
      type: "assistant",
      text: "thinking out loud the answer",
      thinking: "reasoning here",
      beforeThinking: "thinking out loud ",
      toolCalls: [{ id: "tc1", name: "Read" }],
      isFinalAnswer: false,
    }),
  ),
);
const assistantItems = isDynamicRecord(assistant) && Array.isArray(assistant.items) ? assistant.items : undefined;
results.push({
  name: "emit-assistant",
  pass:
    assistantItems?.length === 4 &&
    isDynamicRecord(assistantItems[0]) &&
    assistantItems[0].id === "u1:narration" &&
    isDynamicRecord(assistantItems[3]) &&
    assistantItems[3].type === "toolCall" &&
    assistantItems[3].name === "Read",
  nativeUsed: assistant !== undefined,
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
  throw new Error(`${report.failed} emit record case(s) differ. See ${join(outDir, "report.json")}`);
}
