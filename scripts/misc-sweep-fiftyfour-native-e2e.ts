import { nativeInlineAdapter, nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const sessionNative = nativeLibrary("messaging/whatsapp/whatsapp-session");
const whatsappSessionOps = {
  updateDecisionNative: (input: object) =>
    sessionNative.select("record", { op: "updateDecision", ...input }, "value"),
};
const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftyfour-native-e2e");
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
  "prompt-invalid-problem",
  attentionRegistryOps.surfacePromptDecisionNative({
    hasThreadId: true,
    hasTurnId: true,
    hasAgentId: true,
    hasPublicThreadId: true,
    problem: "bad args",
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  { code: "invalidProblem", problem: "bad args" },
);
push(
  results,
  "prompt-invalid-plain",
  attentionRegistryOps.surfacePromptDecisionNative({
    hasThreadId: false,
    hasTurnId: true,
    hasAgentId: true,
    hasPublicThreadId: true,
    problem: null,
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  { code: "invalidPlain", problem: null },
);
push(
  results,
  "prompt-messaging-thread",
  attentionRegistryOps.surfacePromptDecisionNative({
    hasThreadId: true,
    hasTurnId: true,
    hasAgentId: true,
    hasPublicThreadId: true,
    problem: null,
    messagingThread: true,
    messagingRequestTurn: false,
  }),
  { code: "messagingThread", problem: null },
);
push(
  results,
  "prompt-proceed",
  attentionRegistryOps.surfacePromptDecisionNative({
    hasThreadId: true,
    hasTurnId: true,
    hasAgentId: true,
    hasPublicThreadId: true,
    problem: null,
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  { code: "proceed", problem: null },
);
push(
  results,
  "update-other-socket",
  whatsappSessionOps.updateDecisionNative({
    socketSame: false,
    hasQr: true,
    connectionOpen: true,
    connectionClose: false,
    stableReset: true,
  }),
  { handleQr: false, openBranch: false, closeBranch: false, ignoreSocket: true, resetAttempt: false },
);
push(
  results,
  "update-open-with-qr",
  whatsappSessionOps.updateDecisionNative({
    socketSame: true,
    hasQr: true,
    connectionOpen: true,
    connectionClose: false,
    stableReset: false,
  }),
  { handleQr: true, openBranch: true, closeBranch: false, ignoreSocket: false, resetAttempt: false },
);
push(
  results,
  "update-close-stable",
  whatsappSessionOps.updateDecisionNative({
    socketSame: true,
    hasQr: false,
    connectionOpen: false,
    connectionClose: true,
    stableReset: true,
  }),
  { handleQr: false, openBranch: false, closeBranch: true, ignoreSocket: false, resetAttempt: true },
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
  throw new Error(`${report.failed} misc sweep fiftyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
