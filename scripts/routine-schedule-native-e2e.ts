import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { RoutineSchedule } from "@openbot/contracts/ipc";
import {
  collapseMissedOccurrences,
  nextRoutineOccurrence,
  nextValidRoutineOccurrence,
  routineOnceInstant,
} from "@openbot/team-client/routine-schedule";

import { callNativeRecord, collapseMissedOccurrencesNative, nextRoutineOccurrenceNative, nextValidRoutineOccurrenceNative, routineOnceInstantNative } from "../src/backend/routine-schedule-native";

function queuedRunReasonNative(hold: string, knownReasons: Record<string, string>) {
  return callNativeRecord.select("text", { op: "queuedRunReason", hold, knownReasons: Object.entries(knownReasons) });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-schedule-native-e2e");
mkdirSync(outDir, { recursive: true });

type Outcome = { ok: true; value: string } | { ok: false; error: string };

function attempt(run: () => Date): Outcome {
  try {
    return { ok: true, value: String(run().getTime()) };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : String(error) };
  }
}

function sameOutcome(left: Outcome, right: Outcome): boolean {
  if (left.ok && right.ok) return left.value === right.value;
  if (!left.ok && !right.ok) return left.error === right.error;
  return false;
}

interface NamedSchedule {
  readonly id: string;
  readonly schedule: RoutineSchedule;
}

const ALL_MONTHS = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
const schedules: NamedSchedule[] = [
  { id: "hourly-30", schedule: { kind: "hourly", minute: 30 } },
  { id: "daily-0900", schedule: { kind: "daily", time: "09:00" } },
  { id: "daily-0230", schedule: { kind: "daily", time: "02:30" } },
  { id: "weekdays-1715", schedule: { kind: "weekdays", time: "17:15" } },
  { id: "weekly-mon-0800", schedule: { kind: "weekly", weekday: 1, time: "08:00" } },
  { id: "weekly-sun-0000", schedule: { kind: "weekly", weekday: 0, time: "00:00" } },
  { id: "monthly-31", schedule: { kind: "monthly", day: 31, time: "12:00" } },
  { id: "monthly-29", schedule: { kind: "monthly", day: 29, time: "12:00" } },
  {
    id: "interval-5m",
    schedule: { kind: "interval", amount: 5, unit: "minutes", anchorAt: "2026-01-01T00:00:00.000Z" },
  },
  { id: "interval-2h", schedule: { kind: "interval", amount: 2, unit: "hours", anchorAt: "2026-01-01T00:30:00.000Z" } },
  {
    id: "interval-3d-future-anchor",
    schedule: { kind: "interval", amount: 3, unit: "days", anchorAt: "2027-01-01T00:00:00.000Z" },
  },
  {
    id: "advanced-every-90m",
    schedule: {
      kind: "advanced",
      months: ALL_MONTHS,
      days: { kind: "every-day" },
      time: { kind: "every", amount: 90, unit: "minutes" },
    },
  },
  {
    id: "advanced-every-2h-mwf",
    schedule: {
      kind: "advanced",
      months: [3, 6, 9],
      days: { kind: "days-of-week", days: [1, 3, 5] },
      time: { kind: "every", amount: 2, unit: "hours" },
    },
  },
  {
    id: "advanced-at-0745-dom15",
    schedule: {
      kind: "advanced",
      months: [2, 4],
      days: { kind: "days-of-month", days: [15] },
      time: { kind: "at-time", time: "07:45" },
    },
  },
  { id: "custom-quarterly", schedule: { kind: "custom", expression: "0 9 1 1,4,7,10 *" } },
  { id: "custom-march-sundays", schedule: { kind: "custom", expression: "30 2 * 3 0" } },
  { id: "custom-feb29", schedule: { kind: "custom", expression: "0 0 29 2 *" } },
  { id: "custom-office-hours", schedule: { kind: "custom", expression: "*/15 9-17 * * 1-5" } },
  { id: "custom-0230", schedule: { kind: "custom", expression: "30 2 * * *" } },
  { id: "custom-april-31", schedule: { kind: "custom", expression: "0 0 31 4 *" } },
  { id: "custom-sunday-7", schedule: { kind: "custom", expression: "0 0 * * 7" } },
  { id: "custom-single-step", schedule: { kind: "custom", expression: "5/10 * * * *" } },
  { id: "custom-hour-range-step", schedule: { kind: "custom", expression: "0 9-18/3 * * *" } },
  { id: "once-2026-03-08-0230", schedule: { kind: "once", date: "2026-03-08", time: "02:30" } },
  { id: "once-2026-11-01-0130", schedule: { kind: "once", date: "2026-11-01", time: "01:30" } },
  { id: "once-2026-10-25-0230", schedule: { kind: "once", date: "2026-10-25", time: "02:30" } },
  { id: "once-2026-06-15-1200", schedule: { kind: "once", date: "2026-06-15", time: "12:00" } },
];

const timezones = [
  "UTC",
  "Europe/Berlin",
  "America/New_York",
  "Australia/Lord_Howe",
  "Pacific/Chatham",
  "Asia/Kathmandu",
  "America/St_Johns",
  "Pacific/Apia",
];

const afters = [
  "2026-01-01T00:00:00.000Z",
  "2026-03-07T12:00:00.000Z",
  "2026-03-28T12:00:00.000Z",
  "2026-06-01T00:00:00.000Z",
  "2026-10-31T12:00:00.000Z",
  "2025-01-01T00:00:00.000Z",
];

const errorSchedules: NamedSchedule[] = [
  { id: "error-cron-minute-61", schedule: { kind: "custom", expression: "61 * * * *" } },
  { id: "error-cron-four-fields", schedule: { kind: "custom", expression: "* * * *" } },
  { id: "error-cron-every-minute", schedule: { kind: "custom", expression: "* * * * *" } },
  { id: "error-cron-step-zero", schedule: { kind: "custom", expression: "*/0 * * * *" } },
  {
    id: "error-interval-1m",
    schedule: { kind: "interval", amount: 1, unit: "minutes", anchorAt: "2026-01-01T00:00:00.000Z" },
  },
];

interface CaseResult {
  readonly name: string;
  readonly expected: Outcome;
  readonly native: Outcome;
  readonly pass: boolean;
}

const cases: CaseResult[] = [];

function record(name: string, expected: Outcome, native: Outcome): void {
  cases.push({
    name,
    expected,
    native,
    pass: sameOutcome(expected, native),
  });
}

for (const { id, schedule } of [...schedules, ...errorSchedules]) {
  for (const timezone of timezones) {
    for (const afterIso of afters) {
      const after = new Date(afterIso);
      const expected = attempt(() => nextRoutineOccurrence(schedule, timezone, after));
      const native = attempt(() => nextRoutineOccurrenceNative(schedule, timezone, after));
      record(`next|${id}|${timezone}|${afterIso}`, expected, native);
    }
  }
}

for (const { id, schedule } of [...schedules, ...errorSchedules]) {
  for (const timezone of timezones) {
    for (const afterIso of afters) {
      const after = new Date(afterIso);
      const expected = attempt(() => nextValidRoutineOccurrence(schedule, timezone, after));
      const native = attempt(() => nextValidRoutineOccurrenceNative(schedule, timezone, after));
      record(`nextValid|${id}|${timezone}|${afterIso}`, expected, native);
    }
  }
}

for (const { id, schedule } of schedules) {
  if (schedule.kind !== "once") continue;
  for (const timezone of timezones) {
    const expected = attempt(() => routineOnceInstant(schedule, timezone));
    const native = attempt(() => routineOnceInstantNative(schedule, timezone));
    record(`once|${id}|${timezone}`, expected, native);
  }
}

interface CollapseCase {
  readonly id: string;
  readonly schedule: RoutineSchedule;
  readonly timezone: string;
  readonly from: string;
  readonly now: string;
}

const collapseCases: CollapseCase[] = [
  {
    id: "daily-45d-berlin",
    schedule: { kind: "daily", time: "09:00" },
    timezone: "Europe/Berlin",
    from: "2026-01-01T00:00:00.000Z",
    now: "2026-02-15T00:00:00.000Z",
  },
  {
    id: "interval-5m-2h-utc",
    schedule: { kind: "interval", amount: 5, unit: "minutes", anchorAt: "2026-01-01T00:00:00.000Z" },
    timezone: "UTC",
    from: "2026-01-01T00:00:00.000Z",
    now: "2026-01-01T02:00:00.000Z",
  },
  {
    id: "hourly-across-dst-ny",
    schedule: { kind: "hourly", minute: 30 },
    timezone: "America/New_York",
    from: "2026-03-07T00:00:00.000Z",
    now: "2026-03-10T00:00:00.000Z",
  },
  {
    id: "custom-office-across-dst-berlin",
    schedule: { kind: "custom", expression: "*/15 9-17 * * 1-5" },
    timezone: "Europe/Berlin",
    from: "2026-03-27T00:00:00.000Z",
    now: "2026-04-01T00:00:00.000Z",
  },
  {
    id: "custom-quarterly-berlin",
    schedule: { kind: "custom", expression: "0 9 1 1,4,7,10 *" },
    timezone: "Europe/Berlin",
    from: "2026-01-01T08:00:00.000Z",
    now: "2026-08-01T00:00:00.000Z",
  },
];

for (const entry of collapseCases) {
  const from = new Date(entry.from);
  const now = new Date(entry.now);
  const collapseAttempt = (run: typeof collapseMissedOccurrences): Outcome => {
    try {
      const result = run(entry.schedule, entry.timezone, from, now);
      return { ok: true, value: `${result.scheduledFor.getTime()}/${result.nextRunAt.getTime()}` };
    } catch (error) {
      return { ok: false, error: error instanceof Error ? error.message : String(error) };
    }
  };
  const expected = collapseAttempt(collapseMissedOccurrences);
  const native = collapseAttempt(collapseMissedOccurrencesNative);
  record(`collapse|${entry.id}`, expected, native);
}

{
  const wrap = (value: unknown): Outcome => ({ ok: true, value: JSON.stringify(value) });
  const expectedQueued = "Waiting: the provider is offline.";
  record(
    "queued-reason",
    wrap(expectedQueued),
    wrap(
      queuedRunReasonNative("provider-offline", {
        "provider-offline": "Waiting: the provider is offline.",
      }),
    ),
  );
  
}

const failed = cases.filter((entry) => !entry.pass);
const libraryPath = join(
  process.cwd(),
  "native/target/release",
  process.platform === "darwin"
    ? "libopenbot_routine_schedule.dylib"
    : process.platform === "win32"
      ? "openbot_routine_schedule.dll"
      : "libopenbot_routine_schedule.so",
);
const report = { libraryPath, total: cases.length, failed: failed.length, failures: failed.slice(0, 20), cases };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: cases.length, failed: failed.length }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} routine schedule case(s) differ. See ${join(outDir, "report.json")}`);
}
