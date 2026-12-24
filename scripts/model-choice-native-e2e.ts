import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentModelOption, AgentProviderId } from "@openbot/contracts/ipc";
import { lightModel, type ProviderPreference, startingModel } from "../src/backend/agent/model-choice";

const outDir = join(import.meta.dir, "..", ".openbot-build", "model-choice-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function model(provider: AgentProviderId, id: string): AgentModelOption {
  return {
    provider,
    id,
    name: id,
    description: id,
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["none", "low", "medium"],
  };
}

const codexModels: AgentModelOption[] = [model("codex", "gpt-6-luna"), model("codex", "gpt-6-astra")];
const mixedModels: AgentModelOption[] = [
  model("claude", "claude-sonnet-5-5"),
  model("codex", "gpt-6-luna"),
  model("codex", "gpt-6-astra"),
];

interface StartingCase {
  readonly name: string;
  readonly provider: AgentProviderId;
  readonly models: AgentModelOption[];
  readonly preference: ProviderPreference;
  readonly expected: number;
}

const startingCases: StartingCase[] = [
  {
    name: "preference-hit",
    provider: "codex",
    models: codexModels,
    preference: { provider: "codex", model: "gpt-6-astra" },
    expected: 1,
  },
  {
    name: "preference-other-provider",
    provider: "codex",
    models: mixedModels,
    preference: { provider: "claude", model: "claude-sonnet-5-5" },
    expected: 1,
  },
  {
    name: "preference-missing-falls-to-default",
    provider: "codex",
    models: codexModels,
    preference: { provider: "codex", model: "gpt-nope" },
    expected: 0,
  },
  {
    name: "null-preference-default",
    provider: "codex",
    models: codexModels,
    preference: { provider: "codex", model: null },
    expected: 0,
  },
  {
    name: "default-missing-first-provider",
    provider: "codex",
    models: [model("codex", "gpt-6-astra")],
    preference: { provider: "codex", model: null },
    expected: 0,
  },
  {
    name: "no-provider-match",
    provider: "claude",
    models: codexModels,
    preference: { provider: "claude", model: null },
    expected: -1,
  },
  {
    name: "empty-models",
    provider: "codex",
    models: [],
    preference: { provider: "codex", model: "gpt-6-luna" },
    expected: -1,
  },
  {
    name: "nonascii",
    provider: "codex",
    models: [model("codex", "gpt-café")],
    preference: { provider: "codex", model: "gpt-café" },
    expected: 0,
  },
];

for (const { name, provider, models, preference, expected } of startingCases) {
  record(`starting:${name}`, startingModel(provider, models, preference) === (models[expected] ?? null), true);
}

interface LightCase {
  readonly name: string;
  readonly provider: AgentProviderId;
  readonly models: AgentModelOption[];
  readonly expected: number;
}

const lightCases: LightCase[] = [
  { name: "codex-luna", provider: "codex", models: codexModels, expected: 0 },
  { name: "codex-second-light", provider: "codex", models: [model("codex", "gpt-5.6-luna")], expected: 0 },
  { name: "claude-haiku", provider: "claude", models: [model("claude", "claude-haiku-5-5")], expected: 0 },
  { name: "claude-no-light", provider: "claude", models: [model("claude", "claude-sonnet-5-5")], expected: -1 },
  { name: "grok-no-light-list", provider: "grok", models: [model("grok", "grok-4.6")], expected: -1 },
  { name: "empty-models", provider: "codex", models: [], expected: -1 },
  {
    name: "nonascii",
    provider: "codex",
    models: [model("codex", "café-model")],
    expected: -1,
  },
];

for (const { name, provider, models, expected } of lightCases) {
  record(`light:${name}`, lightModel(provider, models) === (models[expected] ?? null), true);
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
  throw new Error(`${report.failed} model choice case(s) differ. See ${join(outDir, "report.json")}`);
}
