import type { UsageTokens } from "@openbot/contracts/ipc";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { UsageCostEstimate } from "./usage-pricing-types";

const PRICES_DATE = "2026-10-21";
const callNative = nativeInlineAdapter("agent/usage-pricing", "openbot_native_usage_pricing_v1");

export const inputPrice = (provider: string, model: string): number | null =>
  callNative.select("nullableNumber", { op: "providerInputPrice", provider, model }) ?? null;

export const estimateUsageCost = (
  provider: string,
  model: string,
  tokens: UsageTokens,
  lastRequestInputTokens: number | null,
  requests: readonly UsageTokens[] | null = null,
  occurredAt: string = new Date().toISOString(),
): UsageCostEstimate =>
  requireNative(
    callNative.decode("estimateUsageCostNative", {
      op: "estimateProviderUsage",
      provider,
      model,
      tokens,
      lastRequestInputTokens,
      requests,
      occurredAt,
      effectiveDate: PRICES_DATE,
    }),
  );
