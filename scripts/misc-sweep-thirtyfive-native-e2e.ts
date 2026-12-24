import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const usageCollectionOps = nativeInlineAdapter("agent/usage-collection", "openbot_native_usage_collection_v1").required;
const { perfHasSinkNative } = nativeAdapter("perf-probe-hooks").api;

const { isBotAccountNative } = nativeAdapter("workflows/github-item-data").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtyfive-native-e2e");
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

push(results, "perf-has-sink", perfHasSinkNative(true), true);
push(results, "perf-no-sink", perfHasSinkNative(false), false);
push(
  results,
  "workflow-session",
  usageCollectionOps.workflowSessionNative({ uuid: "u-1", provider: "claude", createdAt: "2026-01-01T00:00:00.000Z" }),
  { id: "workflow:u-1", provider: "claude", createdAt: "2026-01-01T00:00:00.000Z" },
);
push(
  results,
  "side-session",
  usageCollectionOps.sideSessionNative({
    kind: "memory-review",
    uuid: "u-2",
    provider: "codex",
    createdAt: "2026-01-02T00:00:00.000Z",
  }),
  { id: "memory-review:u-2", provider: "codex", createdAt: "2026-01-02T00:00:00.000Z" },
);
push(results, "bot-account", isBotAccountNative("Bot"), true);
push(results, "bot-account-user", isBotAccountNative("User"), false);
push(results, "bot-account-null", isBotAccountNative(null), false);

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
  throw new Error(`${report.failed} misc sweep thirtyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
