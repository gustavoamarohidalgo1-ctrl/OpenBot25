import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Effect } from "effect";
import { DatabaseCore } from "../src/backend/database/database-core";
import {
  FIRST_RETENTION_PRUNE_CURSOR,
  type RetentionPruneBatch,
  retentionPruner,
} from "../src/backend/database/retention-pruner";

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

interface WiredOutcome {
  batch: RetentionPruneBatch;
  channelBatch: RetentionPruneBatch;
}

async function wiredRun(): Promise<WiredOutcome> {
  const root = await mkdtemp(join(tmpdir(), "openbot-retention-pruner-native-"));
  const core = new DatabaseCore({ userDataPath: root });
  await Effect.runPromise(core.initialize());
  const batch = retentionPruner(core).pruneRetentionBatch(FIRST_RETENTION_PRUNE_CURSOR);
  const channelBatch = retentionPruner(core).pruneRetentionBatch({ scope: "channel", afterOwnerId: null });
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
