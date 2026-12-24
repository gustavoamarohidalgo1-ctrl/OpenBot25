import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const channelStoreOps = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1").api;


const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirty-native-e2e");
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
  "seen-dependencies",
  channelStoreOps.withSeenDependenciesNative({
    assignments: [
      { taskId: "dep", awaitedTaskIds: [] },
      { taskId: "main", awaitedTaskIds: ["dep", "ghost"] },
    ],
    tasks: [
      { dependencies: ["dep", "ghost"], id: "main", state: "waiting" },
      { dependencies: [], id: "dep", state: "running" },
    ],
  }),
  [
    { dependencies: ["dep", "ghost"], id: "main", state: "waiting", seenDependencies: ["dep", "ghost"] },
    { dependencies: [], id: "dep", state: "running" },
  ],
);

const queuedTask = (id: string) => ({ id, parentTaskId: null, requestMessageId: `request-${id}`, state: "queued" });
const requestFrom = (kind: "agent" | "member") => ({ author: { kind, id: `${kind}-1` } });
push(
  results,
  "dispatch-order",
  bridgeValue({
    op: "channelLogic.dispatchOrderFromTasks",
    tasks: [queuedTask("t1"), queuedTask("t2"), queuedTask("t3")],
    requests: [requestFrom("agent"), requestFrom("member"), requestFrom("agent")],
    running: ["t3"],
  }),
  [1, 0, 2],
);
push(
  results,
  "dispatch-order-running-first",
  bridgeValue({
    op: "channelLogic.dispatchOrderFromTasks",
    tasks: [queuedTask("t1"), queuedTask("t2")],
    requests: [requestFrom("member"), requestFrom("member")],
    running: ["t1"],
  }),
  [0, 1],
);
push(
  results,
  "skipped-tasks",
  bridgeValue({
    op: "channelLogic.skippedTasks",
    taskId: "t1",
    requestMessageId: "req1",
    assignedIds: ["t2"],
    tasks: [
      { error: "x", id: "t1", requestMessageId: "req1", revision: 2, state: "running" },
      { error: null, id: "t2", requestMessageId: "req1", revision: 0, state: "queued" },
      { error: null, id: "t3", requestMessageId: "req1", revision: 5, state: "waiting" },
      { error: null, id: "t4", requestMessageId: "other", revision: 1, state: "queued" },
    ],
  }),
  [
    { error: null, id: "t1", requestMessageId: "req1", revision: 3, state: "cancelled" },
    { error: null, id: "t3", requestMessageId: "req1", revision: 6, state: "cancelled" },
  ],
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
  throw new Error(`${report.failed} misc sweep thirty case(s) differ. See ${join(outDir, "report.json")}`);
}
