import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

type Input = NativeRecord<"OpencodeAgentDefaultsDefaultsEnvDecisionInput">;

const { defaultsEnvDecisionNative } = nativeAdapter("opencode-defaults-env").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "opencode-defaults-env-native-e2e");

const base: Input = {
  hasStateDir: true,
  hasConfigEnv: false,
  rulesPresent: true,
  ruleLayerNull: false,
  secondMajor: true,
  asksBeforeChanges: false,
};
const nothing = { returnEmpty: true, fileChoice: "none" };

const cases: { name: string; input: Input; expected: { returnEmpty: boolean; fileChoice: string } }[] = [
  { name: "no-state-dir", input: { ...base, hasStateDir: false }, expected: nothing },
  { name: "user-config-env", input: { ...base, hasConfigEnv: true }, expected: nothing },
  {
    name: "second-major-rules",
    input: { ...base, ruleLayerNull: true, asksBeforeChanges: true },
    expected: { returnEmpty: false, fileChoice: "approval" },
  },
  {
    name: "second-major-confined",
    input: { ...base, ruleLayerNull: true },
    expected: { returnEmpty: false, fileChoice: "default" },
  },
  {
    name: "first-major-layer",
    input: { ...base, secondMajor: false },
    expected: { returnEmpty: false, fileChoice: "default" },
  },
  { name: "first-major-no-layer", input: { ...base, secondMajor: false, ruleLayerNull: true }, expected: nothing },
  {
    name: "no-rules",
    input: { ...base, rulesPresent: false, ruleLayerNull: true, secondMajor: false },
    expected: nothing,
  },
];

const results = cases.map(({ name, input, expected }) => {
  const actual = defaultsEnvDecisionNative(input);
  return { name, expected, actual, pass: isDeepStrictEqual(actual, expected) };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed })}\n`);
if (failed > 0) {
  throw new Error(`${failed} opencode-defaults-env-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
