import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { stableThreadId } from "../src/backend/openbot-database";
import { nativeAdapter } from "../src/backend/native-request";

const { stableThreadIdNative } = nativeAdapter("stable-thread-id").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "stable-thread-id-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly agentId: string;
}

const cases: Case[] = [
  { name: "simple", agentId: "agent-1" },
  { name: "uuid", agentId: "550e8400-e29b-41d4-a716-446655440000" },
  { name: "empty", agentId: "" },
  { name: "unicode", agentId: "café-日本" },
  { name: "slashes", agentId: "a/b/c" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = stableThreadId(entry.agentId);
  const native = stableThreadIdNative(entry.agentId);
  const wired = stableThreadId(entry.agentId);
  const pass = wired === expected && native === expected;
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
  throw new Error(`${report.failed} stable thread id case(s) differ. See ${join(outDir, "report.json")}`);
}
