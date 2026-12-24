import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1", "OPENBOT_ATTENTION_REGISTRY_DISABLED");

const attentionRegistryNativeOperations = callNative.api;

const attentionRegistryOps = attentionRegistryNativeOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-forty-native-e2e");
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
  "surface-mcp-decline",
  attentionRegistryOps.surfaceMcpElicitationNative({
    hasOwner: true,
    hasQuestions: false,
    consentWithoutAsking: false,
    messagingThread: false,
    messagingRequestTurn: false,
  }),
  "decline",
);
push(
  results,
  "surface-mcp-consent",
  attentionRegistryOps.surfaceMcpElicitationNative({
    hasOwner: true,
    hasQuestions: true,
    consentWithoutAsking: true,
    messagingThread: true,
    messagingRequestTurn: false,
  }),
  "consent",
);
push(
  results,
  "surface-mcp-proceed",
  attentionRegistryOps.surfaceMcpElicitationNative({
    hasOwner: true,
    hasQuestions: true,
    consentWithoutAsking: false,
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
  throw new Error(`${report.failed} misc sweep forty case(s) differ. See ${join(outDir, "report.json")}`);
}
