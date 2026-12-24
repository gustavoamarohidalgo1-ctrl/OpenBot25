import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { endpointPayloadNative } = nativeInlineAdapter("pi-endpoints", "openbot_native_pi_endpoints_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-endpoint-payload-native-e2e");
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
  endpointPayloadNative({
    endpoint: {
      id: "p1",
      name: "Mine",
      apiKey: "key-1",
      headers: [{ name: "X-A", value: "1" }],
      models: [{ id: "m1", name: "One", reasoningEfforts: ["low"], inputs: ["image"] }],
    },
    piApi: { api: "openai-completions", baseUrl: "https://example.com/v1" },
    maxTokens: [4096],
    defaultContextWindow: 128000,
  }),
);
const models = isDynamicRecord(native) && Array.isArray(native.models) ? native.models : undefined;
const firstModel = isDynamicRecord(models?.[0]) ? models[0] : undefined;
results.push({
  name: "endpoint-payload",
  pass:
    isDynamicRecord(native) &&
    native.authHeader === true &&
    isDynamicRecord(native.headers) &&
    firstModel?.contextWindow === 128000 &&
    firstModel?.maxTokens === 4096 &&
    isDynamicRecord(firstModel?.thinkingLevelMap),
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
  throw new Error(`${report.failed} pi endpoint payload case(s) differ. See ${join(outDir, "report.json")}`);
}
