import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";

const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-nine-native-e2e");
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
  "safety-block-claude",
  turnLifecycleOps.safetyBlockTextNative({
    providerId: "claude",
    dropped: true,
    texts: { claudeDropped: "CD", claudeKept: "CK", codexDropped: "XD", codexKept: "XK" },
  }),
  "CD",
);
push(
  results,
  "safety-block-codex-kept",
  turnLifecycleOps.safetyBlockTextNative({
    providerId: "codex",
    dropped: false,
    texts: { claudeDropped: "CD", claudeKept: "CK", codexDropped: "XD", codexKept: "XK" },
  }),
  "XK",
);
push(
  results,
  "answered-request",
  turnLifecycleOps.answeredRequestTurnNative({ count: 2, allTeammateRequests: true, writesNoAnswer: true }),
  true,
);
push(
  results,
  "answered-request-empty",
  turnLifecycleOps.answeredRequestTurnNative({ count: 0, allTeammateRequests: true, writesNoAnswer: true }),
  false,
);

push(
  results,
  "account-changed",
  providerRuntimeOps.accountChangedNative(
    { type: "oauth", email: "a@example.com", organization: "org1", planType: "pro" },
    { type: "oauth", email: "a@example.com", organization: "org2", planType: "pro" },
  ),
  true,
);
push(
  results,
  "account-same",
  providerRuntimeOps.accountChangedNative(
    { type: "oauth", email: "a@example.com", organization: "org1", planType: "pro" },
    { type: "oauth", email: "a@example.com", organization: "org1", planType: "pro" },
  ),
  false,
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
  throw new Error(`${report.failed} misc sweep nine case(s) differ. See ${join(outDir, "report.json")}`);
}
