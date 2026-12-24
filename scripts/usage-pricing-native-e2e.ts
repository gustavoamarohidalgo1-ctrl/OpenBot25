import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { UsageTokens } from "@openbot/contracts/ipc";
import { estimateUsageCost } from "../src/backend/agent/usage-pricing";
import PRICE_LIST from "../native/openbot-usage-pricing/prices.json";

const PRICES: Record<string, PriceInput | undefined> = PRICE_LIST;

type RatesInput = NativeRecord <"RatesInput">;
interface PriceInput {readonly source : string ;readonly verified ?: string |null ;readonly short : RatesInput ;readonly long ?: (RatesInput &{readonly from : number } ) |null ;readonly change ?: {readonly on : string ;readonly short : RatesInput } |null ;}
const EFFECTIVE_DATE_VALUE = "2026-10-21";
const callNative = nativeInlineAdapter("agent/usage-pricing", "openbot_native_usage_pricing_v1");
const ratesField = (rates: RatesInput) => ({ input: rates.input, cached: rates.cached, cacheWrite: rates.cacheWrite ?? null, output: rates.output, });
const tokensField = (tokens: UsageTokens) => ({ uncachedInput: tokens.uncachedInput, cachedInput: tokens.cachedInput, cacheCreation: tokens.cacheCreation, output: tokens.output, });
function estimateUsageCostNative(price: PriceInput | {
    readonly provider: string;
} | null, model: string, tokens: UsageTokens, lastRequestInputTokens: number | null, requests: readonly UsageTokens[] | null = null, occurredAt: string): {
    cost: number | null;
    basis: string | null;
} | undefined { const quote = price && "provider" in price ? { op: "estimateProviderUsage", provider: price.provider } : { op: "estimateUsageCost", price: price ? { source: price.source, verified: price.verified ?? null, short: ratesField(price.short), long: price.long ? { ...ratesField(price.long), from: price.long.from } : null, change: price.change ? { on: price.change.on, short: ratesField(price.change.short) } : null, } : null, }; return callNative.decode("estimateUsageCostNative", { ...quote, model, tokens: tokensField(tokens), lastRequestInputTokens, requests: requests ? requests.map(tokensField) : null, occurredAt, effectiveDate: EFFECTIVE_DATE_VALUE, }); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "usage-pricing-native-e2e");
mkdirSync(outDir, { recursive: true });

const OCC = "2026-12-01T00:00:00.000Z";

function tokens(
  uncachedInput: number | null,
  cachedInput: number | null,
  cacheCreation: number | null,
  output: number | null,
): UsageTokens {
  return { uncachedInput, cachedInput, cacheCreation, output };
}

function priceOfLocal(provider: string, model: string) {
  const price = PRICES[`${provider}:${provider === "claude" ? model.replace(/\[1m\]$/, "") : model}`];
  if (price || provider !== "antigravity") return price;
  const effort = /-(minimal|low|medium|high)$/.exec(model);
  return effort ? PRICES[`${provider}:${model.slice(0, effort.index)}`] : undefined;
}

function priceInputOf(provider: string, model: string) {
  const price = priceOfLocal(provider, model);
  return price
    ? {
        source: price.source,
        verified: price.verified ?? null,
        short: price.short,
        long: price.long ?? null,
        change: price.change ?? null,
      }
    : null;
}

interface CostCase {
  readonly name: string;
  readonly provider: string;
  readonly model: string;
  readonly tokens: UsageTokens;
  readonly last: number | null;
  readonly requests: UsageTokens[] | null;
  readonly occurredAt: string;
  readonly nativeExpected: boolean;
}

const cases: CostCase[] = [
  {
    name: "short-codex",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(1000, 500, 100, 200),
    last: 1600,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "long-by-last",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(200000, 100000, 0, 500),
    last: 300000,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "long-all-requests",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(400000, 200000, 0, 500),
    last: null,
    requests: [tokens(200000, 100000, 0, 300), tokens(200000, 100000, 0, 200)],
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "split-mixed-bases",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(300000, 100000, 0, 500),
    last: null,
    requests: [tokens(250000, 50000, 0, 300), tokens(50000, 50000, 0, 200)],
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "claude-cachewrite",
    provider: "claude",
    model: "claude-sonnet-5-5",
    tokens: tokens(1000, 100, 50, 100),
    last: 1150,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "grok-no-cachewrite",
    provider: "grok",
    model: "grok-4.6",
    tokens: tokens(1000, 0, 10, 10),
    last: 1010,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "change-after",
    provider: "antigravity",
    model: "gemini-4-argon",
    tokens: tokens(1000, 100, 0, 100),
    last: 1100,
    requests: null,
    occurredAt: "2026-12-15T00:00:00.000Z",
    nativeExpected: true,
  },
  {
    name: "change-before",
    provider: "antigravity",
    model: "gemini-4-argon",
    tokens: tokens(1000, 100, 0, 100),
    last: 1100,
    requests: null,
    occurredAt: "2026-11-15T00:00:00.000Z",
    nativeExpected: true,
  },
  {
    name: "effort-suffix",
    provider: "antigravity",
    model: "gemini-4-hydrogen-high",
    tokens: tokens(1000, 100, 0, 100),
    last: 1100,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "claude-1m-suffix",
    provider: "claude",
    model: "claude-sonnet-5-5[1m]",
    tokens: tokens(1000, 100, 0, 100),
    last: 1100,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "unknown-model",
    provider: "codex",
    model: "nope-model",
    tokens: tokens(100, 0, 0, 10),
    last: 100,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "null-token",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(100, null, 0, 10),
    last: 100,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "context-null-no-requests",
    provider: "codex",
    model: "gpt-6-luna",
    tokens: tokens(200000, 100000, 0, 500),
    last: null,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
  {
    name: "nonascii-model",
    provider: "codex",
    model: "gpt-café",
    tokens: tokens(1000, 500, 100, 200),
    last: 1600,
    requests: null,
    occurredAt: OCC,
    nativeExpected: true,
  },
];

const results: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];
for (const entry of cases) {
  process.env.OPENBOT_USAGE_PRICING_DISABLED = "1";
  const expected = estimateUsageCost(
    entry.provider,
    entry.model,
    entry.tokens,
    entry.last,
    entry.requests,
    entry.occurredAt,
  );
  delete process.env.OPENBOT_USAGE_PRICING_DISABLED;
  const native = estimateUsageCostNative(
    priceInputOf(entry.provider, entry.model),
    entry.model,
    entry.tokens,
    entry.last,
    entry.requests,
    entry.occurredAt,
  );
  const wired = estimateUsageCost(
    entry.provider,
    entry.model,
    entry.tokens,
    entry.last,
    entry.requests,
    entry.occurredAt,
  );
  results.push({
    name: entry.name,
    pass:
      JSON.stringify(wired) === JSON.stringify(expected) &&
      (entry.nativeExpected ? JSON.stringify(native) === JSON.stringify(expected) : native === undefined),
    nativeUsed: native !== undefined,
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
  throw new Error(`${report.failed} usage pricing case(s) differ. See ${join(outDir, "report.json")}`);
}
