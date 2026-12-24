import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-agent-tail-native-e2e");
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
  "without-runtime-fields",
  agentServiceOps.withoutRuntimeFieldsNative({ agentId: "a1", name: "Ada", runtimeSecret: "x" }, ["runtimeSecret"]),
  { agentId: "a1", name: "Ada" },
);
push(
  results,
  "model-choice",
  agentServiceOps.modelChoiceNative({ provider: "codex", model: "gpt-5", providerAccountId: "acct-1" }),
  {
    provider: "codex",
    model: "gpt-5",
    providerAccountId: "acct-1",
  },
);
push(
  results,
  "model-choice-no-account",
  agentServiceOps.modelChoiceNative({ provider: "codex", model: "gpt-5", providerAccountId: null }),
  { provider: "codex", model: "gpt-5" },
);
push(
  results,
  "backup-effort-choice",
  agentServiceOps.backupEffortNative({ choiceEffort: "high", returnEffort: "low", agentEffort: "medium" }),
  "high",
);
push(
  results,
  "backup-effort-return",
  agentServiceOps.backupEffortNative({ choiceEffort: null, returnEffort: "low", agentEffort: "medium" }),
  "low",
);
push(
  results,
  "usage-limit-of",
  agentServiceOps.usageLimitOfNative({ provider: "claude", accountId: "acct-2", model: "sonnet" }),
  {
    provider: "claude",
    accountId: "acct-2",
    model: "sonnet",
  },
);
push(results, "stop-key-task", agentServiceOps.stopKeyNative("agent-1", "task-9"), "agent-1\u0000task-9");
push(results, "stop-key-plain", agentServiceOps.stopKeyNative("agent-1", null), "agent-1");
push(results, "workspace-only", agentServiceOps.workspaceOnlyUnavailableNative("confined-process", false), true);
push(results, "workspace-confined-ok", agentServiceOps.workspaceOnlyUnavailableNative("confined-process", true), false);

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
  throw new Error(`${report.failed} provider/agent tail case(s) differ. See ${join(outDir, "report.json")}`);
}
