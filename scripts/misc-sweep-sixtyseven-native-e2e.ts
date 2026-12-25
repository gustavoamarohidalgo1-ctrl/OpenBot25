import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const providerRuntimeOps = nativeInlineAdapter(
  "agent/provider-runtime",
  "openbot_native_provider_runtime_v1",
  "OPENBOT_PROVIDER_RUNTIME_DISABLED",
).api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyseven-native-e2e");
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
  "compaction-deadline-fire",
  turnLifecycleOps.compactionDeadlineGuardNative({ observedMatches: true, runningPresent: true }),
  { fire: true },
);
push(
  results,
  "mcp-startup-github",
  providerRuntimeOps.mcpStartupDecisionNative({
    statusFailed: true,
    keyPresent: true,
    configIsGitHub: true,
    configIsComputerUse: false,
    githubKeyMatches: true,
  }),
  { proceed: true, reportGitHub: true, reportComputer: false },
);
push(
  results,
  "site-visit-proceed",
  browserHostOps.siteVisitDecisionNative({
    noListeners: false,
    url: "https://example.com",
    visitedHost: null,
  }),
  { proceed: true, hostname: "example.com" },
);
push(
  results,
  "background-window-proceed",
  browserHostOps.backgroundWindowGuardNative({
    usesBackground: true,
    windowDestroyed: false,
    destroying: false,
    darwinHidden: false,
    background: true,
    currentBackground: false,
  }),
  { code: "proceed", background: true },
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
  throw new Error(`${report.failed} misc sweep sixtyseven case(s) differ. See ${join(outDir, "report.json")}`);
}
