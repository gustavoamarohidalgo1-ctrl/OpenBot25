import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { isDynamicToolNamespace, withStartModels } from "../src/backend/acp-shared";
import { nativeAdapter } from "../src/backend/native-request";
const refuses = (run: () => unknown): boolean => {
  try {
    run();
    return false;
  } catch {
    return true;
  }
};
const { isDynamicToolNamespaceNative, withStartModelsNative } = nativeAdapter("acp-shared").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "acp-shared-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown, expected: unknown): void {
  results.push({ name, pass: JSON.stringify(run()) === JSON.stringify(expected) });
}

const withCases: unknown[] = [
  {},
  { a: 1 },
  { openbotStartModels: false },
  { openbotStartModels: true, other: "x" },
  null,
  "str",
  [1, 2],
  42,
  { nested: { list: [1, { deep: true }] } },
  undefined,
];
for (const [index, params] of withCases.entries()) {
  compare(`with-start-${index}`, () => withStartModels(params), {
    ...(isDynamicRecord(params) ? params : {}),
    openbotStartModels: true,
  });
}

const namespaceCases: unknown[] = [
  { type: "namespace", name: "ns", tools: [{ type: "function", name: "f", inputSchema: { type: "object" } }] },
  { type: "namespace", name: "ns", tools: [] },
  { type: "namespace", name: "ns", tools: [{ type: "function", name: "f" }] },
  { type: "namespace", name: "ns", tools: [{ type: "function", name: "f", inputSchema: [] }] },
  { type: "namespace", name: 3, tools: [] },
  { type: "other", name: "ns", tools: [] },
  { type: "namespace", name: "ns", tools: "nope" },
  { type: "namespace", name: "ns", tools: [{ type: "other", name: "f", inputSchema: {} }] },
  null,
  "namespace",
];
for (const [index, value] of namespaceCases.entries()) {
  compare(`tool-namespace-${index}`, () => isDynamicToolNamespace(value), index < 2);
}

delete process.env.OPENBOT_ACP_SHARED_DISABLED;
results.push({
  name: "direct-facades",
  pass:
    JSON.stringify(withStartModelsNative({ a: 1 })) === '{"a":1,"openbotStartModels":true}' &&
    JSON.stringify(withStartModelsNative(null)) === '{"openbotStartModels":true}' &&
    isDynamicToolNamespaceNative(namespaceCases[0]) === true &&
    isDynamicToolNamespaceNative(namespaceCases[2]) === false,
});
process.env.OPENBOT_ACP_SHARED_DISABLED = "1";
results.push({
  name: "direct-disabled-undefined",
  pass: refuses(() => withStartModelsNative({})) && refuses(() => isDynamicToolNamespaceNative(null)),
});
delete process.env.OPENBOT_ACP_SHARED_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} acp-shared case(s) differ. See ${join(outDir, "report.json")}`);
}
