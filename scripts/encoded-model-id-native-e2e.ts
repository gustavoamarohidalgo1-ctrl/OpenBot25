import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { encodedModelId, providerModelValue, providerModelValueAfterProvider } from "../src/backend/encoded-model-id";

const outDir = join(import.meta.dir, "..", ".openbot-build", "encoded-model-id-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, actual: string, expected: string): void {
  results.push({ name, pass: actual === expected });
}

function decoded(model: string): string {
  return model.startsWith("b64:") ? Buffer.from(model.slice(4), "base64url").toString("utf8") : model;
}

function enc(value: string): string {
  return `b64:${Buffer.from(value, "utf8").toString("base64url")}`;
}

function decodedAfterProvider(model: string): string {
  const start = model.indexOf("/") + 1;
  return `${model.slice(0, start)}${decoded(model.slice(start))}`;
}

const providerValueCases: readonly string[] = [
  "gpt-5",
  enc("model/x"),
  enc("café ☕"),
  "b64:",
  "plain/model",
  enc(""),
  enc("a+b/c=d"),
  "b64:ab!c d",
  "b64:YQ==Yg==",
  "b64:=bad",
  "b64:YWJj\u5341ZGVm",
  "b64:YWéJj",
  "b64:🌔YWJj",
  "b64:4piV4p",
  "b64:77u/YQ",
  "b64:7aCA",
  "b64:/w",
];
for (const [index, model] of providerValueCases.entries()) {
  compare(`provider-value-${index}`, providerModelValue(model), decoded(model));
}

const afterProviderCases: readonly string[] = [
  `openai/${enc("gpt 5")}`,
  "openai/plain",
  "noslash",
  enc("whole"),
  `openai/${enc("café")}`,
  "a/b/c",
  "openai/b64:ab!c d",
  "openai/b64:/w",
];
for (const [index, model] of afterProviderCases.entries()) {
  compare(`provider-after-${index}`, providerModelValueAfterProvider(model), decodedAfterProvider(model));
}

results.push({
  name: "direct-encoded-id",
  pass:
    encodedModelId("openai/", "gpt-5") === "openai/gpt-5" &&
    encodedModelId("openai/", "gpt 5") === `openai/${enc("gpt 5")}` &&
    encodedModelId("", "b64:already") === enc("b64:already"),
});
results.push({
  name: "direct-provider-value",
  pass: providerModelValue(enc("model/x")) === "model/x" && providerModelValue("plain") === "plain",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} encoded-model-id case(s) differ. See ${join(outDir, "report.json")}`);
}
