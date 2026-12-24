import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as browserHostOps } from "../src/backend/browser-host-native";

import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeAdapter } from "../src/backend/native-request";

const { reconcileRunsNative } = nativeAdapter("channel-routine-scheduler").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftyeight-native-e2e");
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
  "reconcile-running",
  reconcileRunsNative({
    tasks: [
      {
        id: "t1",
        requestMessageId: "r1",
        state: "running",
        error: null,
        parentTaskId: null,
        dependencies: [],
      },
    ],
    runs: [{ requestMessageId: "r1", committedOk: true, hasAssignment: true }],
  }),
  { statuses: [{ status: "running", error: null }] },
);
push(
  results,
  "reconcile-blocked-failed",
  reconcileRunsNative({
    tasks: [
      {
        id: "t1",
        requestMessageId: "r1",
        state: "queued",
        error: null,
        parentTaskId: null,
        dependencies: ["t2"],
      },
      {
        id: "t2",
        requestMessageId: "r9",
        state: "failed",
        error: "boom",
        parentTaskId: null,
        dependencies: [],
      },
    ],
    runs: [{ requestMessageId: "r1", committedOk: true, hasAssignment: false }],
  }),
  { statuses: [{ status: "queued", error: null }] },
);
push(
  results,
  "begin-edit-elsewhere",
  mailboxStoreOps.beginQueueEditDecisionNative({
    deliveryStatus: "queued",
    existingEditId: "e1",
    editId: "e2",
  }),
  { code: "editedElsewhere" },
);

push(results, "origin-watcher-finish", browserHostOps.originWatcherNative({ loadingCount: 0, unwatchedCount: 0 }), {
  finish: true,
  watchNew: false,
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
  throw new Error(`${report.failed} misc sweep fiftyeight case(s) differ. See ${join(outDir, "report.json")}`);
}
