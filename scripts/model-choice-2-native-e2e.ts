import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { builtInDefaultNative, modelUnavailableNative } = nativeInlineAdapter("agent/model-choice", "openbot_native_model_choice_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "model-choice-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const unavailableCases: {
  name: string;
  fields: Parameters<typeof modelUnavailableNative>[0];
  expected: string;
}[] = [
  {
    name: "no-provider",
    fields: { providerDefined: false, rowState: null, listed: false, hasLastError: false },
    expected: "modelUnavailable",
  },
  {
    name: "signed-out",
    fields: { providerDefined: true, rowState: "signed_out", listed: false, hasLastError: false },
    expected: "notReady",
  },
  {
    name: "missing-row",
    fields: { providerDefined: true, rowState: null, listed: false, hasLastError: false },
    expected: "notReady",
  },
  {
    name: "listed",
    fields: { providerDefined: true, rowState: "available", listed: true, hasLastError: false },
    expected: "notInList",
  },
  {
    name: "empty-with-error",
    fields: { providerDefined: true, rowState: "available", listed: false, hasLastError: true },
    expected: "listEmpty",
  },
  {
    name: "empty-no-error",
    fields: { providerDefined: true, rowState: "available", listed: false, hasLastError: false },
    expected: "listEmptyNoError",
  },
];
const results: CaseResult[] = [];
for (const entry of unavailableCases) {
  const native = modelUnavailableNative(entry.fields);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}
results.push({
  name: "built-in-default",
  pass:
    builtInDefaultNative("codex", null, "codex") === true && builtInDefaultNative("codex", "gpt-5", "codex") === false,
  nativeUsed: builtInDefaultNative("codex", null, "codex") !== undefined,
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
  throw new Error(`${report.failed} model choice 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
