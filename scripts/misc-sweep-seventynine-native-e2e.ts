import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const providerRuntimeOps = nativeInlineAdapter(
  "agent/provider-runtime",
  "openbot_native_provider_runtime_v1",
  "OPENBOT_PROVIDER_RUNTIME_DISABLED",
).api;
const { ensureChildGuardNative } = nativeAdapter("instructions-daemon-client").api;
const threadEventCompactionOps = nativeAdapter("database/thread-event-compaction").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventynine-native-e2e");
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
  "batch-limit-stop",
  threadEventCompactionOps.batchLimitNative({
    events: 10,
    bytes: 0,
    elapsedMs: 0,
    batchEvents: 10,
    batchBytes: 1000,
    batchMilliseconds: 1000,
  }),
  { stop: true },
);
push(
  results,
  "own-process-confined-account",
  providerRuntimeOps.ownProcessDecisionNative({ confined: true, accountPresent: true }),
  {
    code: "confinedAccount",
  },
);
push(results, "ensure-child-reuse", ensureChildGuardNative({ childAlive: true }), { reuse: true });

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
  throw new Error(`${report.failed} misc sweep seventynine case(s) differ. See ${join(outDir, "report.json")}`);
}
