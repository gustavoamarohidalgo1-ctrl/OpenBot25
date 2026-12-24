import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";


import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const providerRuntimeOps = nativeInlineAdapter(
  "agent/provider-runtime",
  "openbot_native_provider_runtime_v1",
  "OPENBOT_PROVIDER_RUNTIME_DISABLED",
).api;
const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const onlyRequesterNative = nativeInlineAdapter("agent/client-browser-tools","openbot_native_client_browser_tools_v1").api.onlyRequesterNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentyfive-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(results, "sign-in-missing", providerRuntimeOps.signInMissingWorkspaceNative(true), true);
push(results, "sign-in-missing-no", providerRuntimeOps.signInMissingWorkspaceNative(false), false);
push(results, "only-requester", onlyRequesterNative(1, "person-1"), ["person-1"]);
push(results, "only-requester-two", onlyRequesterNative(2, "person-1"), []);
push(
  results,
  "local-question-secret",
  attentionRegistryOps.localQuestionNeedsOpenBotNative({ isSecret: true, idDiffers: false, optionsDiffer: false }),
  true,
);
push(
  results,
  "local-question-plain",
  attentionRegistryOps.localQuestionNeedsOpenBotNative({ isSecret: false, idDiffers: false, optionsDiffer: false }),
  false,
);

push(
  results,
  "user-config-media",
  opencodeConfigOps.openCodeUserConfigHasMediaSetupNative([
    { present: false, hasMedia: false },
    { present: true, hasMedia: true },
  ]),
  true,
);
push(
  results,
  "user-config-media-none",
  opencodeConfigOps.openCodeUserConfigHasMediaSetupNative([{ present: true, hasMedia: false }]),
  false,
);

push(
  results,
  "claude-agent-environment",
  bridgeValue({
    op: "providerCliLogic.claudeAgentEnvironment",
    ttlOneHour: true,
    compactWindow: "200k",
    baseEnv: { A: "1" },
    providerVars: { B: "2" },
    ownKey: "sk-own",
  }),
  {
    ENABLE_PROMPT_CACHING_1H: "1",
    CLAUDE_CODE_AUTO_COMPACT_WINDOW: "200k",
    A: "1",
    B: "2",
    ANTHROPIC_API_KEY: "sk-own",
  },
);

push(
  results,
  "claude-agent-environment-plain",
  bridgeValue({
    op: "providerCliLogic.claudeAgentEnvironment",
    ttlOneHour: false,
    compactWindow: null,
    baseEnv: { A: "1" },
    providerVars: {},
    ownKey: null,
  }),
  { A: "1" },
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
  throw new Error(`${report.failed} misc sweep twentyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
