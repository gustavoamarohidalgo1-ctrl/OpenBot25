import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { CacheExpiryCompaction } from "../src/backend/agent/cache-expiry-compaction";
import { nativeAdapter } from "../src/backend/native-request";

const expiry = nativeAdapter("agent/cache-expiry-compaction");
const { cacheExpiryIdleNative } = expiry.api;
const fireNative = (enabled: boolean, nowMs: number, dueAtMs: number, usedTokens: number | null) =>
  expiry.select("boolean", { op: "fireGate", enabled, nowMs, dueAtMs, usedTokens }, "fire");

const outDir = join(import.meta.dir, "..", ".openbot-build", "cache-expiry-compaction-native-e2e");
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

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

interface IdleCase {
  readonly name: string;
  readonly enabled: boolean;
  readonly ttlMs: number | null;
  readonly override: number | null;
  readonly expectedArm: boolean;
  readonly expectedDelay: number;
  readonly nativeExpected: boolean;
}

const idleCases: IdleCase[] = [
  {
    name: "disabled",
    enabled: false,
    ttlMs: 7_200_000,
    override: null,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: true,
  },
  {
    name: "null-ttl",
    enabled: true,
    ttlMs: null,
    override: null,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: true,
  },
  {
    name: "ttl-below-minimum",
    enabled: true,
    ttlMs: 3_599_999,
    override: null,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: true,
  },
  {
    name: "ttl-at-minimum",
    enabled: true,
    ttlMs: 3_600_000,
    override: null,
    expectedArm: true,
    expectedDelay: 3_240_000,
    nativeExpected: true,
  },
  {
    name: "ttl-large",
    enabled: true,
    ttlMs: 36_000_000,
    override: null,
    expectedArm: true,
    expectedDelay: 32_400_000,
    nativeExpected: true,
  },
  {
    name: "ttl-fractional",
    enabled: true,
    ttlMs: 4_065_432.7,
    override: null,
    expectedArm: true,
    expectedDelay: Math.round(4_065_432.7 * 0.9),
    nativeExpected: true,
  },
  {
    name: "override-used",
    enabled: true,
    ttlMs: 7_200_000,
    override: 1234,
    expectedArm: true,
    expectedDelay: 1234,
    nativeExpected: true,
  },
  {
    name: "override-zero",
    enabled: true,
    ttlMs: 7_200_000,
    override: 0,
    expectedArm: true,
    expectedDelay: 0,
    nativeExpected: true,
  },
  {
    name: "override-below-minimum",
    enabled: true,
    ttlMs: 1000,
    override: 5,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: true,
  },
  {
    name: "nan-ttl-fallback",
    enabled: true,
    ttlMs: Number.NaN,
    override: null,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: false,
  },
  {
    name: "infinite-ttl-fallback",
    enabled: true,
    ttlMs: Number.POSITIVE_INFINITY,
    override: null,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: false,
  },
  {
    name: "nan-override-fallback",
    enabled: true,
    ttlMs: 7_200_000,
    override: Number.NaN,
    expectedArm: false,
    expectedDelay: 0,
    nativeExpected: false,
  },
];

for (const entry of idleCases) {
  const native = cacheExpiryIdleNative(entry.enabled, entry.ttlMs, entry.override);
  const pass = entry.nativeExpected
    ? native?.arm === entry.expectedArm && native.delayMs === entry.expectedDelay
    : native === undefined;
  record(`idle:${entry.name}`, pass, native !== undefined);
}

interface FireCase {
  readonly name: string;
  readonly enabled: boolean;
  readonly nowMs: number;
  readonly dueAtMs: number;
  readonly used: number | null;
  readonly expected: boolean | undefined;
}

const fireCases: FireCase[] = [
  {
    name: "fires-at-minimum-tokens",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 999_000,
    used: 100_000,
    expected: true,
  },
  {
    name: "tokens-below-minimum",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 999_000,
    used: 99_999,
    expected: false,
  },
  {
    name: "tokens-null",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 999_000,
    used: null,
    expected: false,
  },
  {
    name: "tokens-above",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 999_000,
    used: 250_000,
    expected: true,
  },
  {
    name: "late-exact-boundary",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 940_000,
    used: 100_000,
    expected: true,
  },
  {
    name: "late-over-boundary",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 939_999,
    used: 100_000,
    expected: false,
  },
  { name: "future-due", enabled: true, nowMs: 100, dueAtMs: 5000, used: 100_000, expected: true },
  {
    name: "disabled",
    enabled: false,
    nowMs: 1_000_000,
    dueAtMs: 999_000,
    used: 100_000,
    expected: false,
  },
  {
    name: "not-due-yet-tokens-not-read",
    enabled: true,
    nowMs: 1_000_000,
    dueAtMs: 0,
    used: 100_000,
    expected: false,
  },
];

for (const entry of fireCases) {
  const native = fireNative(entry.enabled, entry.nowMs, entry.dueAtMs, entry.used);
  record(`fire:${entry.name}`, native === entry.expected, native !== undefined);
}

process.env.OPENBOT_CACHE_EXPIRY_COMPACTION_DISABLED = "1";
record("disabled-env:idle-fallback", cacheExpiryIdleNative(true, 7_200_000, null) === undefined, false);
record(
  "disabled-env:fire-fallback",
  fireNative(true, 1_000_000, 999_000, 100_000) === undefined,
  false,
);
delete process.env.OPENBOT_CACHE_EXPIRY_COMPACTION_DISABLED;

function tracked(tokens: number): {
  started: string[];
  compaction: CacheExpiryCompaction;
  startedPromise: Promise<void>;
} {
  const started: string[] = [];
  let resolveStart: () => void = () => undefined;
  const startedPromise = new Promise<void>((resolve) => {
    resolveStart = resolve;
  });
  const compaction = new CacheExpiryCompaction({
    usedTokens: () => tokens,
    start: (agentId, threadId) => {
      started.push(`${agentId}/${threadId}`);
      resolveStart();
    },
    delayMs: 15,
  });
  return { started, compaction, startedPromise };
}

{
  const { started, compaction, startedPromise } = tracked(100_000);
  compaction.idle("agent-a", "thread-a", 7_200_000);
  await Promise.race([startedPromise, wait(2000)]);
  record("wired:fires", started.length === 1 && started[0] === "agent-a/thread-a", true);
  compaction.dispose();
}

{
  const { started, compaction } = tracked(99_999);
  compaction.idle("agent-b", "thread-b", 7_200_000);
  await wait(150);
  record("wired:silent-low-tokens", started.length === 0, true);
  compaction.dispose();
}

{
  const { started, compaction } = tracked(100_000);
  compaction.idle("agent-c", "thread-c", 7_200_000);
  compaction.cancel("thread-c");
  await wait(150);
  record("wired:silent-cancelled", started.length === 0, true);
  compaction.dispose();
}

{
  const { started, compaction } = tracked(100_000);
  compaction.idle("agent-d", "thread-d", 1000);
  await wait(120);
  record("wired:silent-ttl-below-minimum", started.length === 0, true);
  compaction.dispose();
}

{
  process.env.OPENBOT_CACHE_EXPIRY_COMPACTION_DISABLED = "1";
  const { started, compaction } = tracked(100_000);
  let threw = false;
  try {
    compaction.idle("agent-e", "thread-e", 7_200_000);
  } catch {
    threw = true;
  }
  record("wired:disabled-env-requires-native", threw && started.length === 0, false);
  compaction.dispose();
  delete process.env.OPENBOT_CACHE_EXPIRY_COMPACTION_DISABLED;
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
  throw new Error(`${report.failed} cache expiry compaction case(s) differ. See ${join(outDir, "report.json")}`);
}
