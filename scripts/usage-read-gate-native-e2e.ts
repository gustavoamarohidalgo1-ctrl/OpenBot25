import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { UsageReadGate } from "../src/backend/agent/usage-read-gate";

type UsageReadGateSuccessState = NativeRecord <"UsageReadGateSuccessState">;
const callNative = nativeLibrary("agent/usage-read-gate");
const isCount = (value: number, minimum: number): boolean => Number.isFinite(value) && Number.isInteger(value) && value >= minimum;
function usageReadGateDueNative(nowMs: number, nextReadAt: number, failures: number, stale: () => boolean): boolean | undefined { if (!Number.isFinite(nowMs) || !Number.isFinite(nextReadAt) || !isCount(failures, 0))
    return undefined; if (nowMs >= nextReadAt || failures > 0) {
    const result = callNative({ op: "due", nowMs, nextReadAt, failures, stale: null });
    return typeof result?.due === "boolean" ? result.due : undefined;
} const verdict = stale(); if (typeof verdict !== "boolean")
    return undefined; return callNative.select("boolean", { op: "due", nowMs, nextReadAt, failures, stale: verdict }, "due"); }
function usageReadGateRetryDelayNative(failuresAfterIncrement: number): number | undefined { if (!isCount(failuresAfterIncrement, 1))
    return undefined; return callNative.select("finite", { op: "retryDelay", failures: failuresAfterIncrement }, "delayMs"); }
function usageReadGateSuccessNative(startedAtMs: number, nowMs: number): UsageReadGateSuccessState | undefined { if (!Number.isFinite(startedAtMs) || !Number.isFinite(nowMs))
    return undefined; const result = callNative({ op: "successState", startedAtMs, nowMs }); if (result?.failures !== 0)
    return undefined; if (typeof result.readAt !== "number" || !Number.isFinite(result.readAt))
    return undefined; if (typeof result.nextReadAt !== "number" || !Number.isFinite(result.nextReadAt))
    return undefined; return { failures: 0, readAt: result.readAt, nextReadAt: result.nextReadAt }; }

const outDir = join(import.meta.dir, "..", ".openbot-build", "usage-read-gate-native-e2e");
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

interface DueCase {
  readonly name: string;
  readonly nowMs: number;
  readonly nextReadAt: number;
  readonly failures: number;
  readonly stale: boolean;
  readonly expected: boolean | undefined;
  readonly expectedCalls: number;
}

const dueCases: DueCase[] = [
  {
    name: "at-next",
    nowMs: 1_000_000,
    nextReadAt: 1_000_000,
    failures: 3,
    stale: true,
    expected: true,
    expectedCalls: 0,
  },
  {
    name: "after-next",
    nowMs: 1_000_001,
    nextReadAt: 1_000_000,
    failures: 0,
    stale: false,
    expected: true,
    expectedCalls: 0,
  },
  {
    name: "before-stale-true",
    nowMs: 999_999,
    nextReadAt: 1_000_000,
    failures: 0,
    stale: true,
    expected: true,
    expectedCalls: 1,
  },
  {
    name: "before-stale-false",
    nowMs: 999_999,
    nextReadAt: 1_000_000,
    failures: 0,
    stale: false,
    expected: false,
    expectedCalls: 1,
  },
  {
    name: "before-failures-stale-not-read",
    nowMs: 999_999,
    nextReadAt: 1_000_000,
    failures: 2,
    stale: true,
    expected: false,
    expectedCalls: 0,
  },
  {
    name: "nan-now-fallback",
    nowMs: Number.NaN,
    nextReadAt: 1_000_000,
    failures: 0,
    stale: true,
    expected: undefined,
    expectedCalls: 0,
  },
  {
    name: "fractional-failures-fallback",
    nowMs: 999_999,
    nextReadAt: 1_000_000,
    failures: 1.5,
    stale: true,
    expected: undefined,
    expectedCalls: 0,
  },
];

for (const entry of dueCases) {
  let calls = 0;
  const native = usageReadGateDueNative(entry.nowMs, entry.nextReadAt, entry.failures, () => {
    calls += 1;
    return entry.stale;
  });
  record(`due:${entry.name}`, native === entry.expected && calls === entry.expectedCalls, native !== undefined);
}

interface RetryCase {
  readonly name: string;
  readonly failures: number;
}

const retryCases: RetryCase[] = [
  { name: "one-failure", failures: 1 },
  { name: "two-failures", failures: 2 },
  { name: "three-failures", failures: 3 },
  { name: "four-failures", failures: 4 },
  { name: "five-failures-cap", failures: 5 },
  { name: "six-failures-cap", failures: 6 },
  { name: "thousand-failures-cap", failures: 1000 },
  { name: "zero-fallback", failures: 0 },
  { name: "negative-fallback", failures: -2 },
  { name: "fractional-fallback", failures: 1.5 },
];

for (const entry of retryCases) {
  const valid = Number.isInteger(entry.failures) && entry.failures >= 1;
  const expected = valid ? Math.min(300_000 * 2 ** (entry.failures - 1), 3_600_000) : undefined;
  const native = usageReadGateRetryDelayNative(entry.failures);
  record(`retry:${entry.name}`, native === expected, native !== undefined);
}

interface SuccessCase {
  readonly name: string;
  readonly startedAtMs: number;
  readonly nowMs: number;
}

const successCases: SuccessCase[] = [
  { name: "integer-times", startedAtMs: 1000, nowMs: 2000 },
  { name: "fractional-times", startedAtMs: 1000.5, nowMs: 2000.25 },
  { name: "nan-started-fallback", startedAtMs: Number.NaN, nowMs: 2000 },
];

for (const entry of successCases) {
  const native = usageReadGateSuccessNative(entry.startedAtMs, entry.nowMs);
  const pass = Number.isFinite(entry.startedAtMs)
    ? native?.failures === 0 && native.readAt === entry.startedAtMs && native.nextReadAt === entry.nowMs + 240_000
    : native === undefined;
  record(`success:${entry.name}`, pass, native !== undefined);
}

process.env.OPENBOT_USAGE_READ_GATE_DISABLED = "1";
record("disabled-env:due-fallback", usageReadGateDueNative(1_000_000, 0, 0, () => true) === undefined, false);
record("disabled-env:retry-fallback", usageReadGateRetryDelayNative(1) === undefined, false);
record("disabled-env:success-fallback", usageReadGateSuccessNative(1000, 2000) === undefined, false);
delete process.env.OPENBOT_USAGE_READ_GATE_DISABLED;

{
  const gate = new UsageReadGate();
  let reads = 0;
  const read = Effect.sync(() => {
    reads += 1;
    return "fresh";
  });
  const kept = (): string => "kept";
  const first = await Effect.runPromise(gate.run({ read, kept }));
  record("wired:fresh-read", first === "fresh" && reads === 1 && gate.readAt > 0, true);
  const second = await Effect.runPromise(gate.run({ read, kept }));
  record("wired:kept-not-due", second === "kept" && reads === 1, true);
  const third = await Effect.runPromise(gate.run({ read, kept, stale: () => true }));
  record("wired:stale-triggers-read", third === "fresh" && reads === 2, true);
}

{
  const gate = new UsageReadGate();
  let failReads = 0;
  const readFail = Effect.sync(() => {
    failReads += 1;
    return "fresh";
  }).pipe(Effect.flatMap(() => Effect.fail(new Error("boom"))));
  const kept = (): string => "kept";
  const failed = await Effect.runPromise(gate.run({ read: readFail, kept })).then(
    () => "ok",
    () => "failed",
  );
  const after = await Effect.runPromise(gate.run({ read: readFail, kept, stale: () => true }));
  record("wired:failure-blocks-stale", failed === "failed" && after === "kept" && failReads === 1, true);
}

{
  const gate = new UsageReadGate();
  gate.succeeded(12345);
  record("wired:succeeded-sets-read-at", gate.readAt === 12345, true);
  let reads = 0;
  const read = Effect.sync(() => {
    reads += 1;
    return "fresh";
  });
  gate.reset();
  const afterReset = await Effect.runPromise(gate.run({ read, kept: () => "kept" }));
  record("wired:reset-reads-again", afterReset === "fresh" && reads === 1, true);
}

{
  process.env.OPENBOT_USAGE_READ_GATE_DISABLED = "1";
  const gate = new UsageReadGate();
  let reads = 0;
  const read = Effect.sync(() => {
    reads += 1;
    return "fresh";
  });
  const kept = (): string => "kept";
  const first = await Effect.runPromise(gate.run({ read, kept }));
  const second = await Effect.runPromise(gate.run({ read, kept }));
  record("wired:disabled-env-fallback", first === "fresh" && second === "kept" && reads === 1, false);
  delete process.env.OPENBOT_USAGE_READ_GATE_DISABLED;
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
  throw new Error(`${report.failed} usage read gate case(s) differ. See ${join(outDir, "report.json")}`);
}
