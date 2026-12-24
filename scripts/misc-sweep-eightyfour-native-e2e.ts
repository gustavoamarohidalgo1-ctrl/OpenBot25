import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeAdapter } from "../src/backend/native-request";

const threadEventCompactionOps = nativeAdapter("database/thread-event-compaction").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eightyfour-native-e2e");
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
  "conversation-selection",
  mailboxStoreOps.conversationSelectionNative({
    entries: [
      { present: true, active: false, beforeFromCreatedAt: false },
      { present: true, active: true, beforeFromCreatedAt: true },
      { present: true, active: false, beforeFromCreatedAt: false },
    ],
    limit: 1,
  }),
  { selectedIndices: [2, 1] },
);
push(results, "batch-completion-record", threadEventCompactionOps.batchCompletionGuardNative({ reachedEnd: true }), {
  recordCompletion: true,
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
  throw new Error(`${report.failed} misc sweep eightyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
