import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { codexOpenaiModelsUrl } from "../src/backend/agent/codex-model-source";
import { nativeAdapter } from "../src/backend/native-request";

const { codexOpenaiModelsUrlNative } = nativeAdapter("agent/codex-models-url").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-models-url-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly config: unknown;
  readonly providerId: string;
  readonly baseUrl: string;
  readonly expected: string | null;
}

const cases: Case[] = [
  {
    name: "default-openai",
    config: {},
    providerId: "openai",
    baseUrl: "https://api.openai.com/v1",
    expected: "https://api.openai.com/v1/models",
  },
  {
    name: "custom-provider",
    config: { model_provider: "custom" },
    providerId: "custom",
    baseUrl: "https://api.openai.com/v1",
    expected: null,
  },
  {
    name: "custom-base",
    config: { openai_base_url: "https://proxy.example.com/v1/" },
    providerId: "openai",
    baseUrl: "https://proxy.example.com/v1",
    expected: "https://proxy.example.com/v1/models",
  },
  {
    name: "http-base",
    config: { openai_base_url: "http://localhost:11434/v1" },
    providerId: "openai",
    baseUrl: "http://localhost:11434/v1",
    expected: "http://localhost:11434/v1/models",
  },
  { name: "invalid-base", config: { openai_base_url: "not a url" }, providerId: "openai", baseUrl: "not a url", expected: null },
];
const results: CaseResult[] = [];
for (const { name, config, providerId, baseUrl, expected } of cases) {
  const native = codexOpenaiModelsUrlNative(providerId, baseUrl);
  const pass = codexOpenaiModelsUrl(config) === expected && native === (expected ?? "");
  results.push({ name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} codex models url case(s) differ. See ${join(outDir, "report.json")}`);
}
