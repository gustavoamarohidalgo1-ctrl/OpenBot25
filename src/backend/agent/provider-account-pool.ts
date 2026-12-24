import { nativeLibrary, requireNative } from "../native-request";
import type { PoolCandidate } from "./provider-account-pool-types";

export type { PoolCandidate } from "./provider-account-pool-types";

const callNative = nativeLibrary("agent/provider-account-pool");

const pick = (candidates: readonly PoolCandidate[], options: object): string | null =>
  requireNative(
    callNative.select(
      "nullableText",
      {
        candidates: candidates.map(({ accountId, reading }) => ({
          accountId,
          primary: reading?.primary ?? null,
          secondary: reading?.secondary ?? null,
        })),
        ...options,
      },
      "accountId",
    ),
  );

export const pickPoolAccount = (
  candidates: readonly PoolCandidate[],
  current: string | null,
  nowSeconds: number,
  openOnly = false,
) => pick(candidates, { op: "pickPoolAccount", current, nowSeconds, openOnly });

export const pickSpreadPoolAccount = (
  candidates: readonly PoolCandidate[],
  current: string | null,
  nowSeconds: number,
  agentsOn: (accountId: string) => number,
  openOnly = false,
) =>
  pick(candidates, {
    op: "pickSpreadPoolAccount",
    current,
    nowSeconds,
    openOnly,
    agentsOn: candidates.map(({ accountId }) => agentsOn(accountId)),
  });
