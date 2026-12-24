import { nativeAdapter } from "../src/backend/native-request";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AccountUsageWindow } from "@openbot/contracts/ipc";
import { type PoolCandidate, pickPoolAccount, pickSpreadPoolAccount } from "../src/backend/agent/provider-account-pool";

const callNative = nativeAdapter("agent/provider-account-pool");
const plainWindow = (window: AccountUsageWindow | null | undefined) => window === null || window === undefined ? null : { usedPercent: window.usedPercent, windowDurationMins: window.windowDurationMins, resetsAt: window.resetsAt };
const plainCandidates = (candidates: readonly PoolCandidate[]) => candidates.map((candidate) => ({ accountId: candidate.accountId, primary: plainWindow(candidate.reading?.primary), secondary: plainWindow(candidate.reading?.secondary), }));
function accountIdOf(result: DynamicRecord | undefined, candidates: readonly PoolCandidate[]): string | null | undefined { if (result === undefined)
    return undefined; if (result.accountId === null)
    return null; return typeof result.accountId === "string" && candidates.some((candidate) => candidate.accountId === result.accountId) ? result.accountId : undefined; }
function pickPoolAccountNative(candidates: readonly PoolCandidate[], current: string | null, nowSeconds: number, openOnly: boolean): string | null | undefined { const result = callNative.api.pickPoolAccount(plainCandidates(candidates), current, nowSeconds, openOnly); return accountIdOf(result, candidates); }
function pickSpreadPoolAccountNative(candidates: readonly PoolCandidate[], current: string | null, nowSeconds: number, agentsOn: (accountId: string) => number, openOnly: boolean): string | null | undefined { const result = callNative({ op: "pickSpreadPoolAccount", candidates: plainCandidates(candidates), current, nowSeconds, openOnly, agentsOn: candidates.map((candidate) => agentsOn(candidate.accountId)), }); return accountIdOf(result, candidates); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-account-pool-native-e2e");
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

const NOW = 1_700_000_000;

function win(usedPercent: number, windowDurationMins: number | null, resetsAt: number | null): AccountUsageWindow {
  return { usedPercent, windowDurationMins, resetsAt };
}

function cand(
  id: string,
  primary: AccountUsageWindow | null,
  secondary: AccountUsageWindow | null = null,
): PoolCandidate {
  return { accountId: id, reading: primary === null && secondary === null ? null : { primary, secondary } };
}

interface PoolCase {
  readonly name: string;
  readonly candidates: PoolCandidate[];
  readonly current: string | null;
  readonly openOnly?: boolean;
  readonly nativeExpected: boolean;
}

const poolCases: PoolCase[] = [
  { name: "empty", candidates: [], current: null, nativeExpected: true },
  { name: "single-usable", candidates: [cand("a", win(10, 60, NOW + 3600))], current: null, nativeExpected: true },
  {
    name: "stickiness-same-reset",
    candidates: [cand("a", win(10, 60, NOW + 3600)), cand("b", win(20, 60, NOW + 3600))],
    current: "b",
    nativeExpected: true,
  },
  {
    name: "stickiness-stays-within-window",
    candidates: [cand("a", win(10, 60, NOW + 1000)), cand("b", win(20, 60, NOW + 900))],
    current: "a",
    nativeExpected: true,
  },
  {
    name: "sooner-reset-wins",
    candidates: [cand("a", win(10, 60, NOW + 7200)), cand("b", win(20, 60, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "all-excluded-open-only",
    candidates: [cand("a", win(99, 60, NOW + 3600)), cand("b", win(95, 60, NOW + 3600))],
    current: null,
    openOnly: true,
    nativeExpected: true,
  },
  {
    name: "least-used-fallback",
    candidates: [cand("a", win(99, 60, NOW + 3600)), cand("b", win(95, 60, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "expired-window-usable",
    candidates: [cand("a", win(100, 60, NOW - 10)), cand("b", win(50, 60, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "unread-vs-read",
    candidates: [cand("a", null), cand("b", win(10, 60, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "buffer-short-boundary",
    candidates: [cand("a", win(85, 1440, NOW + 3600)), cand("b", win(84, 1440, NOW + 7200))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "buffer-long-window",
    candidates: [cand("a", win(90, 1441, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "buffer-null-duration",
    candidates: [cand("a", win(90, null, NOW + 3600)), cand("b", win(89, null, NOW + 7200))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "secondary-window-excludes",
    candidates: [cand("a", win(10, 60, NOW + 3600), win(99, 60, NOW + 3600)), cand("b", win(10, 60, NOW + 3600))],
    current: null,
    nativeExpected: true,
  },
  {
    name: "nonascii-fallback",
    candidates: [cand("café-acct", win(10, 60, NOW + 3600))],
    current: null,
    nativeExpected: false,
  },
];

const refuses = (run: () => unknown) => {
  try {
    run();
    return false;
  } catch {
    return true;
  }
};

for (const entry of poolCases) {
  if (!entry.nativeExpected && (entry.name.includes("nonascii"))) {
    record(`pool:${entry.name}`, refuses(() => pickPoolAccount(entry.candidates, entry.current, NOW)), false);
    continue;
  }
  const expected = pickPoolAccount(entry.candidates, entry.current, NOW, entry.openOnly ?? false);
  const native = pickPoolAccountNative(entry.candidates, entry.current, NOW, entry.openOnly ?? false);
  record(
    `pool:${entry.name}`,
    pickPoolAccount(entry.candidates, entry.current, NOW, entry.openOnly ?? false) === expected &&
      (entry.nativeExpected ? native === expected : native === undefined),
    native !== undefined,
  );
}

interface SpreadCase {
  readonly name: string;
  readonly candidates: PoolCandidate[];
  readonly current: string | null;
  readonly agentsOn: Record<string, number>;
  readonly openOnly?: boolean;
  readonly nativeExpected: boolean;
}

const spreadCases: SpreadCase[] = [
  { name: "empty", candidates: [], current: null, agentsOn: {}, nativeExpected: true },
  {
    name: "all-excluded-open-only",
    candidates: [cand("a", win(99, 60, NOW + 3600))],
    current: null,
    agentsOn: { a: 0 },
    openOnly: true,
    nativeExpected: true,
  },
  {
    name: "unread-room-share",
    candidates: [cand("a", null), cand("b", win(10, 2000, NOW + 3600))],
    current: null,
    agentsOn: { a: 0, b: 4 },
    nativeExpected: true,
  },
  {
    name: "stay-within-gain",
    candidates: [cand("a", win(55, 2000, NOW + 3600)), cand("b", win(47, 2000, NOW + 3600))],
    current: "a",
    agentsOn: { a: 0, b: 0 },
    nativeExpected: true,
  },
  {
    name: "move-beyond-gain",
    candidates: [cand("a", win(55, 2000, NOW + 3600)), cand("b", win(44, 2000, NOW + 3600))],
    current: "a",
    agentsOn: { a: 0, b: 0 },
    nativeExpected: true,
  },
  {
    name: "current-not-open",
    candidates: [cand("a", win(99, 60, NOW + 3600)), cand("b", win(10, 2000, NOW + 3600))],
    current: "a",
    agentsOn: { a: 0, b: 0 },
    nativeExpected: true,
  },
  {
    name: "agents-weighted",
    candidates: [cand("a", win(10, 2000, NOW + 3600)), cand("b", win(90, 2000, NOW + 3600))],
    current: null,
    agentsOn: { a: 9, b: 0 },
    nativeExpected: true,
  },
  {
    name: "nonascii-fallback",
    candidates: [cand("café-acct", win(10, 60, NOW + 3600))],
    current: null,
    agentsOn: { "café-acct": 0 },
    nativeExpected: false,
  },
];

for (const entry of spreadCases) {
  if (!entry.nativeExpected && (entry.name.includes("nonascii"))) {
    record(`spread:${entry.name}`, refuses(() => pickSpreadPoolAccount(entry.candidates, entry.current, NOW, () => 0)), false);
    continue;
  }
  const agentsOn = (accountId: string): number => entry.agentsOn[accountId] ?? 0;
  const expected = pickSpreadPoolAccount(entry.candidates, entry.current, NOW, agentsOn, entry.openOnly ?? false);
  const native = pickSpreadPoolAccountNative(entry.candidates, entry.current, NOW, agentsOn, entry.openOnly ?? false);
  record(
    `spread:${entry.name}`,
    pickSpreadPoolAccount(entry.candidates, entry.current, NOW, agentsOn, entry.openOnly ?? false) === expected &&
      (entry.nativeExpected ? native === expected : native === undefined),
    native !== undefined,
  );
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
  throw new Error(`${report.failed} account pool case(s) differ. See ${join(outDir, "report.json")}`);
}
