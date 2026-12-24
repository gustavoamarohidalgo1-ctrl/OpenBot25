import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-entry-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  opencodeConfigOps.providerEntryNative({
    provider: {
      id: "prov",
      name: "Mine",
      baseUrl: "https://api.example.com/v1",
      apiKey: "secret",
      headers: [{ name: "X-Test", value: "1" }],
      models: [],
    },
    anthropic: null,
    usesResponses: true,
    anthropicNpm: "@ai-sdk/anthropic",
    openaiNpm: "@ai-sdk/openai",
    compatibleNpm: "@ai-sdk/openai-compatible",
    silenceMs: 1800000,
    modelEntries: [{ key: "m1", id: "m1", entry: { name: "Model One" } }],
  }),
);
const options = isDynamicRecord(native) && isDynamicRecord(native.options) ? native.options : undefined;
results.push({
  name: "provider-entry",
  pass:
    isDynamicRecord(native) &&
    native.npm === "@ai-sdk/openai" &&
    native.name === "Mine" &&
    options?.baseURL === "https://api.example.com/v1" &&
    options?.apiKey === "secret" &&
    isDynamicRecord(native.models) &&
    isDynamicRecord(native.models.m1),
  nativeUsed: native !== undefined,
});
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
  throw new Error(`${report.failed} provider entry case(s) differ. See ${join(outDir, "report.json")}`);
}
