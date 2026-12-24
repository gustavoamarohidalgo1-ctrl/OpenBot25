import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import {
  AGENT_REASONING_EFFORTS,
  type AgentModelOption,
  isAgentModelOption,
  OPENCODE_RECOMMENDED_FREE_MODELS,
} from "@openbot/contracts/ipc";
import { FALLBACK_MODELS } from "../src/backend/agent/provider-models";
import { createNativeRequest } from "../src/backend/native-request";

const catalog = createNativeRequest("openbot_model_catalog", "utf8_growing");
const readModels = (input: object) =>
  catalog.read<{ models: AgentModelOption[]; listed: number }>("record", {
    op: "readModels",
    nameLimit: 160,
    reasoningEfforts: AGENT_REASONING_EFFORTS,
    opencodeRecommended: OPENCODE_RECOMMENDED_FREE_MODELS,
    opencodeFreeIds: ["opencode/big-pickle"],
    ...input,
  });

const outDir = join(import.meta.dir, "..", ".openbot-build", "model-catalog-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

interface ListedServer {
  readonly model: string;
  readonly hidden?: boolean;
  readonly upgrade?: string;
}

interface ListingCase {
  readonly name: string;
  readonly server: ListedServer;
  readonly others: readonly ListedServer[];
  readonly older: boolean;
}

const LISTING_CASES: readonly ListingCase[] = [
  {
    name: "hidden-server",
    server: { model: "m1", hidden: true, upgrade: "m2" },
    others: [{ model: "m2" }],
    older: true,
  },
  { name: "no-upgrade", server: { model: "m1" }, others: [{ model: "m2" }], older: false },
  { name: "upgrade-is-self", server: { model: "m1", upgrade: "m1" }, others: [], older: false },
  { name: "replacement-visible", server: { model: "m1", upgrade: "m2" }, others: [{ model: "m2" }], older: true },
  {
    name: "replacement-hidden",
    server: { model: "m1", upgrade: "m2" },
    others: [{ model: "m2", hidden: true }],
    older: false,
  },
  { name: "replacement-missing", server: { model: "m1", upgrade: "m9" }, others: [{ model: "m2" }], older: false },
];

const results: CaseResult[] = [];
for (const entry of LISTING_CASES) {
  const read = readModels({
    provider: "codex",
    providerLabel: "Codex",
    fallbacks: FALLBACK_MODELS,
    ownOrder: true,
    thinkingVariantFirst: false,
    keyModels: [],
    servers: [entry.server, ...entry.others].map((server) => ({ supportedReasoningEfforts: [], ...server })),
  });
  const listed = read?.models.find((model) => model.id === entry.server.model);
  results.push({
    name: entry.name,
    pass: listed !== undefined && (listed.listing === "older") === entry.older,
    nativeUsed: read !== undefined,
  });
}

{
  const normalized = readModels({
    provider: "codex",
    providerLabel: "Codex",
    fallbacks: FALLBACK_MODELS,
    ownOrder: true,
    thinkingVariantFirst: false,
    keyModels: [],
    servers: [
      {
        model: "gpt-6-luna",
        displayName: "GPT-6 Luna",
        supportedReasoningEfforts: [{ reasoningEffort: "low" }, { reasoningEffort: "medium" }, { reasoningEffort: "bogus" }],
        defaultReasoningEffort: "high",
        reasoningEffortConfigurable: null,
        hidden: null,
        upgrade: null,
        extra: { fastServiceTier: "priority" },
      },
      {
        model: "custom-old",
        displayName: "Custom Old",
        supportedReasoningEfforts: [],
        defaultReasoningEffort: "bogus",
        reasoningEffortConfigurable: false,
        hidden: true,
        upgrade: null,
        extra: null,
      },
    ],
  });
  const expected = [
    {
      provider: "codex",
      id: "gpt-6-luna",
      name: "GPT-6 Luna",
      description: "Fast and efficient for everyday agent work.",
      defaultReasoningEffort: "high",
      supportedReasoningEfforts: ["low", "medium"],
      fastServiceTier: "priority",
    },
    {
      provider: "codex",
      id: "custom-old",
      name: "Custom Old",
      description: "Codex model discovered from the local CLI.",
      defaultReasoningEffort: "medium",
      supportedReasoningEfforts: ["medium"],
      reasoningEffortConfigurable: false,
      listing: "older",
    },
  ];
  results.push({
    name: "read:normalize-server-models",
    pass: matches(normalized?.models, expected) && normalized?.listed === 2,
    nativeUsed: normalized !== undefined,
  });

  const named = readModels({
    provider: "claude",
    providerLabel: "Claude",
    fallbacks: FALLBACK_MODELS,
    ownOrder: true,
    thinkingVariantFirst: false,
    keyModels: [],
    servers: [
      {
        model: "custom-name",
        displayName: "Display Name",
        nameOverride: "Override Name",
        supportedReasoningEfforts: [],
        defaultReasoningEffort: null,
        extra: null,
      },
    ],
  });
  results.push({
    name: "read:name-override-precedence",
    pass: named?.models[0]?.name === "Override Name" && named.listed === 1,
    nativeUsed: named !== undefined,
  });

  const keyed = readModels({
    provider: "codex",
    providerLabel: "Codex",
    fallbacks: FALLBACK_MODELS,
    ownOrder: true,
    thinkingVariantFirst: false,
    keyModels: [
      { id: "gpt-6-luna", name: "Ignored Server Model", reasoning: true },
      { id: "api-key-model", name: "Key Model", reasoning: false },
      { id: "api-key-thinking", name: "Thinking Key", reasoning: true },
    ],
    servers: [
      {
        model: "gpt-6-luna",
        displayName: "GPT-6 Luna",
        supportedReasoningEfforts: [],
        defaultReasoningEffort: null,
        extra: null,
      },
    ],
  });
  const keyedExpected = [
    {
      provider: "codex",
      id: "gpt-6-luna",
      name: "GPT-6 Luna",
      description: "Fast and efficient for everyday agent work.",
      defaultReasoningEffort: "low",
      supportedReasoningEfforts: ["low", "medium", "high", "xhigh", "max"],
    },
    {
      provider: "codex",
      id: "api-key-model",
      name: "Key Model",
      description: "Codex model that the API key can use.",
      defaultReasoningEffort: "medium",
      supportedReasoningEfforts: ["medium"],
      reasoningEffortConfigurable: false,
    },
    {
      provider: "codex",
      id: "api-key-thinking",
      name: "Thinking Key",
      description: "Codex model that the API key can use.",
      defaultReasoningEffort: "medium",
      supportedReasoningEfforts: ["low", "medium", "high"],
    },
  ];
  results.push({
    name: "read:key-models-merge",
    pass: matches(keyed?.models, keyedExpected) && keyed?.listed === 1,
    nativeUsed: keyed !== undefined,
  });

  const long = readModels({
    provider: "codex",
    providerLabel: "Codex",
    fallbacks: FALLBACK_MODELS,
    keyModels: [],
    servers: [{ model: "long", displayName: `Año ${"😀".repeat(100)}` }],
  });
  results.push({
    name: "read:long-emoji-name-fits-the-model-option",
    pass: long.models.every(isAgentModelOption) && long.models[0]?.name === `Año ${"😀".repeat(78)}`,
    nativeUsed: true,
  });

  const ordered = readModels({
    provider: "codex",
    providerLabel: "Codex",
    fallbacks: FALLBACK_MODELS,
    ownOrder: false,
    thinkingVariantFirst: true,
    keyModels: [],
    servers: [
      { model: "gpt-1", displayName: "GPT-1", supportedReasoningEfforts: [], defaultReasoningEffort: null, extra: null },
      { model: "gpt-2", displayName: "GPT-2", supportedReasoningEfforts: [], defaultReasoningEffort: null, extra: null },
      {
        model: "gpt-2,thinking",
        displayName: "GPT-2 Thinking",
        supportedReasoningEfforts: [],
        defaultReasoningEffort: null,
        extra: null,
      },
    ],
  });
  results.push({
    name: "read:sort-and-thinking-variant-order",
    pass:
      ordered !== undefined &&
      matches(
        ordered.models.map((model) => model.id),
        ["gpt-2,thinking", "gpt-2", "gpt-1"],
      ) &&
      ordered.listed === 3,
    nativeUsed: ordered !== undefined,
  });
}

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
  throw new Error(`${report.failed} model-catalog-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
