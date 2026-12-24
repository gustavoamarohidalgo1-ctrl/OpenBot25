import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const usageCollectionOps = nativeInlineAdapter("agent/usage-collection", "openbot_native_usage_collection_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "collect-provider-usage-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function baseFields(extra: DynamicRecord) {
  return {
    method: "openbot/usage",
    params: {},
    agentId: "agent-1",
    agentModel: "gpt-x",
    sessionId: "sess",
    provider: "codex",
    sessionCreatedAt: "2026-01-01T00:00:00.000Z",
    turnModel: null,
    collectionStartedAt: "2026-01-02T00:00:00.000Z",
    coversModel: false,
    keyOnlyProvider: true,
    ...extra,
  };
}
function firstRecord(value: unknown): DynamicRecord | undefined {
  if (!isDynamicRecord(value) || !Array.isArray(value.records)) return undefined;
  return isDynamicRecord(value.records[0]) ? value.records[0] : undefined;
}
function tokensOf(record: DynamicRecord | undefined): DynamicRecord | undefined {
  return isDynamicRecord(record?.tokens) ? record.tokens : undefined;
}
const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const started = parseNative(
  usageCollectionOps.collectProviderUsageNative(baseFields({ method: "turn/started", params: { turn: { id: "t1" } } })),
);
check("start-turn", isDynamicRecord(started) && started.kind === "startTurn" && started.turnId === "t1", started);
const rerouted = parseNative(
  usageCollectionOps.collectProviderUsageNative(
    baseFields({ method: "model/rerouted", params: { turnId: "t1", toModel: "gpt-y" } }),
  ),
);
check("reroute", isDynamicRecord(rerouted) && rerouted.kind === "reroute" && rerouted.model === "gpt-y", rerouted);
const codex = parseNative(
  usageCollectionOps.collectProviderUsageNative(
    baseFields({
      method: "thread/tokenUsage/updated",
      params: {
        turnId: "t9",
        tokenUsage: {
          total: { inputTokens: 1000, cachedInputTokens: 200, cacheWriteInputTokens: 100, outputTokens: 50 },
          last: { inputTokens: 300, cachedInputTokens: 50, cacheWriteInputTokens: 10, outputTokens: 20 },
        },
      },
    }),
  ),
);
const codexRecord = firstRecord(codex);
const codexTokens = tokensOf(codexRecord);
const codexPrevious = isDynamicRecord(codexRecord?.previousTokens) ? codexRecord.previousTokens : undefined;
check(
  "codex",
  codexTokens?.uncachedInput === 700 &&
    codexTokens?.cacheCreation === 100 &&
    codexPrevious?.uncachedInput === 460 &&
    codexPrevious?.output === 30 &&
    codexRecord?.lastRequestInputTokens === 300 &&
    codexRecord?.baseline === false &&
    codexRecord?.counterId === "sess:codex:cache-writes",
  codex,
);
const claude = parseNative(
  usageCollectionOps.collectProviderUsageNative(
    baseFields({
      provider: "claude",
      params: {
        turnId: "t2",
        counterId: "c1",
        modelUsage: {
          "gpt-x": {
            inputTokens: 10,
            cacheReadInputTokens: 2,
            cacheCreationInputTokens: 1,
            outputTokens: 3,
            costUSD: 0.5,
            costBasis: "priced",
          },
        },
        turnModelUsage: {
          "gpt-x": {
            inputTokens: 4,
            cacheReadInputTokens: 1,
            cacheCreationInputTokens: 0,
            outputTokens: 1,
            requests: [{ inputTokens: 4, cacheReadInputTokens: 1, cacheCreationInputTokens: 0, outputTokens: 1 }],
          },
        },
      },
    }),
  ),
);
const claudeRecord = firstRecord(claude);
const claudeTokens = tokensOf(claudeRecord);
const claudePrevious = isDynamicRecord(claudeRecord?.previousTokens) ? claudeRecord.previousTokens : undefined;
check(
  "claude",
  claudeTokens?.uncachedInput === 10 &&
    claudePrevious?.uncachedInput === 6 &&
    claudePrevious?.output === 2 &&
    claudeRecord?.reportedCost === 0.5 &&
    claudeRecord?.counterId === "sess:c1:gpt-x" &&
    Array.isArray(claudeRecord?.requestTokens) &&
    claudeRecord.requestTokens.length === 1,
  claude,
);
const antigravity = parseNative(
  usageCollectionOps.collectProviderUsageNative(
    baseFields({
      provider: "antigravity",
      params: {
        promptId: "p1",
        usage: { inputTokens: 100, cachedReadTokens: 10, cachedWriteTokens: 5, outputTokens: 40 },
      },
    }),
  ),
);
const antiRecord = firstRecord(antigravity);
check(
  "antigravity",
  tokensOf(antiRecord)?.uncachedInput === 100 && antiRecord?.counterId === "sess:antigravity:p1",
  antigravity,
);
const grok = parseNative(
  usageCollectionOps.collectProviderUsageNative(
    baseFields({
      provider: "grok",
      params: {
        promptId: "p2",
        usage: {
          inputTokens: 100,
          cachedReadTokens: 30,
          cachedWriteTokens: 20,
          cacheCreationTokens: 20,
          costUsdTicks: 50000000000,
        },
      },
    }),
  ),
);
const grokRecord = firstRecord(grok);
check("grok", tokensOf(grokRecord)?.uncachedInput === 50 && grokRecord?.reportedCost === 5, grok);
const none = parseNative(usageCollectionOps.collectProviderUsageNative(baseFields({ method: "something/else" })));
check("none", isDynamicRecord(none) && none.kind === "none", none);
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
  throw new Error(`${report.failed} collect provider usage case(s) differ. See ${join(outDir, "report.json")}`);
}
