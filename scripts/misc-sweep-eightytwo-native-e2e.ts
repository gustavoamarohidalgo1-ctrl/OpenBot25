import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createNativeRequest, nativeAdapter } from "../src/backend/native-request";

const { writeErrorGuardNative } = nativeAdapter("instructions-daemon-client").api;
const { writeLimitDecisionNative } = createNativeRequest("openbot_whatsapp_session", "utf8_growing").operations(
  "messaging/whatsapp-agent/whatsapp-agent-api",
);
const { submitDecisionNative } = createNativeRequest("openbot_cli_login_flow", "utf8_growing").operations(
  "agent/cli-login-flow",
);

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eightytwo-native-e2e");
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

push(results, "write-limit-exceeds", writeLimitDecisionNative({ receivedTotal: 101, maxBytes: 100 }), {
  exceeds: true,
});
push(results, "write-error-handle", writeErrorGuardNative({ errorPresent: true }), { handleError: true });
push(results, "submit-not-waiting", submitDecisionNative({ pendingCodePresent: false }), { code: "notWaiting" });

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
  throw new Error(`${report.failed} misc sweep eightytwo case(s) differ. See ${join(outDir, "report.json")}`);
}
