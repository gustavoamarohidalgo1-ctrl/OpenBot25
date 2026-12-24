import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeInlineAdapter } from "../src/backend/native-request";

const providerRuntimeOps = nativeInlineAdapter(
  "agent/provider-runtime",
  "openbot_native_provider_runtime_v1",
  "OPENBOT_PROVIDER_RUNTIME_DISABLED",
).api;
const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtynine-native-e2e");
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
  "pool-members",
  providerRuntimeOps.poolMembersNative({
    members: [
      { accountId: "default", windowsPresent: true, namesModels: true, primary: { usedPercent: 10 }, secondary: null },
      { accountId: "acc-b", windowsPresent: false, namesModels: true, primary: null, secondary: null },
    ],
    leftOut: [],
    removingFlags: [false, false],
  }),
  [{ accountId: "default", reading: { primary: { usedPercent: 10 }, secondary: null } }],
);

push(
  results,
  "surface-prompt-empty",
  attentionRegistryOps.surfacePromptNative({
    hasThreadId: true,
    hasTurnId: true,
    hasAgentId: true,
    questionsValid: false,
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  "empty",
);
push(
  results,
  "surface-prompt-proceed",
  attentionRegistryOps.surfacePromptNative({
    hasThreadId: true,
    hasTurnId: true,
    hasAgentId: true,
    questionsValid: true,
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  "proceed",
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
  throw new Error(`${report.failed} misc sweep thirtynine case(s) differ. See ${join(outDir, "report.json")}`);
}
