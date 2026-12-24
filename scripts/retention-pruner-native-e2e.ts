import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Effect } from "effect";
import { DatabaseCore } from "../src/backend/database/database-core";
import { FIRST_RETENTION_PRUNE_CURSOR, pruneDatabaseRetentionBatch } from "../src/backend/database/retention-pruner";
import type { RetentionPruneBatch } from "../src/backend/database/retention-pruner-types";
import { nativeCall } from "../src/backend/native-request";

type RetentionStopKind = "rows" | "time" | "continue";
type StopInput = Record<"activities" | "tombstones" | "elapsedMs" | "rowsPerDelete" | "batchMs", number>;
type FinalNextInput = {
  scope: "thread" | "channel";
  ownersLength: number;
  ownersPerBatch: number;
  lastOwnerId: string | null;
};
const callNative = nativeCall("openbot_native_database_core_ops_v1");
const retentionStopNative = (input: StopInput) =>
  callNative<{ kind: RetentionStopKind }>({ op: "stopDecision", ...input }).kind;
const retentionFinalNextNative = (input: FinalNextInput) =>
  callNative<{ next: unknown }>({ op: "finalNext", ...input }).next;
const retentionOwnersSqlNative = (scope: "thread" | "channel", hasAfter: boolean) =>
  callNative<{ sql: string; column: string }>({ op: "ownersSql", scope, hasAfter });

function retentionOwnerBeforeNative(
  owners: readonly string[],
  ownerId: string,
  afterOwnerId: string | null,
): string | null | undefined {
  return callNative<{ ownerId: string | null }>({ op: "ownerBefore", owners, ownerId, afterOwnerId }).ownerId;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "retention-pruner-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const stopCases: Array<{
  name: string;
  input: Parameters<typeof retentionStopNative>[0];
  expected: RetentionStopKind;
}> = [
  {
    name: "continue",
    input: { activities: 10, tombstones: 10, elapsedMs: 1, rowsPerDelete: 2000, batchMs: 15 },
    expected: "continue",
  },
  {
    name: "rows-activities",
    input: { activities: 2000, tombstones: 0, elapsedMs: 1, rowsPerDelete: 2000, batchMs: 15 },
    expected: "rows",
  },
  {
    name: "rows-tombstones",
    input: { activities: 0, tombstones: 2001, elapsedMs: 1, rowsPerDelete: 2000, batchMs: 15 },
    expected: "rows",
  },
  {
    name: "rows-beats-time",
    input: { activities: 5000, tombstones: 0, elapsedMs: 100, rowsPerDelete: 2000, batchMs: 15 },
    expected: "rows",
  },
  {
    name: "time-equal",
    input: { activities: 0, tombstones: 0, elapsedMs: 15, rowsPerDelete: 2000, batchMs: 15 },
    expected: "time",
  },
  {
    name: "time-over",
    input: { activities: 0, tombstones: 0, elapsedMs: 15.5, rowsPerDelete: 2000, batchMs: 15 },
    expected: "time",
  },
  {
    name: "time-just-under",
    input: { activities: 1999, tombstones: 1999, elapsedMs: 14.999, rowsPerDelete: 2000, batchMs: 15 },
    expected: "continue",
  },
];

for (const entry of stopCases) {
  const native = retentionStopNative(entry.input);
  record(`stop:${entry.name}`, native === entry.expected, native !== undefined);
}

const beforeCases: Array<{
  name: string;
  owners: string[];
  ownerId: string;
  after: string | null;
  expected: string | null;
}> = [
  { name: "middle", owners: ["a", "b", "c"], ownerId: "b", after: "z", expected: "a" },
  { name: "first", owners: ["a", "b", "c"], ownerId: "a", after: "z", expected: "z" },
  { name: "first-null-after", owners: ["a"], ownerId: "a", after: null, expected: null },
  { name: "missing", owners: ["a", "b"], ownerId: "q", after: "z", expected: "z" },
  { name: "empty", owners: [], ownerId: "a", after: null, expected: null },
  { name: "duplicate-first-wins", owners: ["a", "b", "b"], ownerId: "b", after: "z", expected: "a" },
];

for (const entry of beforeCases) {
  const native = retentionOwnerBeforeNative(entry.owners, entry.ownerId, entry.after);
  record(`before:${entry.name}`, native === entry.expected, native !== undefined);
}

const finalCases: Array<{
  name: string;
  input: Parameters<typeof retentionFinalNextNative>[0];
  expected: unknown;
}> = [
  {
    name: "thread-full",
    input: { scope: "thread", ownersLength: 25, ownersPerBatch: 25, lastOwnerId: "o25" },
    expected: { scope: "thread", afterOwnerId: "o25" },
  },
  {
    name: "channel-full",
    input: { scope: "channel", ownersLength: 25, ownersPerBatch: 25, lastOwnerId: "c25" },
    expected: { scope: "channel", afterOwnerId: "c25" },
  },
  {
    name: "thread-partial",
    input: { scope: "thread", ownersLength: 3, ownersPerBatch: 25, lastOwnerId: "o3" },
    expected: { scope: "channel", afterOwnerId: null },
  },
  {
    name: "channel-partial",
    input: { scope: "channel", ownersLength: 3, ownersPerBatch: 25, lastOwnerId: "c3" },
    expected: null,
  },
  {
    name: "thread-empty",
    input: { scope: "thread", ownersLength: 0, ownersPerBatch: 25, lastOwnerId: null },
    expected: { scope: "channel", afterOwnerId: null },
  },
  {
    name: "channel-empty",
    input: { scope: "channel", ownersLength: 0, ownersPerBatch: 25, lastOwnerId: null },
    expected: null,
  },
];

for (const entry of finalCases) {
  const native = retentionFinalNextNative(entry.input);
  record(`final:${entry.name}`, same(native, entry.expected), native !== undefined);
}

interface WiredOutcome {
  batch: RetentionPruneBatch;
  channelBatch: RetentionPruneBatch;
}

async function wiredRun(): Promise<WiredOutcome> {
  const root = await mkdtemp(join(tmpdir(), "openbot-retention-pruner-native-"));
  const core = new DatabaseCore({ userDataPath: root });
  await Effect.runPromise(core.initialize());
  const batch = pruneDatabaseRetentionBatch(core, FIRST_RETENTION_PRUNE_CURSOR);
  const channelBatch = pruneDatabaseRetentionBatch(core, { scope: "channel", afterOwnerId: null });
  core.close();
  return { batch, channelBatch };
}

const wiredActual = await wiredRun();
record(
  "wired:empty-database-batch",
  same(wiredActual, {
      batch: {
        threadActivitiesRemoved: 0,
        syncTombstonesRemoved: 0,
        next: { scope: "channel", afterOwnerId: null },
      },
      channelBatch: { threadActivitiesRemoved: 0, syncTombstonesRemoved: 0, next: null },
    }),
  true,
);

const nonascii = retentionOwnerBeforeNative(["café"], "café", null);
record("before:unicode-first", nonascii === null, nonascii !== undefined);
const previous = retentionOwnerBeforeNative(["café", "東京"], "東京", null);
record("before:unicode-next", previous === "café", previous !== undefined);

process.env.OPENBOT_RETENTION_PRUNER_DISABLED = "1";
const disabledStop = retentionStopNative({
  activities: 0,
  tombstones: 0,
  elapsedMs: 0,
  rowsPerDelete: 2000,
  batchMs: 15,
});
delete process.env.OPENBOT_RETENTION_PRUNER_DISABLED;
record("stop:legacy-flag", disabledStop === "continue", disabledStop !== undefined);

results.push({
  name: "owners-sql",
  nativeUsed: true,
  pass:
    retentionOwnersSqlNative("thread", true)?.sql ===
      "SELECT thread_id FROM projection_threads WHERE thread_id > ? ORDER BY thread_id LIMIT ?" &&
    retentionOwnersSqlNative("channel", false)?.sql ===
      "SELECT channel_id FROM projection_channels ORDER BY channel_id LIMIT ?" &&
    retentionOwnersSqlNative("channel", false)?.column === "channel_id",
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
  throw new Error(`${report.failed} retention pruner case(s) differ. See ${join(outDir, "report.json")}`);
}
