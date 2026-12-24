import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createNativeRequest } from "../src/backend/native-request";

const attentionQueueOps = createNativeRequest("openbot_attention_clip", "utf8_growing").operations("agent/attention-queue");

const outDir = join(import.meta.dir, "..", ".openbot-build", "attention-queue-native-e2e");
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
  attentionQueueOps.buildAttentionQueueNative({
    agents: [
      {
        id: "a1",
        mainThreadId: "main-1",
        tasks: [
          {
            id: "task-1",
            agentId: "a1",
            threadId: "other-1",
            title: "Second task",
            progress: "working",
            outcome: "failed",
            error: "boom",
            updatedAt: "2026-01-02T00:00:00Z",
            _finished: true,
            _unread: true,
            _replyId: null,
            _replyText: "",
            _errorText: "boom",
            _pictures: [],
          },
        ],
      },
    ],
    prompts: [{ agentId: "a1", threadId: "main-1", requestId: "r1", _title: "¿Continúo?", _summary: "Año “nuevo” 😀" }],
    approvals: [],
    takeovers: [],
    titleLimit: 80,
    summaryLimit: 240,
    itemLimit: 20,
  }),
);
const nativeList = Array.isArray(native) ? native : undefined;
const first = isDynamicRecord(nativeList?.[0]) ? nativeList[0] : undefined;
const second = isDynamicRecord(nativeList?.[1]) ? nativeList[1] : undefined;
results.push({
  name: "build-queue",
  pass:
    nativeList?.length === 2 &&
    first?.id === "prompt:a1:r1" &&
    first?.kind === "question" &&
    first?.title === "¿Continúo?" &&
    first?.summary === "Año “nuevo” 😀" &&
    second?.id === "thread:task-1" &&
    second?.summary === "boom",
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
  throw new Error(`${report.failed} attention queue case(s) differ. See ${join(outDir, "report.json")}`);
}
