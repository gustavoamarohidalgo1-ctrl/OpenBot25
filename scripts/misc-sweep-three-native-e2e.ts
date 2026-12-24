import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-three-native-e2e");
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
  "grok-feature-env",
  grokClientOps.grokFeatureEnvironmentNative({
    switches: [
      { env: "GROK_FEEDBACK_ENABLED", key: "features.feedback", envSet: false },
      { env: "GROK_WORKFLOWS", key: "workflows.enabled", envSet: true },
      { env: "GROK_TURN_SUMMARY", key: "features.turn_summary", envSet: false },
    ],
    layersNull: false,
    layers: [{ features: { feedback: true } }],
  }),
  { GROK_TURN_SUMMARY: "0" },
);
push(
  results,
  "grok-mcp-startup",
  grokClientOps.grokMcpStartupEnvironmentNative({ mcpSet: false, grokSet: false, timeoutSecs: "30" }),
  { GROK_MCP_STARTUP_TIMEOUT_SECS: "30" },
);
push(
  results,
  "grok-mcp-startup-set",
  grokClientOps.grokMcpStartupEnvironmentNative({ mcpSet: true, grokSet: false, timeoutSecs: "30" }),
  {},
);
push(results, "grok-credit-direct", grokClientOps.grokCreditUsagePercentNative({ creditUsagePercent: 140 }), 100);
push(
  results,
  "grok-credit-ratio",
  grokClientOps.grokCreditUsagePercentNative({ monthlyLimit: { val: 200 }, used: { val: 50 } }),
  25,
);
push(results, "grok-credit-missing", grokClientOps.grokCreditUsagePercentNative({}), 0);
push(results, "grok-credit-bad", grokClientOps.grokCreditUsagePercentNative({ creditUsagePercent: "high" }), null);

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
  throw new Error(`${report.failed} misc sweep three case(s) differ. See ${join(outDir, "report.json")}`);
}
