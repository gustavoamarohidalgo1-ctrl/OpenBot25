import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type AccountUsageLimit, MAX_USAGE_GROUPS } from "@openbot/contracts/ipc";
import { normalizeAccountUsage, usageWindowHasReset, usageWindowResetSince } from "../src/backend/agent/account-usage";
import type { AccountRateLimitsReadResult } from "../src/backend/protocol";

const outDir = join(import.meta.dir, "..", ".openbot-build", "account-usage-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface UsageCase {
  readonly name: string;
  readonly rateLimits: AccountRateLimitsReadResult | null;
  readonly model?: string;
  readonly expectedIds: readonly string[];
}

const manyGroups = Array.from({ length: MAX_USAGE_GROUPS + 2 }, (_, index) => ({
  name: `group-${index}`,
  models: [`model-${index}`],
  primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 999 },
  secondary: null,
}));

const usageCases: UsageCase[] = [
  { name: "null-input", rateLimits: null, expectedIds: [] },
  { name: "empty-input", rateLimits: {}, expectedIds: [] },
  {
    name: "fallback-only",
    rateLimits: {
      rateLimits: {
        limitId: "codex",
        primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 123 },
        credits: { available: true },
      },
    },
    expectedIds: ["codex"],
  },
  {
    name: "by-id-entries",
    rateLimits: {
      rateLimitsByLimitId: {
        zeta: { limitId: "zeta", primary: { usedPercent: 20, windowDurationMins: null, resetsAt: null } },
        alpha: { primary: null, secondary: { usedPercent: 30, windowDurationMins: 1440, resetsAt: 456 } },
      },
    },
    expectedIds: ["zeta", "alpha"],
  },
  {
    name: "model-specific-by-name",
    rateLimits: {
      rateLimitsByLimitId: {
        codex: {
          limitId: "codex",
          limitName: "GPT-5",
          primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 },
        },
        other: { limitId: "other", primary: { usedPercent: 20, windowDurationMins: 60, resetsAt: 2 } },
      },
    },
    model: " gpt-5 ",
    expectedIds: ["codex"],
  },
  {
    name: "model-specific-by-slug",
    rateLimits: {
      rateLimitsByLimitId: {
        codex: {
          limitId: "codex",
          normalModelSlug: "Gpt-5-Mini",
          primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 },
        },
      },
    },
    model: "gpt-5-mini",
    expectedIds: ["codex"],
  },
  {
    name: "model-no-match-with-fallback",
    rateLimits: {
      rateLimits: { limitId: "codex", primary: { usedPercent: 33, windowDurationMins: 60, resetsAt: 3 } },
      rateLimitsByLimitId: {
        other: { limitId: "other", primary: { usedPercent: 44, windowDurationMins: 60, resetsAt: 4 } },
      },
    },
    model: "unknown-model",
    expectedIds: ["codex"],
  },
  {
    name: "model-no-match-codex-filter",
    rateLimits: {
      rateLimitsByLimitId: {
        other: { limitId: "other", primary: { usedPercent: 44, windowDurationMins: 60, resetsAt: 4 } },
        codex: { limitId: "codex", primary: { usedPercent: 55, windowDurationMins: 60, resetsAt: 5 } },
      },
    },
    model: "unknown-model",
    expectedIds: ["codex"],
  },
  {
    name: "clamping-and-invalid",
    rateLimits: {
      rateLimits: {
        limitId: "codex",
        primary: { usedPercent: 150, windowDurationMins: Number.NaN, resetsAt: Number.POSITIVE_INFINITY },
        secondary: { usedPercent: -5, windowDurationMins: 60, resetsAt: 7 },
      },
    },
    expectedIds: ["codex"],
  },
  {
    name: "credits-null-present",
    rateLimits: {
      rateLimits: {
        limitId: "codex",
        primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 },
        credits: null,
      },
    },
    expectedIds: ["codex"],
  },
  {
    name: "groups-attached",
    rateLimits: {
      rateLimits: { limitId: "codex", primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 } },
      groups: manyGroups,
      sharedQuotaWith: "claude",
      tertiary: { usedPercent: 70, windowDurationMins: 10080, resetsAt: 9999 },
    },
    expectedIds: ["codex"],
  },
  {
    name: "groups-not-attached-two-limits",
    rateLimits: {
      rateLimitsByLimitId: {
        a: { limitId: "a", primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 } },
        b: { limitId: "b", primary: { usedPercent: 20, windowDurationMins: 60, resetsAt: 2 } },
      },
      groups: manyGroups,
      sharedQuotaWith: "claude",
      tertiary: { usedPercent: 70, windowDurationMins: 10080, resetsAt: 9999 },
    },
    expectedIds: ["a", "b"],
  },
  {
    name: "group-name-sliced",
    rateLimits: {
      rateLimits: { limitId: "codex", primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 } },
      groups: [
        {
          name: "g".repeat(200),
          models: ["m".repeat(200)],
          primary: { usedPercent: 5, windowDurationMins: 60, resetsAt: 9 },
          secondary: null,
        },
      ],
    },
    expectedIds: ["codex"],
  },
  {
    name: "nonascii-fallback",
    rateLimits: {
      rateLimits: {
        limitId: "codex",
        limitName: "café",
        primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 1 },
      },
    },
    model: "café",
    expectedIds: ["codex"],
  },
];

const EXPECTED_LIMITS: Readonly<Record<string, unknown>> = {
  "null-input": [],
  "empty-input": [],
  "fallback-only": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 123}, "secondary": null, "creditsAvailable": true}],
  "by-id-entries": [{"id": "zeta", "primary": {"usedPercent": 20, "windowDurationMins": null, "resetsAt": null}, "secondary": null}, {"id": "alpha", "primary": null, "secondary": {"usedPercent": 30, "windowDurationMins": 1440, "resetsAt": 456}}],
  "model-specific-by-name": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null}],
  "model-specific-by-slug": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null}],
  "model-no-match-with-fallback": [{"id": "codex", "primary": {"usedPercent": 33, "windowDurationMins": 60, "resetsAt": 3}, "secondary": null}],
  "model-no-match-codex-filter": [{"id": "codex", "primary": {"usedPercent": 55, "windowDurationMins": 60, "resetsAt": 5}, "secondary": null}],
  "clamping-and-invalid": [{"id": "codex", "primary": {"usedPercent": 100, "windowDurationMins": null, "resetsAt": null}, "secondary": {"usedPercent": 0, "windowDurationMins": 60, "resetsAt": 7}}],
  "credits-null-present": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null, "creditsAvailable": false}],
  "groups-attached": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null, "groups": Array.from({ length: 16 }, (_, index) => ({
        name: `group-${index}`,
        models: [`model-${index}`],
        primary: { usedPercent: 10, windowDurationMins: 60, resetsAt: 999 },
        secondary: null,
      })), "sharedQuotaWith": "claude", "tertiary": {"usedPercent": 70, "windowDurationMins": 10080, "resetsAt": 9999}}],
  "groups-not-attached-two-limits": [{"id": "a", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null}, {"id": "b", "primary": {"usedPercent": 20, "windowDurationMins": 60, "resetsAt": 2}, "secondary": null}],
  "group-name-sliced": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null, "groups": [{"name": "g".repeat(128), "models": ["m".repeat(128)], "primary": {"usedPercent": 5, "windowDurationMins": 60, "resetsAt": 9}, "secondary": null}]}],
  "nonascii-fallback": [{"id": "codex", "primary": {"usedPercent": 10, "windowDurationMins": 60, "resetsAt": 1}, "secondary": null}],
};

for (const entry of usageCases) {
  const { limits } = normalizeAccountUsage(entry.rateLimits, entry.model);
  record(
    `usage:${entry.name}`,
    same(
      limits.map(({ id }) => id),
      entry.expectedIds,
    ) && same(limits, EXPECTED_LIMITS[entry.name]),
    true,
  );
}

const primaryFrom = (window: object): unknown =>
  normalizeAccountUsage(JSON.parse(JSON.stringify({ rateLimits: { limitId: "codex", primary: window } }))).limits[0]
    ?.primary;
const finiteCases: ReadonlyArray<{ name: string; value: unknown; expected: number | null }> = [
  { name: "integer", value: 5, expected: 5 },
  { name: "fraction", value: 2.5, expected: 2.5 },
  { name: "negative", value: -3, expected: -3 },
  { name: "zero", value: 0, expected: 0 },
  { name: "string", value: "5", expected: null },
  { name: "null-value", value: null, expected: null },
  { name: "object-value", value: {}, expected: null },
  { name: "undefined-value", value: undefined, expected: null },
];
for (const { name, value, expected } of finiteCases) {
  const window = primaryFrom({ usedPercent: 10, windowDurationMins: 60, resetsAt: value });
  record(`finite:${name}`, same(window, { usedPercent: 10, windowDurationMins: 60, resetsAt: expected }), true);
}
record(
  "window:clamped-percent",
  same(primaryFrom({ usedPercent: 140, windowDurationMins: 300, resetsAt: null }), {
    usedPercent: 100,
    windowDurationMins: 300,
    resetsAt: null,
  }),
  true,
);
const limitIdOf = (limitId: string | null) =>
  normalizeAccountUsage(
    JSON.parse(
      JSON.stringify({
        rateLimitsByLimitId: { "entry-1": { limitId, primary: { usedPercent: 1, windowDurationMins: 60, resetsAt: 1 } } },
      }),
    ),
  ).limits.map(({ id }) => id);
record("limit-id:entry-name", same(limitIdOf(null), ["entry-1"]), true);
record("limit-id:own", same(limitIdOf("lim-1"), ["lim-1"]), true);

const NOW = 1_700_000_000;
Date.now = () => NOW * 1000;
function limitWith(resetsAt: number | null, groupResetsAt?: number): AccountUsageLimit {
  return {
    id: "codex",
    primary: { usedPercent: 10, windowDurationMins: 60, resetsAt },
    secondary: null,
    ...(groupResetsAt === undefined
      ? {}
      : {
          groups: [
            {
              name: "g",
              models: [],
              primary: { usedPercent: 5, windowDurationMins: 60, resetsAt: groupResetsAt },
              secondary: null,
            },
          ],
        }),
  };
}

interface ResetCase {
  readonly name: string;
  readonly limit: AccountUsageLimit;
  readonly sinceSeconds: number;
}

const resetCases: ResetCase[] = [
  { name: "past-reset-has", limit: limitWith(NOW - 100), sinceSeconds: NOW - 1000 },
  { name: "future-reset-no-has", limit: limitWith(NOW + 100), sinceSeconds: NOW - 1000 },
  { name: "exact-now-has", limit: limitWith(NOW), sinceSeconds: NOW - 1000 },
  { name: "exact-since-not-since", limit: limitWith(NOW - 500), sinceSeconds: NOW - 500 },
  { name: "after-since", limit: limitWith(NOW - 400), sinceSeconds: NOW - 500 },
  { name: "group-window-reset", limit: limitWith(NOW + 5000, NOW - 10), sinceSeconds: NOW - 1000 },
  { name: "null-resets", limit: limitWith(null), sinceSeconds: NOW - 1000 },
];

for (const entry of resetCases) {
  const nativeHas = usageWindowHasReset(entry.limit);
  const nativeSince = usageWindowResetSince(entry.limit, entry.sinceSeconds * 1000);
  const expectedHas = (() => {
    const windows = [
      entry.limit.primary,
      entry.limit.secondary,
      entry.limit.tertiary,
      ...(entry.limit.groups ?? []).flatMap((g) => [g.primary, g.secondary]),
    ];
    return windows.some((w) => w?.resetsAt != null && w.resetsAt <= NOW);
  })();
  const expectedSince = (() => {
    const windows = [
      entry.limit.primary,
      entry.limit.secondary,
      entry.limit.tertiary,
      ...(entry.limit.groups ?? []).flatMap((g) => [g.primary, g.secondary]),
    ];
    return windows.some((w) => w?.resetsAt != null && w.resetsAt > entry.sinceSeconds && w.resetsAt <= NOW);
  })();
  record(`reset:${entry.name}`, nativeHas === expectedHas && nativeSince === expectedSince, nativeHas !== undefined);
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
  throw new Error(`${report.failed} account usage case(s) differ. See ${join(outDir, "report.json")}`);
}
