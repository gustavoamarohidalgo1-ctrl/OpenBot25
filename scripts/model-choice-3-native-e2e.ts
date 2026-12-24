import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { creationModelNative, startingChoiceNative } = nativeInlineAdapter("agent/model-choice", "openbot_native_model_choice_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "model-choice-3-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const creationCases: {
  name: string;
  fields: Parameters<typeof creationModelNative>[0];
  expectedCode: string;
  expectedIndex: number;
}[] = [
  {
    name: "both-undefined",
    fields: {
      bothUndefined: true,
      requestedDefined: false,
      foundIndex: -1,
      providerMismatch: false,
      defaultIndex: -1,
      firstProviderIndex: -1,
    },
    expectedCode: "none",
    expectedIndex: -1,
  },
  {
    name: "requested-found",
    fields: {
      bothUndefined: false,
      requestedDefined: true,
      foundIndex: 2,
      providerMismatch: false,
      defaultIndex: -1,
      firstProviderIndex: -1,
    },
    expectedCode: "choice",
    expectedIndex: 2,
  },
  {
    name: "requested-missing",
    fields: {
      bothUndefined: false,
      requestedDefined: true,
      foundIndex: -1,
      providerMismatch: false,
      defaultIndex: -1,
      firstProviderIndex: -1,
    },
    expectedCode: "unavailable",
    expectedIndex: -1,
  },
  {
    name: "requested-mismatch",
    fields: {
      bothUndefined: false,
      requestedDefined: true,
      foundIndex: 1,
      providerMismatch: true,
      defaultIndex: -1,
      firstProviderIndex: -1,
    },
    expectedCode: "mismatch",
    expectedIndex: 1,
  },
  {
    name: "provider-default",
    fields: {
      bothUndefined: false,
      requestedDefined: false,
      foundIndex: -1,
      providerMismatch: false,
      defaultIndex: 4,
      firstProviderIndex: 2,
    },
    expectedCode: "choice",
    expectedIndex: 4,
  },
  {
    name: "provider-first",
    fields: {
      bothUndefined: false,
      requestedDefined: false,
      foundIndex: -1,
      providerMismatch: false,
      defaultIndex: -1,
      firstProviderIndex: 2,
    },
    expectedCode: "choice",
    expectedIndex: 2,
  },
  {
    name: "provider-none",
    fields: {
      bothUndefined: false,
      requestedDefined: false,
      foundIndex: -1,
      providerMismatch: false,
      defaultIndex: -1,
      firstProviderIndex: -1,
    },
    expectedCode: "noModel",
    expectedIndex: -1,
  },
];
const results: CaseResult[] = [];
for (const entry of creationCases) {
  const native = creationModelNative(entry.fields);
  results.push({
    name: entry.name,
    pass: native?.code === entry.expectedCode && native?.index === entry.expectedIndex,
    nativeUsed: native !== undefined,
  });
}
const starting = startingChoiceNative({
  developmentIndex: -1,
  developmentStart: false,
  order: ["codex", "claude", "grok"],
  available: [false, true, true],
  modelIndexes: [3, 1, 0],
});
results.push({
  name: "starting-choice",
  pass: starting?.code === "choice" && starting?.position === 0 && starting?.index === 3,
  nativeUsed: starting !== undefined,
});
const dev = startingChoiceNative({
  developmentIndex: 2,
  developmentStart: true,
  order: ["codex"],
  available: [true],
  modelIndexes: [2],
});
results.push({
  name: "starting-development",
  pass: dev?.code === "development" && dev?.index === 2,
  nativeUsed: dev !== undefined,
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
  throw new Error(`${report.failed} model choice 3 case(s) differ. See ${join(outDir, "report.json")}`);
}
