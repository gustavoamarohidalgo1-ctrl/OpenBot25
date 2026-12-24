import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { nativeAdapter } from "../src/backend/native-request";
import { RoutineTimer } from "../src/backend/routine-timer";

const { select } = nativeAdapter("routine-timer");

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-timer-native-e2e");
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
  readonly dues: Array<string | null>;
}

const dueCases: DueCase[] = [
  { name: "empty", dues: [] },
  { name: "all-null", dues: [null, null] },
  { name: "single", dues: ["2026-12-01T10:00:00Z"] },
  {
    name: "earliest-among-several",
    dues: ["2026-12-03T10:00:00Z", "2026-12-01T10:00:00Z", "2026-12-02T10:00:00Z"],
  },
  {
    name: "duplicates-and-nulls",
    dues: [null, "2026-12-01T10:00:00Z", "2026-12-01T10:00:00Z"],
  },
];

function expectedDue(dues: Array<string | null>): string | null {
  let earliest: string | null = null;
  for (const due of dues) {
    if (due && (!earliest || due < earliest)) earliest = due;
  }
  return earliest;
}

for (const entry of dueCases) {
  const timer = new RoutineTimer(
    () => entry.dues.map((dueAt) => ({ nextDueAt: () => dueAt, processDue: () => Effect.never })),
    () => true,
    () => undefined,
  );
  record(`due:${entry.name}`, timer.nextDueAt() === expectedDue(entry.dues), true);
}
interface DelayCase {
  readonly name: string;
  readonly dueInMs: number;
  readonly refireGapMs: number;
  readonly expected: number;
  readonly nativeExpected: boolean;
}

const NOW = 1_700_000_000_000;
const MAX_DELAY = 60_000;

const delayCases: DelayCase[] = [
  { name: "past-due-zero", dueInMs: -5000, refireGapMs: -1000, expected: 0, nativeExpected: true },
  { name: "cap-at-max", dueInMs: 120_000, refireGapMs: -5000, expected: MAX_DELAY, nativeExpected: true },
  { name: "refire-gap-wins", dueInMs: 30_000, refireGapMs: 45_000, expected: 45_000, nativeExpected: true },
  { name: "due-wins-negative-gap", dueInMs: 30_000, refireGapMs: -8000, expected: 30_000, nativeExpected: true },
  { name: "exact-cap", dueInMs: 60_000, refireGapMs: 0, expected: 60_000, nativeExpected: true },
  { name: "immediate", dueInMs: 0, refireGapMs: -2000, expected: 0, nativeExpected: true },
  {
    name: "infinite-gap-fallback",
    dueInMs: 5000,
    refireGapMs: Number.NEGATIVE_INFINITY,
    expected: 5000,
    nativeExpected: false,
  },
];

for (const entry of delayCases) {
  const dueAtMs = NOW + entry.dueInMs;
  const formula = Math.max(0, Math.min(dueAtMs - NOW, MAX_DELAY), entry.refireGapMs);
  const native = select(
    "finite",
    { op: "routineArmDelay", dueAtMs, nowMs: NOW, refireGapMs: entry.refireGapMs, maxDelay: MAX_DELAY },
    "delayMs",
  );
  record(
    `delay:${entry.name}`,
    formula === entry.expected && (entry.nativeExpected ? native === entry.expected : native === undefined),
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
  throw new Error(`${report.failed} routine timer case(s) differ. See ${join(outDir, "report.json")}`);
}
