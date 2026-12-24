import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isLoopback } from "../src/backend/mcp-oauth-provider";
import { nativeCall } from "../src/backend/native-request";
const smallChecks = nativeCall("openbot_native_small_checks_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "loopback-host-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly hostname: string;
}

const cases: Case[] = [
  { name: "localhost", hostname: "localhost" },
  { name: "ipv4", hostname: "127.0.0.1" },
  { name: "ipv6", hostname: "[::1]" },
  { name: "ipv6-bare", hostname: "::1" },
  { name: "other-ipv4", hostname: "127.0.0.2" },
  { name: "domain", hostname: "example.com" },
  { name: "uppercase", hostname: "LOCALHOST" },
  { name: "empty", hostname: "" },
  { name: "with-port", hostname: "localhost:8080" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_LOOPBACK_HOST_DISABLED = "1";
  const expected = isLoopback(entry.hostname);
  delete process.env.OPENBOT_LOOPBACK_HOST_DISABLED;
  const { value: native } = smallChecks<{ value: boolean }>({ op: "isLoopback", hostname: entry.hostname });
  const wired = isLoopback(entry.hostname);
  process.env.OPENBOT_LOOPBACK_HOST_DISABLED = "1";
  const fallback = isLoopback(entry.hostname);
  delete process.env.OPENBOT_LOOPBACK_HOST_DISABLED;
  const pass = wired === expected && fallback === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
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
  throw new Error(`${report.failed} loopback host case(s) differ. See ${join(outDir, "report.json")}`);
}
