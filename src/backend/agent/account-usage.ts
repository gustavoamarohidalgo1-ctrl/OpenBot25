import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { type AccountUsage, type AccountUsageLimit, MAX_USAGE_GROUPS } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../native-request";
import type { AccountRateLimitsReadResult } from "../protocol";

const native = nativeInlineAdapter("agent/account-usage", "openbot_native_account_usage_v1");

export const normalizeAccountUsage = (rateLimits: AccountRateLimitsReadResult | null, model?: string): AccountUsage =>
  native.read(
    "envelope",
    {
      op: "normalizeAccountUsage",
      rateLimits,
      model: model ?? null,
      maxGroups: MAX_USAGE_GROUPS,
      identifierLimit: INPUT_LIMITS.identifier,
    },
    "",
  );
export const usageWindowHasReset = (limit: AccountUsageLimit): boolean =>
  native.read("boolean", { op: "usageWindowHasReset", limit, nowSeconds: Date.now() / 1000 }, "hasReset");
export const usageWindowResetSince = (limit: AccountUsageLimit, sinceMs: number): boolean =>
  native.read(
    "boolean",
    { op: "usageWindowResetSince", limit, nowSeconds: Date.now() / 1000, sinceSeconds: sinceMs / 1000 },
    "resetSince",
  );
