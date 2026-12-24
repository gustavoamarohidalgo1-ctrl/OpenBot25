import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { AGENT_REASONING_EFFORTS, type AgentModelOption, OPENCODE_RECOMMENDED_FREE_MODELS } from "@openbot/contracts/ipc";
import { FALLBACK_MODELS, claudeModelName, serviceTierFields } from "../src/backend/agent/provider-models";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { createNativeRequest, nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("agent/provider-models", "openbot_native_provider_models_v1");
const providerModelsOps = callNative.required;
const providerServiceTiersNative = (input: NativeRecord<"ProviderServiceTiersInput">) =>
  callNative<NativeRecord<"ProviderServiceTiersNative">>({ op: "serviceTiers", ...input });

function providerModelRankNative(
  isFree: boolean,
  place: number,
  recommended: number,
  idLower: string,
): number | undefined {
  if (typeof isFree !== "boolean" || typeof idLower !== "string") return undefined;
  if (!Number.isSafeInteger(place) || !Number.isSafeInteger(recommended) || recommended < 0) return undefined;
  const result = callNative({ op: "modelRank", isFree, place, recommended, id: idLower });
  return typeof result?.rank === "number" && Number.isSafeInteger(result.rank) && result.rank >= 0
    ? result.rank
    : undefined;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-models-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

record(
  "thinking:pairs-first",
  JSON.stringify(providerModelsOps.providerThinkingOrderNative(["a", "a,thinking", "b", "b,thinking", "c"])) ===
    JSON.stringify(["a,thinking", "a", "b,thinking", "b", "c"]),
  true,
);
record(
  "thinking:missing-variant",
  JSON.stringify(providerModelsOps.providerThinkingOrderNative(["x", "y"])) === '["x","y"]',
  true,
);
record(
  "thinking:thinking-listed-first",
  JSON.stringify(providerModelsOps.providerThinkingOrderNative(["a,thinking", "a"])) === '["a,thinking","a"]',
  true,
);
record(
  "thinking:duplicates-placed-once",
  JSON.stringify(providerModelsOps.providerThinkingOrderNative(["a", "a", "a,thinking"])) ===
    JSON.stringify(["a,thinking", "a"]),
  true,
);

record("rank:free-place0", providerModelRankNative(true, 0, 3, "opencode/beam-free") === 0, true);
record("rank:free-place2", providerModelRankNative(true, 2, 3, "opencode/glm-5.3-flash-free") === 2, true);
record("rank:free-unlisted", providerModelRankNative(true, -1, 3, "custom/free-model") === 3, true);
record("rank:paid-opencode", providerModelRankNative(false, -1, 3, "opencode/paid-model") === 4, true);
record("rank:paid-opencode-go", providerModelRankNative(false, -1, 3, "opencode-go/paid-model") === 4, true);
record("rank:paid-other", providerModelRankNative(false, -1, 3, "anthropic/claude-x") === 5, true);
{

}

function compareIs(left: string, right: string, expected: number): boolean {
  return providerModelsOps.providerCompareVersionsNative(left, right) === expected;
}

record("compare:higher-right", compareIs("Model 2", "Model 10", 8), true);
record("compare:higher-left", compareIs("Model 10", "Model 2", -8), true);
record("compare:dotted", compareIs("Model 1.2.3", "Model 1.2.10", 7), true);
record("compare:equal-padding", compareIs("Model 1.2", "Model 1.2.0", 0), true);
record("compare:left-missing", compareIs("NoVersion", "Model 3", 1), true);
record("compare:right-missing", compareIs("Model 3", "NoVersion", -1), true);
record("compare:both-missing", compareIs("Alpha", "Beta", 0), true);
record("compare:suffix-blocked", compareIs("Model 4k", "Model 3", 1), true);
record("compare:suffix-word-boundary", compareIs("Model 4K-Pro", "Model 3", 1), true);
record("compare:suffix-not-boundary", compareIs("Model 4k9", "Model 9", 5), true);
record("compare:embedded", compareIs("gpt-5.4-mini", "gpt-5.10-mini", 6), true);
record("compare:attached-number", compareIs("model1.2.3", "model1.2.10", 7), true);

{

  

}

record("claude:plain", providerModelsOps.providerClaudeNameNative("claude-sonnet-4-5") === "Claude Sonnet 4.5", true);
record(
  "claude:variant",
  providerModelsOps.providerClaudeNameNative("claude-sonnet-4-5[1m]") === "Claude Sonnet 4.5 (1M context)",
  true,
);
record(
  "claude:dated-filtered",
  providerModelsOps.providerClaudeNameNative("claude-opus-4-1-20250805") === "Claude Opus 4.1",
  true,
);
record(
  "claude:number-family-null",
  providerModelsOps.providerClaudeNameNative("claude-3-5-sonnet-20241022") === null,
  true,
);
record("claude:other-provider-null", providerModelsOps.providerClaudeNameNative("gpt-5") === null, true);
record("claude:no-version-null", providerModelsOps.providerClaudeNameNative("claude-sonnet") === null, true);
record("claude:bad-version-null", providerModelsOps.providerClaudeNameNative("claude-sonnet-4-x") === null, true);
record(
  "claude:uppercase-input",
  providerModelsOps.providerClaudeNameNative("CLAUDE-Sonnet-4-5") === "Claude Sonnet 4.5",
  true,
);
record("claude:wired", claudeModelName("claude-sonnet-4-5[1m]") === "Claude Sonnet 4.5 (1M context)", true);

record(
  "tiers:named-both",
  JSON.stringify(
    providerServiceTiersNative({
      namedFast: "tier-fast-1",
      hasFast: false,
      namedUltrafast: "tier-ultra-1",
      limit: 100,
    }),
  ) === '{"fast":"tier-fast-1","ultrafast":"tier-ultra-1"}',
  true,
);
record(
  "tiers:listed-fast",
  JSON.stringify(providerServiceTiersNative({ namedFast: null, hasFast: true, namedUltrafast: null, limit: 100 })) ===
    '{"fast":"fast","ultrafast":null}',
  true,
);
record(
  "tiers:none",
  JSON.stringify(providerServiceTiersNative({ namedFast: null, hasFast: false, namedUltrafast: null, limit: 100 })) ===
    '{"fast":null,"ultrafast":null}',
  true,
);
record(
  "tiers:fast-too-long-clears",
  JSON.stringify(
    providerServiceTiersNative({ namedFast: "toolongvalue", hasFast: false, namedUltrafast: "ultra", limit: 4 }),
  ) === '{"fast":null,"ultrafast":null}',
  true,
);
record(
  "tiers:ultra-too-long-dropped",
  JSON.stringify(
    providerServiceTiersNative({ namedFast: "fast1", hasFast: false, namedUltrafast: "ultra-toolong", limit: 6 }),
  ) === '{"fast":"fast1","ultrafast":null}',
  true,
);
record(
  "tiers:wired-named",
  JSON.stringify(
    serviceTierFields({
      serviceTiers: [
        { id: "tier-fast", name: " Fast " },
        { id: "tier-ultra", name: "ULTRAFAST" },
      ],
      additionalSpeedTiers: [],
    }),
  ) === '{"fastServiceTier":"tier-fast","ultrafastServiceTier":"tier-ultra"}',
  true,
);
record(
  "tiers:wired-listed-fast",
  JSON.stringify(serviceTierFields({ additionalSpeedTiers: ["fast"] })) === '{"fastServiceTier":"fast"}',
  true,
);
record(
  "tiers:wired-over-limit",
  JSON.stringify(
    serviceTierFields({ serviceTiers: [{ id: "t".repeat(INPUT_LIMITS.serviceTier + 1), name: "fast" }] }),
  ) === "{}",
  true,
);

record("nonascii:wired-claude-null", claudeModelName("claude-sonné-4") === null, false);

function catalogModels(provider: string, servers: ReadonlyArray<readonly [string, string]>, thinkingVariantFirst = false) {
  const read = createNativeRequest("openbot_model_catalog", "utf8_growing").read<{ models: AgentModelOption[] }>("record", {
    op: "readModels",
    nameLimit: INPUT_LIMITS.modelName,
    reasoningEfforts: AGENT_REASONING_EFFORTS,
    opencodeRecommended: OPENCODE_RECOMMENDED_FREE_MODELS,
    opencodeFreeIds: ["opencode/big-pickle"],
    provider,
    providerLabel: provider,
    fallbacks: FALLBACK_MODELS,
    ownOrder: thinkingVariantFirst,
    thinkingVariantFirst,
    keyModels: [],
    servers: servers.map(([model, displayName]) => ({ model, displayName, supportedReasoningEfforts: [] })),
  });
  return read?.models ?? [];
}

const modelIds = (models: readonly AgentModelOption[]) => models.map((model) => model.id).join(" ");
record("display:wired-limit", catalogModels("codex", [["long", "x".repeat(200)]])[0]?.name === "x".repeat(160), true);
record(
  "rank:wired-order",
  modelIds(
    catalogModels("opencode", [
      ["opencode/paid-model", "Paid"],
      ["custom/free-model", "Something Free"],
      ["opencode/big-pickle", "Big Pickle"],
      ["opencode/beam-free", "Beam Free"],
    ]),
  ) === "opencode/beam-free opencode/big-pickle custom/free-model opencode/paid-model",
  true,
);
record(
  "thinking:wired",
  modelIds(catalogModels("cursor", [["a", "Same 1"], ["a,thinking", "Same 1"], ["b", "Next"]], true)) === "a,thinking a b",
  true,
);
record("compare:wired", modelIds(catalogModels("cursor", [["a", "Model 2"], ["b", "Model 10"], ["c", "Other 1"]])) === "b a c", true);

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
  throw new Error(`${report.failed} provider models case(s) differ. See ${join(outDir, "report.json")}`);
}
