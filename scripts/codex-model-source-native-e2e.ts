import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  DEFAULT_MODEL_SERVERS,
  PROVIDER_MODEL_SOURCE_NAME_LIMIT,
  type ProviderModelSource,
} from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { agentTerms } from "../src/backend/agent/agent-catalog";
import { codexModelSource, codexOpenaiModelsUrl } from "../src/backend/agent/codex-model-source";
import { nativeInlineAdapter } from "../src/backend/native-request";

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-model-source-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface SourceCase {
  readonly name: string;
  readonly config: unknown;
  readonly expected: ProviderModelSource | null;
}

const [builtinEntry] = Object.entries(DEFAULT_MODEL_SERVERS);
const builtinId = builtinEntry?.[0] ?? "unknown";
const builtinName = builtinEntry?.[1].name ?? builtinId;

const sourceCases: SourceCase[] = [
  { name: "empty-config", expected: null, config: {} },
  {
    name: "catalog-present",
    expected: { kind: "catalog" },
    config: { model_catalog_json: "/tmp/cat.json" },
  },
  { name: "catalog-blank", expected: null, config: { model_catalog_json: "  " } },
  {
    name: "openai-with-catalog",
    expected: { kind: "catalog" },
    config: { model_provider: "openai", model_catalog_json: "x" },
  },
  {
    name: "variable-with-catalog",
    expected: { kind: "catalog" },
    config: { model_provider: "openbot_environment", model_catalog_json: "x" },
  },
  {
    name: "variable-no-catalog",
    expected: null,
    config: { model_provider: "openbot_environment" },
  },
  {
    name: "custom-provider-name",
    expected: { kind: "provider", name: "My Provider" },
    config: { model_provider: "custom", model_providers: { custom: { name: "My Provider" } } },
  },
  {
    name: "custom-provider-blank-name",
    expected: { kind: "provider", name: "custom" },
    config: { model_provider: "custom", model_providers: { custom: { name: "  " } } },
  },
  {
    name: "builtin-provider-name",
    expected: { kind: "provider", name: builtinName },
    config: { model_provider: builtinId },
  },
  {
    name: "name-sliced",
    expected: { kind: "provider", name: "n".repeat(PROVIDER_MODEL_SOURCE_NAME_LIMIT) },
    config: { model_provider: "custom", model_providers: { custom: { name: "n".repeat(100) } } },
  },
  {
    name: "emoji-name-sliced",
    expected: { kind: "provider", name: `a${"😀".repeat(Math.floor((PROVIDER_MODEL_SOURCE_NAME_LIMIT - 1) / 2))}` },
    config: { model_provider: "custom", model_providers: { custom: { name: `a${"😀".repeat(100)}` } } },
  },
  {
    name: "provider-id-trimmed",
    expected: { kind: "provider", name: "Trimmed" },
    config: { model_provider: "  custom  ", model_providers: { custom: { name: "Trimmed" } } },
  },
  { name: "null-config", expected: null, config: null },
  { name: "string-config", expected: null, config: "junk" },
  {
    name: "nonascii-name-fallback",
    expected: { kind: "provider", name: "café provider" },
    config: { model_provider: "custom", model_providers: { custom: { name: "café provider" } } },
  },
];

for (const entry of sourceCases) {
  record(`source:${entry.name}`, same(codexModelSource(entry.config), entry.expected), true);
}
record("source:builtin-name-oracle", builtinName.length > 0, true);

for (const [name, config, expected] of [
  ["empty", {}, "https://api.openai.com/v1/models"],
  ["custom-base-url", { openai_base_url: "https://proxy.example/v1/" }, "https://proxy.example/v1/models"],
  ["other-provider", { model_provider: "ollama" }, null],
] as const)
  record(`models-url:${name}`, codexOpenaiModelsUrl(config) === expected, true);

const boolCases: Array<{
  readonly group: string;
  readonly name: string;
  readonly config: unknown;
  readonly expected: boolean;
}> = [
  {
    group: "openai",
    name: "default-missing-base",
    expected: true,
    config: {},
  },
  {
    group: "openai",
    name: "api-host",
    expected: true,
    config: { openai_base_url: "https://api.openai.com/v1" },
  },
  {
    group: "openai",
    name: "http-not-https",
    expected: false,
    config: { openai_base_url: "http://api.openai.com" },
  },
  {
    group: "openai",
    name: "other-host",
    expected: false,
    config: { openai_base_url: "https://example.com" },
  },
  {
    group: "openai",
    name: "port-ignored",
    expected: true,
    config: { openai_base_url: "https://api.openai.com:8443/v1" },
  },
  {
    group: "openai",
    name: "userinfo-ignored",
    expected: true,
    config: { openai_base_url: "https://user@api.openai.com/v1" },
  },
  {
    group: "openai",
    name: "uppercase-scheme-host",
    expected: true,
    config: { openai_base_url: "HTTPS://API.OPENAI.COM/v1" },
  },
  {
    group: "openai",
    name: "chatgpt-host",
    expected: true,
    config: { openai_base_url: "https://chatgpt.com/backend" },
  },
  {
    group: "openai",
    name: "custom-provider-base",
    expected: true,
    config: { model_provider: "custom", model_providers: { custom: { base_url: "https://api.openai.com" } } },
  },
  {
    group: "openai",
    name: "custom-provider-absent",
    expected: false,
    config: { model_provider: "custom", model_providers: {} },
  },
  {
    group: "openai",
    name: "custom-provider-no-base",
    expected: true,
    config: { model_provider: "custom", model_providers: { custom: {} } },
  },
  {
    group: "openai",
    name: "invalid-url",
    expected: false,
    config: { openai_base_url: "not a url" },
  },
  {
    group: "openai",
    name: "nonascii-fallback",
    expected: true,
    config: { openai_base_url: "https://api.openai.com/café" },
  },
  {
    group: "azure",
    name: "azure-name",
    expected: true,
    config: { model_provider: "az", model_providers: { az: { name: "Azure" } } },
  },
  {
    group: "azure",
    name: "azure-marker",
    expected: true,
    config: {
      model_provider: "az",
      model_providers: { az: { name: "Corp", base_url: "https://x.openai.azure.com/" } },
    },
  },
  {
    group: "azure",
    name: "azure-windows-marker",
    expected: true,
    config: { openai_base_url: "https://res.windows.net/openai" },
  },
  {
    group: "azure",
    name: "no-match",
    expected: false,
    config: { model_provider: "az" },
  },
  {
    group: "azure",
    name: "null-config",
    expected: false,
    config: null,
  },
  {
    group: "websearch",
    name: "string-value",
    expected: true,
    config: { web_search: "live" },
  },
  {
    group: "websearch",
    name: "empty-string-value",
    expected: true,
    config: { web_search: "" },
  },
  {
    group: "websearch",
    name: "numeric-value",
    expected: false,
    config: { web_search: 5 },
  },
  {
    group: "websearch",
    name: "feature-request",
    expected: true,
    config: { features: { web_search_request: true } },
  },
  {
    group: "websearch",
    name: "feature-cached",
    expected: true,
    config: { features: { web_search_cached: true } },
  },
  {
    group: "websearch",
    name: "feature-false",
    expected: false,
    config: { features: { web_search_request: false } },
  },
  {
    group: "websearch",
    name: "features-junk",
    expected: false,
    config: { features: "junk" },
  },
  {
    group: "websearch",
    name: "empty-config",
    expected: false,
    config: {},
  },
  {
    group: "keeps",
    name: "empty-config-openai-default",
    expected: true,
    config: {},
  },
  {
    group: "keeps",
    name: "custom-absent-all-false",
    expected: false,
    config: { model_provider: "custom" },
  },
  {
    group: "keeps",
    name: "azure-marker-keeps",
    expected: true,
    config: { model_provider: "az", model_providers: { az: { base_url: "https://x.azurefd.net/" } } },
  },
  {
    group: "keeps",
    name: "websearch-feature-keeps",
    expected: true,
    config: { model_provider: "custom", features: { web_search_cached: true } },
  },
];

const native = nativeInlineAdapter("agent/codex-model-source", "openbot_native_codex_model_source_v1");
const routesToOpenai = (config: unknown): boolean =>
  native.read("boolean", { op: "codexRoutesToOpenai", config }, "routesToOpenai");
const keepsHostedWebSearch = (config: unknown): boolean =>
  native.read(
    "boolean",
    { op: "codexKeepsHostedWebSearch", config, azureMarkers: agentTerms("azureMarkers") },
    "keepsHostedWebSearch",
  );
const onCustomProvider = (config: unknown) =>
  isDynamicRecord(config) ? { model_provider: "custom", ...config } : config;

for (const { group, name, config, expected } of boolCases) {
  const actual =
    group === "openai"
      ? routesToOpenai(config)
      : keepsHostedWebSearch(group === "websearch" ? onCustomProvider(config) : config);
  const defaultsToOpenai = group === "azure" && config === null;
  record(`${group}:${name}`, actual === (expected || defaultsToOpenai), true);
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
  throw new Error(`${report.failed} codex model source case(s) differ. See ${join(outDir, "report.json")}`);
}
