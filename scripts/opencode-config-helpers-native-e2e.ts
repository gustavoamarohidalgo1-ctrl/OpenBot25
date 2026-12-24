import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { CustomProviderModel } from "@openbot/contracts/ipc";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { requireNative } from "../src/backend/native-request";
import {
  type CustomProviderConfig,
  isMistralApi,
  modelEntry,
  openCodeModelName,
  openCodeSignInMessage,
} from "../src/backend/opencode-config";
import { operations as engineOperations } from "../src/backend/opencode-config-native";
import type { OpenCodeNativeProviderEntry, OpenCodeProviderEntry } from "../src/backend/opencode-config-types";

const opencodeConfigC = (a: string): boolean => requireNative(engineOperations.isGroqApiNative(a));

const opencodeConfigD = (a: OpenCodeProviderEntry, b: boolean): OpenCodeNativeProviderEntry => requireNative(engineOperations.nativeProviderEntryNative.document<OpenCodeNativeProviderEntry>("json", a, b));

const opencodeConfigW = (a: CustomProviderConfig): boolean => requireNative(engineOperations.usesResponsesApiNative(a));

const isGroqApi = opencodeConfigC;

const nativeProviderEntry = opencodeConfigD;

const usesResponsesApi = opencodeConfigW;

const opencodeConfigOps = engineOperations;

type OpenCodeModelEntry = NativeRecord<"OpenCodeModelEntry">;
type OpenCodeNativeModelEntry = NativeRecord<"OpenCodeNativeModelEntry">;
function nativeModelEntry(entry: OpenCodeModelEntry): OpenCodeNativeModelEntry {
  const native = opencodeConfigOps.nativeModelEntryNative.document<OpenCodeNativeModelEntry>("json", entry);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "opencode-config-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

const model: CustomProviderModel = {
  id: "gpt-x",
  name: "GPT X",
  contextWindow: 128000,
  reasoningEfforts: ["low", "high"],
  inputs: ["image"],
};
push(results, "model-entry", parsed(opencodeConfigOps.modelEntryNative(model, false)), modelEntry(model, false));
push(
  results,
  "model-entry-plain",
  parsed(opencodeConfigOps.modelEntryNative({ id: "plain", name: "Plain" }, true)),
  modelEntry({ id: "plain", name: "Plain" }, true),
);

const entry = {
  id: "gpt-x",
  name: "GPT X",
  limit: { context: 128000, output: 16384 },
  modalities: { input: ["text", "image"], output: ["text"] },
  variants: { low: { reasoningEffort: "low" }, high: { reasoningEffort: "high" } },
};
push(results, "native-model-entry", parsed(opencodeConfigOps.nativeModelEntryNative(entry)), nativeModelEntry(entry));

const providerEntry = {
  npm: "@ai-sdk/openai-compatible",
  name: "Custom",
  options: {
    baseURL: "https://api.example.com/v1",
    headerTimeout: 5000,
    chunkTimeout: 5000,
    apiKey: "secret-key",
    headers: { "x-team": "blue" },
  },
  models: { "gpt-x": entry },
};
push(
  results,
  "native-provider-entry",
  parsed(opencodeConfigOps.nativeProviderEntryNative(providerEntry, false)),
  nativeProviderEntry(providerEntry, false),
);
push(
  results,
  "native-provider-entry-groq",
  parsed(opencodeConfigOps.nativeProviderEntryNative(providerEntry, true)),
  nativeProviderEntry(providerEntry, true),
);

const openaiProvider: CustomProviderConfig = {
  id: "p1",
  name: "P1",
  baseUrl: "https://api.openai.com/v1",
  apiKey: "key",
  headers: [],
  models: [],
};
const azureProvider: CustomProviderConfig = {
  ...openaiProvider,
  baseUrl: "https://res.openai.azure.com/openai/v1/",
};
push(
  results,
  "uses-responses-openai",
  opencodeConfigOps.usesResponsesApiNative(openaiProvider),
  usesResponsesApi(openaiProvider),
);
push(
  results,
  "uses-responses-azure",
  opencodeConfigOps.usesResponsesApiNative(azureProvider),
  usesResponsesApi(azureProvider),
);
push(
  results,
  "uses-responses-no-key",
  opencodeConfigOps.usesResponsesApiNative({ ...openaiProvider, apiKey: "" }),
  usesResponsesApi({ ...openaiProvider, apiKey: "" }),
);
push(
  results,
  "is-mistral",
  opencodeConfigOps.isMistralApiNative("https://api.mistral.ai/v1"),
  isMistralApi("https://api.mistral.ai/v1"),
);
push(
  results,
  "is-groq",
  opencodeConfigOps.isGroqApiNative("https://api.groq.com/openai/v1"),
  isGroqApi("https://api.groq.com/openai/v1"),
);
push(
  results,
  "is-groq-false",
  opencodeConfigOps.isGroqApiNative("https://example.com"),
  isGroqApi("https://example.com"),
);

const source = (): CustomProviderConfig[] => [
  {
    id: "acme",
    name: "Acme AI",
    baseUrl: "https://api.acme.example/v1",
    apiKey: null,
    models: [],
    headers: [],
  },
];
push(results, "model-name-custom", openCodeModelName("acme/gpt-x", "acme/gpt-x", source), "Acme AI/gpt-x");
push(
  results,
  "model-name-builtin",
  openCodeModelName("opencode-go/big", "opencode-go/big", () => []),
  "OpenCode Go/big",
);
push(results, "model-name-plain", openCodeModelName("gpt-x", "GPT X", source), "GPT X");
push(
  results,
  "model-name-unknown-provider",
  openCodeModelName("missing/gpt-x", "missing/gpt-x", source),
  "missing/gpt-x",
);
push(results, "model-name-name-mismatch", openCodeModelName("acme/gpt-x", "other/gpt-x", source), "other/gpt-x");

const anthropicCases: Array<{ name: string; baseUrl: string; expected: string | null }> = [
  { name: "anthropic-base", baseUrl: "https://api.anthropic.com/v1", expected: "https://api.anthropic.com/v1" },
  { name: "anthropic-path", baseUrl: "https://api.anthropic.com/some/path", expected: "https://api.anthropic.com/v1" },
  { name: "anthropic-query", baseUrl: "https://api.anthropic.com?x=1", expected: "https://api.anthropic.com/v1" },
  { name: "anthropic-uppercase", baseUrl: "HTTPS://API.Anthropic.Com/v1", expected: "https://api.anthropic.com/v1" },
  {
    name: "anthropic-port",
    baseUrl: "https://api.anthropic.com:8443/x",
    expected: "https://api.anthropic.com:8443/v1",
  },
  {
    name: "anthropic-default-port",
    baseUrl: "https://api.anthropic.com:443/x",
    expected: "https://api.anthropic.com/v1",
  },
  {
    name: "anthropic-userinfo",
    baseUrl: "https://user:pass@api.anthropic.com/x",
    expected: "https://api.anthropic.com/v1",
  },
  { name: "anthropic-http", baseUrl: "http://api.anthropic.com/v1", expected: null },
  { name: "anthropic-other-host", baseUrl: "https://api.anthropic.com.evil.example/v1", expected: null },
  { name: "anthropic-subdomain", baseUrl: "https://sub.api.anthropic.com/v1", expected: null },
  { name: "anthropic-invalid-port", baseUrl: "https://api.anthropic.com:abc/", expected: null },
  { name: "anthropic-large-port", baseUrl: "https://api.anthropic.com:99999/", expected: null },
  { name: "anthropic-not-url", baseUrl: "not a url", expected: null },
];
for (const entry of anthropicCases) {
  push(results, entry.name, opencodeConfigOps.anthropicBaseUrlNative({ baseUrl: entry.baseUrl }), entry.expected);
}
push(
  results,
  "sign-in-zero",
  openCodeSignInMessage(0),
  "OpenCode listed no model. Add an OpenCode Go key to continue.",
);
push(
  results,
  "sign-in-custom",
  openCodeSignInMessage(2),
  "OpenCode could not start a session. Check your custom provider's base URL and API key, or add an OpenCode Go key if you also use OpenCode's own models.",
);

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
  throw new Error(`${report.failed} opencode config helper case(s) differ. See ${join(outDir, "report.json")}`);
}
