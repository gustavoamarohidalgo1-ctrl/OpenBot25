import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeAdapter } from "../src/backend/native-request";

const threadEventCompactionOps = nativeAdapter("database/thread-event-compaction").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventythree-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "compact-batch-restart-limit",
  threadEventCompactionOps.compactBatchGuardNative({
    threadFound: true,
    earlierUnchanged: false,
    restarts: 5,
    maxRestarts: 3,
  }),
  { code: "restartLimit" },
);
push(
  results,
  "awaited-candidates",
  mailboxStoreOps.awaitedCandidatesNative({
    requests: [
      {
        deliveryId: "d1",
        senderAgentId: "a1",
        taskId: "task1",
        messageId: "m1",
        recipientAgentId: "a2",
        deliveryStatus: "completed",
      },
      {
        deliveryId: "d2",
        senderAgentId: "a1",
        taskId: null,
        messageId: "m2",
        recipientAgentId: "a2",
        deliveryStatus: "queued",
      },
    ],
    awaitedStates: ["queued", "running"],
  }),
  {
    candidates: [
      {
        completed: true,
        request: {
          deliveryId: "d1",
          senderAgentId: "a1",
          taskId: "task1",
          messageId: "m1",
          recipientAgentId: "a2",
          status: "running",
        },
      },
      {
        completed: false,
        request: {
          deliveryId: "d2",
          senderAgentId: "a1",
          taskId: null,
          messageId: "m2",
          recipientAgentId: "a2",
          status: "queued",
        },
      },
    ],
  },
);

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
  throw new Error(`${report.failed} misc sweep seventythree case(s) differ. See ${join(outDir, "report.json")}`);
}
