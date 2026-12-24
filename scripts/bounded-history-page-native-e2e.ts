import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as channelHistoryOps } from "../src/backend/channel-history-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "bounded-history-page-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function message(id: string, sequence: number, text: string, taskId?: string) {
  return {
    id,
    channelId: "c1",
    sequence,
    author: { kind: "agent", id: "agent:a1", name: "A" },
    taskId: taskId ?? null,
    superseded: false,
    message: {
      id: `m-${id}`,
      author: { kind: "agent", id: "agent:a1", name: "A" },
      text,
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      itemType: "message",
      source: "agent",
      replyToMessageId: null,
    },
  };
}
const results: CaseResult[] = [];
const longText = "a".repeat(100) + "b".repeat(100);
const native = parseNative(
  channelHistoryOps.boundedHistoryPageNative({
    page: {
      channel: { id: "c1", name: "General" },
      messages: [
        message("one", 1, "short"),
        message("two", 2, longText, "task-1"),
        message("three", 3, "latest", "task-2"),
      ],
      tasks: [
        { id: "task-1", instruction: "x".repeat(50), expectedResult: "ok" },
        { id: "task-2", instruction: "keep", expectedResult: "ok" },
        { id: "task-9", instruction: "drop", expectedResult: "ok" },
      ],
      olderCursor: 1,
      throughSequence: 3,
    },
    pageCharacters: 24000,
    messageCharacters: 160,
    taskCharacters: 40,
    headShare: 0.75,
  }),
);
const messages = isDynamicRecord(native) && Array.isArray(native.messages) ? native.messages : undefined;
const second = messages?.[1] && isDynamicRecord(messages[1]) ? messages[1] : undefined;
const secondMessage = isDynamicRecord(second?.message) ? second.message : undefined;
const secondText = typeof secondMessage?.text === "string" ? secondMessage.text : "";
const tasks = isDynamicRecord(native) && Array.isArray(native.tasks) ? native.tasks : undefined;
const firstTask = tasks?.[0] && isDynamicRecord(tasks[0]) ? tasks[0] : undefined;
const cutMessages = isDynamicRecord(native) && Array.isArray(native.cutMessages) ? native.cutMessages : undefined;
const firstCut = isDynamicRecord(cutMessages?.[0]) ? cutMessages[0] : undefined;
results.push({
  name: "bounded-page",
  pass:
    messages?.length === 3 &&
    secondText.startsWith("a".repeat(100)) &&
    secondText.includes("[40 characters left out.") &&
    secondText.includes('with messageId "two" and offset 120') &&
    secondText.endsWith("b".repeat(40)) &&
    tasks?.length === 2 &&
    firstTask?.instruction === `${"x".repeat(40)}…` &&
    cutMessages?.length === 1 &&
    firstCut?.messageId === "two" &&
    firstCut?.totalCharacters === 200,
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
  throw new Error(`${report.failed} bounded history page case(s) differ. See ${join(outDir, "report.json")}`);
}
