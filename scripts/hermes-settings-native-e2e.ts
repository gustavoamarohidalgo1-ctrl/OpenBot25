import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeLibrary } from "../src/backend/native-request";
const callNative = nativeLibrary("hermes-settings");
const unsetAgentSettingsNative = (user: unknown) => callNative({ op: "unsetAgent", user })?.value;

const outDir = join(import.meta.dir, "..", ".openbot-build", "hermes-settings-native-e2e");
mkdirSync(outDir, { recursive: true });

interface HermesAgentSettings {
  coding_context?: "focus";
  disabled_toolsets?: string[];
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function oracle(user: unknown): HermesAgentSettings | null {
  if (!isDynamicRecord(user)) return null;
  const agent = user.agent ?? {};
  if (!isDynamicRecord(agent)) return null;
  return {
    ...("coding_context" in agent ? {} : { coding_context: "focus" as const }),
    ...("disabled_toolsets" in agent ? {} : { disabled_toolsets: ["browser"] }),
  };
}

const cases: unknown[] = [
  {},
  { agent: {} },
  { agent: { coding_context: "auto" } },
  { agent: { disabled_toolsets: [] } },
  { agent: { coding_context: "off", disabled_toolsets: ["x"] } },
  { agent: null },
  { agent: "x" },
  { agent: [] },
  "str",
  [],
  42,
  { other: 1 },
  { nombre: "José 😀", agent: { system_prompt: "“¿Qué tal?”\u00a0cafe\u0301", coding_context: "sí" } },
  { agent: { canción: ["ñ"] } },
  "canción",
];

delete process.env.OPENBOT_HERMES_SETTINGS_DISABLED;
for (const [index, user] of cases.entries()) {
  const native = unsetAgentSettingsNative(user);
  results.push({
    name: `unset-agent-${index}`,
    pass: native !== undefined && JSON.stringify(native) === JSON.stringify(oracle(user)),
  });
}

results.push({
  name: "direct-order",
  pass: JSON.stringify(unsetAgentSettingsNative({})) === '{"coding_context":"focus","disabled_toolsets":["browser"]}',
});
process.env.OPENBOT_HERMES_SETTINGS_DISABLED = "1";
results.push({
  name: "direct-disabled-undefined",
  pass: unsetAgentSettingsNative({}) === undefined,
});
delete process.env.OPENBOT_HERMES_SETTINGS_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} hermes-settings case(s) differ. See ${join(outDir, "report.json")}`);
}
