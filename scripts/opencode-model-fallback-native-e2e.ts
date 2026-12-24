import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentModelOption } from "@openbot/contracts/ipc";
import { modelsAfterOpenCodeDiscoveryFailure } from "../src/backend/agent/provider-models";
import { nativeAdapter } from "../src/backend/native-request";

const { modelsAfterFailureHasPreviousNative } = nativeAdapter("agent/opencode-model-fallback").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "opencode-model-fallback-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly count: number;
}

const cases: Case[] = [
  { name: "none", count: 0 },
  { name: "one", count: 1 },
  { name: "many", count: 12 },
];

function previousOf(count: number): AgentModelOption[] {
  return Array.from({ length: count }, (_, index) => ({
    provider: "opencode" as const,
    id: `model-${index}`,
    name: `Model ${index}`,
    description: "",
    defaultReasoningEffort: "medium" as const,
    supportedReasoningEfforts: ["medium" as const],
  }));
}
const results: CaseResult[] = [];
for (const entry of cases) {
  const previous = previousOf(entry.count);
  process.env.OPENBOT_OPENCODE_MODEL_FALLBACK_DISABLED = "1";
  const expected = modelsAfterOpenCodeDiscoveryFailure(previous);
  delete process.env.OPENBOT_OPENCODE_MODEL_FALLBACK_DISABLED;
  const native = modelsAfterFailureHasPreviousNative(entry.count);
  const wired = modelsAfterOpenCodeDiscoveryFailure(previous);
  process.env.OPENBOT_OPENCODE_MODEL_FALLBACK_DISABLED = "1";
  const fallback = modelsAfterOpenCodeDiscoveryFailure(previous);
  delete process.env.OPENBOT_OPENCODE_MODEL_FALLBACK_DISABLED;
  const pass =
    wired === expected &&
    fallback === expected &&
    native === entry.count > 0 &&
    (entry.count > 0 ? wired === previous : wired.length > 0);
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
  throw new Error(`${report.failed} opencode model fallback case(s) differ. See ${join(outDir, "report.json")}`);
}
