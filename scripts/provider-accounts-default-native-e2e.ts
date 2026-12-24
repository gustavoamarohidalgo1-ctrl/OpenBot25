import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AGENT_PROVIDERS, agentProviderDescriptor } from "@openbot/contracts/ipc";
import { defaultUsageModel, removalKey } from "../src/backend/agent/provider-accounts";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-accounts-default-native-e2e");
mkdirSync(outDir, { recursive: true });

const results = AGENT_PROVIDERS.map((provider) => {
  const model = agentProviderDescriptor(provider).defaultModel || null;
  const expected = provider === "codex" ? null : model;
  return { name: String(provider), pass: defaultUsageModel(provider) === (expected ?? undefined) };
});
results.push({ name: "removal-key", pass: removalKey("claude", "acct-1") === "claude\nacct-1" });
const ignored = bridgeValue({ op: "providerCliLogic.defaultUsageModel", provider: "codex", defaultModel: "sample-model" });
results.push({ name: "codex-none", pass: ignored === null && defaultUsageModel("codex") === undefined });

const report = {
  total: results.length,
  failed: results.filter((entry) => !entry.pass).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} provider account checks failed. See ${join(outDir, "report.json")}`);
}
process.exit(0);
