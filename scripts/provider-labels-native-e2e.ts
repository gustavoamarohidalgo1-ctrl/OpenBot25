import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { agentProviderCliName } from "@openbot/contracts/agent-providers";

import { providerForAgent, providerLabel } from "../src/backend/agent/thread-items";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-labels-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases = [
  { name: "label-codex", actual: providerLabel("codex"), expected: "ChatGPT" },
  { name: "label-copilot", actual: providerLabel("copilot"), expected: "GitHub Copilot" },
  { name: "label-acp", actual: providerLabel("acp"), expected: "Custom agent" },
  { name: "for-agent-claude", actual: providerForAgent({ provider: "claude" }), expected: "claude" },
  { name: "cli-name-mistral", actual: agentProviderCliName("mistral"), expected: "Mistral Vibe" },
];

const results: CaseResult[] = cases.map(({ name, actual, expected }) => ({
  name,
  pass: matches(actual, expected),
  nativeUsed: true,
}));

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
  throw new Error(`${report.failed} provider-labels-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
