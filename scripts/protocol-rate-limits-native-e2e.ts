import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { decodeAccountRateLimitsReadResult, decodeThreadRecord } from "../src/backend/protocol";

const outDir = join(import.meta.dir, "..", ".openbot-build", "protocol-rate-limits-native-e2e");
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
  results.push({ name, pass: native !== undefined && same(native, expected), nativeUsed: native !== undefined });
}

const results: CaseResult[] = [];

const windowValue = { usedPercent: 42, windowDurationMins: 300, resetsAt: 1735689600 };

const limitValue = {
  limitId: "lim-1",
  limitName: "Pro",
  normalModelSlug: "gpt-pro",
  primary: windowValue,
  secondary: null,
  credits: { hasCredits: false, unlimited: true },
};

const groupsValue = [
  {
    name: "codex",
    models: ["gpt-5", "gpt-5-mini"],
    primary: windowValue,
  },
];

const turnValue = {
  id: "turn-1",
  status: "completed",
  items: [
    { type: "agentMessage", id: "m1", text: "hello" },
    {
      type: "reasoning",
      summary: ["first thought", "second thought"],
      content: ["ignored"],
    },
  ],
};

const threadValue = { id: "thread-1", turns: [turnValue] };

const shownWindow = { usedPercent: 42, windowDurationMins: 300, resetsAt: 1735689600 };
const shownLimit = {
  limitId: "lim-1",
  limitName: "Pro",
  normalModelSlug: "gpt-pro",
  primary: shownWindow,
  secondary: null,
  credits: { available: true },
};
const full = decodeAccountRateLimitsReadResult({
  rateLimits: limitValue,
  rateLimitsByLimitId: { "lim-1": limitValue, "lim-2": null },
  rateLimitResetCredits: { availableCount: 3 },
  groups: groupsValue,
});
push(results, "window", full.rateLimits?.primary, shownWindow);
push(results, "window-null", full.rateLimits?.secondary, null);
push(results, "rate-limit", full.rateLimits, shownLimit);
push(results, "groups", full.groups, [
  { name: "codex", models: ["gpt-5", "gpt-5-mini"], primary: shownWindow, secondary: null },
]);
push(results, "by-id", full.rateLimitsByLimitId, { "lim-1": shownLimit });
push(results, "reset-credits", full.rateLimitResetCredits, { availableCount: 3 });
const credits = (value: DynamicRecord) =>
  decodeAccountRateLimitsReadResult({ rateLimits: { ...limitValue, credits: value } }).rateLimits?.credits;
push(results, "credits", credits({ hasCredits: true, unlimited: false }), { available: true });
push(results, "credits-invalid", credits({ hasCredits: "yes" }), null);
push(
  results,
  "reset-credits-invalid",
  decodeAccountRateLimitsReadResult({ rateLimits: limitValue, rateLimitResetCredits: { availableCount: -1 } })
    .rateLimitResetCredits,
  null,
);
const shownThread = {
  id: "thread-1",
  turns: [
    {
      id: "turn-1",
      status: "completed",
      items: [
        { type: "agentMessage", id: "m1", text: "hello" },
        { type: "agentMessage", phase: "commentary", text: "first thought\n\nsecond thought" },
      ],
    },
  ],
};
push(results, "thread-record", decodeThreadRecord(threadValue), shownThread);
push(results, "turn-record", decodeThreadRecord(threadValue).turns?.[0], shownThread.turns[0]);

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
  throw new Error(`${report.failed} protocol rate limit case(s) differ. See ${join(outDir, "report.json")}`);
}
