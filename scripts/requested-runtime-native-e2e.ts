import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "requested-runtime-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

const model = {
  provider: "codex",
  id: "gpt-x",
  supportedReasoningEfforts: ["low", "high"],
  defaultReasoningEffort: "low",
};
const requestedRuntime = (a: object, r: object, m: readonly object[]) =>
  bridgeValue(JSON.parse(JSON.stringify({ op: "agentToolsLogic.requestedRuntime", a, r, m, s: [] })));

check(
  "runtime-kept-effort",
  requestedRuntime(
    {
      provider: "codex",
      model: "gpt-old",
      reasoningEffort: "medium",
      pendingRuntime: { provider: "codex", reasoningEffort: "high" },
    },
    { provider: "codex", model: "gpt-x" },
    [model],
  ),
  { result: { provider: "codex", model: "gpt-x", reasoningEffort: "high" } },
);
check(
  "effort-ok",
  requestedRuntime(
    { provider: "codex", model: "gpt-x", reasoningEffort: "medium" },
    { reasoningEffort: "high" },
    [{ ...model, supportedReasoningEfforts: ["high"] }],
  ),
  { result: { reasoningEffort: "high" } },
);
const missing = requestedRuntime(
  { provider: "codex", model: "gpt-x", reasoningEffort: "medium" },
  { reasoningEffort: "high" },
  [],
);
check("model-not-listed", JSON.stringify(missing).includes('"error":"modelNotListed"'), true);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} case(s) differ. See ${join(outDir, "report.json")}`);
}
