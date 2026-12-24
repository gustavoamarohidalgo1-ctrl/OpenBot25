import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";

import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const channelStoreOps = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventytwo-native-e2e");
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
  "channel-list-summaries",
  channelStoreOps.listSummariesNative({
    rows: [
      {
        channel: { id: "c1", members: [{ agentId: "a1" }] },
        unreadCount: 2,
        activeTasks: 1,
        openTasks: 3,
        latest: {
          authorName: "Ann",
          authorKind: "agent",
          authorId: "a1",
          status: "completed",
          text: "hi",
          at: "2026-01-01T00:00:00.000Z",
        },
        memberAgentIds: ["a1"],
        threads: [
          { agentId: "a1", threadId: "t1" },
          { agentId: "a2", threadId: "t2" },
        ],
      },
    ],
  }),
  {
    summaries: [
      {
        id: "c1",
        members: [{ agentId: "a1" }],
        unreadCount: 2,
        activeTasks: 1,
        openTasks: 3,
        lastMessage: {
          authorName: "Ann",
          author: { kind: "agent", id: "a1" },
          status: "completed",
          text: "hi",
          at: "2026-01-01T00:00:00.000Z",
        },
        threads: [{ agentId: "a1", threadId: "t1" }],
      },
    ],
  },
);

const run = {
  kind: "scheduled",
  status: "queued",
  triggerId: "trigger-1",
  scheduledFor: "2026-01-01T08:00:00.000Z",
  createdAt: "2026-01-01T08:00:00.000Z",
};
const routine = {
  missedPolicy: "run-once",
  active: false,
  nextRunAt: null,
  updatedAt: "2026-01-01T07:00:00.000Z",
  trigger: { id: "trigger-1", kind: "schedule", schedule: { kind: "once" } },
};
const later = [{ kind: run.kind, scheduledFor: run.scheduledFor }];
const scheduler = bridgeValue({ op: "routineScheduler.create" });
const instance = isDynamicRecord(scheduler) ? scheduler.instance : null;
const n = Date.parse("2026-01-01T09:00:00.000Z");
push(
  results,
  "retries-after-restart",
  bridgeValue({ op: "routineScheduler.rar", instance, r: run, t: routine, l: later, n }),
  true,
);
bridgeValue({ op: "routineScheduler.drop", instance });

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
  throw new Error(`${report.failed} misc sweep seventytwo case(s) differ. See ${join(outDir, "report.json")}`);
}
